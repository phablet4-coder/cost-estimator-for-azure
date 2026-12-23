//! AI review of a build (task 009): advice only.
//!
//! This module builds the prompt, reads the model's reply and marks every piece of advice that a
//! check contradicts. It never changes a build's status, findings, checks or files: the only thing
//! [`apply_advice`] writes is `body.advice`. Check order (decision 12): design rules, compiler and
//! linter always win over the AI.

use crate::library::{BicepBuild, BuildStatus};
use crate::rules::Severity;
use serde::{Deserialize, Serialize};

/// Learn text sent per document, so the prompt stays a sensible size.
const LEARN_CHARS: usize = 1500;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AdviceItem {
    /// The resource the advice is about; empty for the whole build.
    #[serde(default, deserialize_with = "lenient_string")]
    pub resource_id: String,
    /// "ok", "issue" or "suggestion".
    #[serde(default, deserialize_with = "lenient_string")]
    pub verdict: String,
    #[serde(default, deserialize_with = "lenient_string")]
    pub text: String,
    /// The check that contradicts this advice, for example "design rules"; empty if none.
    #[serde(default, deserialize_with = "lenient_string")]
    pub overruled_by: String,
}

/// Models write `null` or a number where a string belongs; read those as text, not an error.
fn lenient_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(s) => s,
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    })
}

/// A list of items where a malformed entry (or `null` for the list) is skipped, not fatal.
fn lenient_items<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<AdviceItem>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Array(v) => v.into_iter().filter_map(|x| serde_json::from_value(x).ok()).collect(),
        _ => vec![],
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Advice {
    pub provider: String,
    pub model: String,
    pub created_at: String,
    /// "pass", "fail" or "unsure": the model's own overall view.
    pub overall: String,
    pub summary: String,
    /// The check that contradicts the overall view; empty if none.
    #[serde(default)]
    pub overall_overruled_by: String,
    pub items: Vec<AdviceItem>,
    /// Microsoft Learn pages given to the model.
    #[serde(default)]
    pub sources: Vec<String>,
}

/// A Microsoft Learn result given to the model.
#[derive(Debug, Clone)]
pub struct LearnNote {
    pub title: String,
    pub url: String,
    pub content: String,
}

pub const SYSTEM: &str = "You review an Azure Bicep build for the user. The build was written by deterministic templates and checked by design rules, the Bicep compiler and the Bicep linter. Those checks are authoritative: you cannot pass a build they failed, remove a finding or change a file. Your job is plain-language advice only: explain each finding and what to do about it, and suggest improvements (security, reliability, cost, naming) grounded in the Microsoft Learn notes given. Never invent prices.

Answer with JSON only, no prose, in exactly this shape:
{\"overall\": \"pass\" | \"fail\" | \"unsure\", \"summary\": \"two or three sentences\", \"items\": [{\"resourceId\": \"id from the build, or empty for the whole build\", \"verdict\": \"ok\" | \"issue\" | \"suggestion\", \"text\": \"one or two sentences\"}]}";

fn clip(s: &str, max: usize) -> &str {
    match s.char_indices().nth(max) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// The user message: status, check results, findings, files and Learn notes.
pub fn review_prompt(b: &BicepBuild, learn: &[LearnNote]) -> String {
    let mut s = format!("Build: {}\nStatus: {}\nLast check: {}\n\n## Checks\n", b.meta.name, b.meta.status, b.body.message);
    if b.body.checks.is_empty() {
        s.push_str("Not checked yet.\n");
    }
    for c in &b.body.checks {
        s.push_str(&format!("- {}: {}\n", c.name, if c.ok { "passed" } else { "FAILED" }));
        if !c.output.trim().is_empty() {
            s.push_str(&format!("```\n{}\n```\n", clip(c.output.trim(), 6000)));
        }
    }
    s.push_str("\n## Findings\n");
    if b.body.findings.is_empty() {
        s.push_str("None.\n");
    }
    for f in &b.body.findings {
        s.push_str(&format!("- {:?} on {}: {} ({})\n", f.severity, f.resource_id, f.message, f.learn_url));
    }
    s.push_str(&format!("\n## main.bicep\n```bicep\n{}\n```\n\n## main.bicepparam\n```bicep\n{}\n```\n", b.body.files.main_bicep, b.body.files.main_bicepparam));
    if !learn.is_empty() {
        s.push_str("\n## Microsoft Learn notes\n");
        for n in learn {
            s.push_str(&format!("### {} ({})\n{}\n\n", n.title, n.url, clip(&n.content, LEARN_CHARS)));
        }
    }
    s
}

fn first_json_object(s: &str) -> Option<&str> {
    let start = s.find('{')?;
    let end = s.rfind('}')?;
    (end > start).then(|| &s[start..=end])
}

/// Plain text that reads as "this build is fine", with nothing qualifying it. Used only when the
/// model gave no overall verdict; anything hedged ("passes the linter but…") stays "unsure".
fn sounds_like_pass(text: &str) -> bool {
    let t = format!(" {} ", text.to_lowercase().replace(|c: char| !c.is_alphanumeric(), " "));
    let pass = ["looks good", "no issues", "all good", "ready to deploy", "no problems", "nothing to fix"].iter().any(|p| t.contains(p));
    let hedged = [" but ", " however ", " fail", " error", " issue ", " issues ", " missing ", " not ", " although ", " except "]
        .iter()
        .any(|w| t.replace(" no issues ", " ").contains(w));
    pass && !hedged
}

#[derive(Deserialize)]
struct Raw {
    #[serde(default, deserialize_with = "lenient_string")]
    overall: String,
    #[serde(default, deserialize_with = "lenient_string")]
    summary: String,
    #[serde(default, deserialize_with = "lenient_items")]
    items: Vec<AdviceItem>,
}

/// The string value of `"key": "value"` in text that is not valid JSON.
fn loose_string(text: &str, key: &str) -> Option<String> {
    let at = text.find(&format!("\"{key}\""))?;
    let rest = text[at + key.len() + 2..].trim_start().strip_prefix(':')?.trim_start();
    // Read the quoted value with the JSON parser so escapes such as \n and é decode.
    serde_json::Deserializer::from_str(rest).into_iter::<String>().next()?.ok()
}

/// Every `{...}` in the text that parses on its own as an advice item. The JSON parser reads each
/// candidate, so braces inside strings (`${prefix}`) do not cut an item short.
fn loose_items(text: &str) -> Vec<AdviceItem> {
    let mut items = vec![];
    for (start, _) in text.match_indices('{') {
        let parsed = serde_json::Deserializer::from_str(&text[start..]).into_iter::<serde_json::Value>().next();
        if let Some(Ok(v @ serde_json::Value::Object(_))) = parsed {
            if v.get("items").is_some() {
                continue; // the outer object; its items are tried one by one
            }
            if let Ok(item) = serde_json::from_value::<AdviceItem>(v) {
                if !item.text.trim().is_empty() {
                    items.push(item);
                }
            }
        }
    }
    items
}

/// Reads the model's reply. Small models sometimes break the JSON; then the well-formed parts
/// are kept, and plain text becomes the summary.
pub fn parse_advice(reply: &str) -> Advice {
    let raw = first_json_object(reply).and_then(|j| serde_json::from_str::<Raw>(j).ok());
    let (mut overall, summary, items) = match raw {
        Some(r) => (r.overall.trim().to_lowercase(), r.summary.trim().to_string(), r.items),
        None => match (loose_string(reply, "summary"), loose_items(reply)) {
            (None, items) if items.is_empty() => (String::new(), reply.trim().trim_matches('`').trim().to_string(), vec![]),
            (summary, items) => (loose_string(reply, "overall").unwrap_or_default().trim().to_lowercase(), summary.unwrap_or_default(), items),
        },
    };
    if !matches!(overall.as_str(), "pass" | "fail" | "unsure") {
        overall = if sounds_like_pass(&summary) { "pass".into() } else { "unsure".into() };
    }
    let items = items
        .into_iter()
        .filter(|i| !i.text.trim().is_empty())
        .map(|mut i| {
            i.verdict = match i.verdict.trim().to_lowercase().as_str() {
                v @ ("ok" | "issue" | "suggestion") => v.to_string(),
                _ => "suggestion".into(),
            };
            i.overruled_by.clear(); // only this crate decides that
            i
        })
        .collect();
    Advice { overall, summary, items, ..Default::default() }
}

fn check_label(name: &str) -> &'static str {
    match name {
        "rules" => "design rules",
        "build" => "Bicep compiler",
        "lint" => "Bicep linter",
        _ => "a check",
    }
}

/// Marks advice that a check contradicts. The checks always win.
pub fn mark_overruled(b: &BicepBuild, a: &mut Advice) {
    let failed: Vec<&'static str> = b.body.checks.iter().filter(|c| !c.ok).map(|c| check_label(&c.name)).collect();
    let whole_build = match b.status() {
        BuildStatus::Validated => None,
        BuildStatus::Draft => Some("Bicep compiler (not run yet)".to_string()),
        BuildStatus::Failed => Some(failed.first().unwrap_or(&"a check").to_string()),
    };
    a.overall_overruled_by = match (&whole_build, a.overall.as_str()) {
        (Some(src), "pass") => src.clone(),
        _ => String::new(),
    };
    for item in &mut a.items {
        item.overruled_by = String::new();
        if item.verdict != "ok" {
            continue;
        }
        let rid = item.resource_id.trim();
        if rid.is_empty() {
            if let Some(src) = &whole_build {
                item.overruled_by = src.clone();
            }
        } else if let Some(f) = b.body.findings.iter().find(|f| f.resource_id.eq_ignore_ascii_case(rid)) {
            let sev = if f.severity == Severity::Error { "error" } else { "warning" };
            item.overruled_by = format!("design rules ({sev}: {})", f.message);
        } else if matches!(b.status(), BuildStatus::Failed) && failed.iter().any(|&c| c == "Bicep compiler" || c == "Bicep linter") {
            // If the Bicep compiler or linter failed the build, no per-resource "ok" stands.
            if let Some(src) = &whole_build {
                item.overruled_by = src.clone();
            }
        }
    }
}

/// Stores the advice on the build. Nothing else on the build changes.
pub fn apply_advice(b: &mut BicepBuild, mut advice: Advice) {
    mark_overruled(b, &mut advice);
    b.body.advice = Some(advice);
}
