//! Design import with the AI provider the user picked (task 011, decision 16).
//!
//! The model only extracts a resource list from the design. It never prices or adds up:
//! the Rust engine does that. Every resource is then checked against the pricing rules, and
//! anything the design does not state becomes a question instead of a guess.

use crate::providers;
pub use azprice_ai::AiConfig;
use azprice_ai::{is_cloud, Provider};
use azprice_core::model::{default_hours, Estimate, Question, Resource};
use azprice_core::rules::{catalog, expand, RuleError};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub fn config_path(dir: &std::path::Path) -> PathBuf {
    dir.join("ai.json")
}

pub fn load_config(dir: &std::path::Path) -> AiConfig {
    std::fs::read_to_string(config_path(dir)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Writes `ai.json` atomically. It holds the provider, URL, model and remembered consent; never a key.
pub fn save_config(dir: &std::path::Path, cfg: &AiConfig) -> Result<(), String> {
    let text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    let path = config_path(dir);
    let tmp = dir.join("ai.json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).or_else(|_| {
        // Windows rename fails if destination exists on some filesystems; fall back to replace.
        let _ = std::fs::remove_file(&path);
        std::fs::rename(&tmp, &path)
    }).map_err(|e| e.to_string())
}

/// Characters per request: small local models need the design in parts; cloud models take it whole.
fn chunk_size(cfg: &AiConfig) -> usize {
    match cfg.provider() {
        Ok(p) if is_cloud(p, &cfg.base_url) => 400_000,
        _ => 14_000,
    }
}

fn system_prompt() -> String {
    let mut kinds = String::new();
    for k in catalog() {
        let params: Vec<String> = k
            .params
            .iter()
            .map(|p| {
                if p.options.is_empty() {
                    format!("{} ({})", p.key, p.kind)
                } else {
                    format!("{} [{}]", p.key, p.options.iter().filter(|o| !o.is_empty()).cloned().collect::<Vec<_>>().join("|"))
                }
            })
            .collect();
        kinds.push_str(&format!("- {}: {}. params: {}\n", k.id, k.label, if params.is_empty() { "none".into() } else { params.join(", ") }));
    }
    format!(
        r#"You turn an Azure architecture design document into a resource list for a cost estimate.
You ONLY extract what the document says. You never estimate prices, never add up costs, and never invent quantities or sizes.

Resource kinds you may use (use "note" for anything that has no kind below, or that costs nothing in Azure):
{kinds}
Rules:
1. One resource per distinct billable item per environment and per region. Identical copies use "quantity".
2. "region" is the Azure armRegionName in lower case, for example eastus2, centralus, westus3. Global services (Front Door, DNS zones) use the primary region.
3. "environment" uses the document's own names (for example Prod, Nonprod). If the document says an item exists in every environment, create it in each.
4. If the document states a value, put it in params as text. If it does not, leave that param out, set "status": "needs-input" and add a question naming the missing value. If you had to assume something, set "status": "assumed" and say what in "notes". Otherwise "status": "known".
5. "source" is a short quote or section heading showing where the item comes from.
6. "vnet" and "subnet" are the network names the document uses (for example "hub", "apps spoke"); "connectsTo" lists names of other resources this one sends traffic to.
7. A stopped VM still pays for its disks: model it as managed-disk resources and mention it in notes.
8. Items the document marks as decided later or optional: include them with status "needs-input" and say so in notes.
9. "hours" is 730 unless the document says the item runs part-time. "commitment" is "payg" unless the document says reserved or savings plan.

Answer with JSON only, no prose, in exactly this shape:
{{"resources":[{{"name":"","kind":"","environment":"","region":"","quantity":1,"hours":730,"commitment":"payg","params":{{}},"vnet":"","subnet":"","connectsTo":[],"status":"known","source":"","notes":""}}],"questions":[{{"text":"","resourceName":""}}]}}"#
    )
}

/// Split a long document at headings so each part fits the model's context.
fn chunks(text: &str, max_chars: usize) -> Vec<String> {
    if text.len() <= max_chars {
        return vec![text.to_string()];
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.lines() {
        let heading = line.starts_with("## ") || line.starts_with("### ");
        let split = (heading && cur.len() > max_chars / 2) || cur.len() + line.len() > max_chars;
        if split && !cur.trim().is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        cur.push_str(line);
        cur.push('\n');
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

fn first_json_object(s: &str) -> Option<&str> {
    let start = s.find('{')?;
    let end = s.rfind('}')?;
    (end > start).then(|| &s[start..=end])
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawResource {
    #[serde(default)]
    name: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    environment: String,
    #[serde(default)]
    region: String,
    #[serde(default)]
    quantity: Option<Value>,
    #[serde(default)]
    hours: Option<Value>,
    #[serde(default)]
    commitment: String,
    #[serde(default)]
    params: BTreeMap<String, Value>,
    #[serde(default)]
    vnet: String,
    #[serde(default)]
    subnet: String,
    #[serde(default)]
    connects_to: Vec<String>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    notes: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawQuestion {
    #[serde(default)]
    text: String,
    #[serde(default)]
    resource_name: String,
}

#[derive(Debug, Default, Deserialize)]
struct RawOutput {
    #[serde(default)]
    resources: Vec<RawResource>,
    #[serde(default)]
    questions: Vec<RawQuestion>,
}

fn value_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub estimate: Estimate,
    pub chunks: usize,
    pub warnings: Vec<String>,
}

/// Read a design into an estimate draft.
pub fn import_design(http: &Client, cfg: &AiConfig, model: &str, name: &str, text: &str, id_seed: &str) -> Result<ImportResult, String> {
    if model.trim().is_empty() {
        return Err("No model selected. Open AI Setup and pick a provider and model.".into());
    }
    let system = system_prompt();
    let parts = chunks(text, chunk_size(cfg));
    let mut warnings = Vec::new();
    let mut raw_resources = Vec::new();
    let mut raw_questions = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let user = format!("Design document, part {} of {}:\n\n{}", i + 1, parts.len(), part);
        let reply = providers::chat(http, cfg, model, &system, &user)?;
        match first_json_object(&reply).map(serde_json::from_str::<RawOutput>) {
            Some(Ok(out)) => {
                raw_resources.extend(out.resources);
                raw_questions.extend(out.questions);
            }
            Some(Err(e)) => warnings.push(format!("Part {}: the model's answer was not valid JSON ({e}); that part was skipped.", i + 1)),
            None => warnings.push(format!("Part {}: the model returned no JSON; that part was skipped.", i + 1)),
        }
    }

    let kinds: Vec<&'static str> = catalog().iter().map(|k| k.id).collect();
    let mut resources: Vec<Resource> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (n, r) in raw_resources.into_iter().enumerate() {
        let mut kind = r.kind.trim().to_lowercase();
        let mut notes = r.notes.clone();
        if !kinds.contains(&kind.as_str()) {
            notes = format!("Imported as '{kind}', which has no pricing rule. {notes}").trim().to_string();
            kind = "note".into();
        }
        let key = (r.name.to_lowercase(), r.environment.to_lowercase(), r.region.to_lowercase(), kind.clone());
        if !seen.insert(key) {
            continue;
        }
        let quantity = r.quantity.as_ref().map(value_text).and_then(|s| s.parse::<f64>().ok()).map(|q| q.max(1.0).round() as u32).unwrap_or(1);
        let hours = r.hours.as_ref().map(value_text).and_then(|s| s.parse().ok()).unwrap_or_else(default_hours);
        let status = match r.status.as_str() {
            "known" | "assumed" | "needs-input" => r.status.clone(),
            _ => "assumed".into(),
        };
        let params: BTreeMap<String, String> =
            r.params.iter().map(|(k, v)| (k.clone(), value_text(v))).filter(|(_, v)| !v.is_empty()).collect();
        resources.push(Resource {
            id: format!("{id_seed}-r{n}"),
            name: if r.name.trim().is_empty() { format!("Resource {}", n + 1) } else { r.name.trim().to_string() },
            kind,
            environment: r.environment.trim().to_string(),
            region: r.region.trim().to_lowercase().replace(' ', ""),
            quantity,
            hours,
            commitment: if r.commitment.is_empty() { "payg".into() } else { r.commitment },
            params,
            vnet: r.vnet.trim().to_string(),
            subnet: r.subnet.trim().to_string(),
            connects_to: r.connects_to,
            status,
            source: r.source,
            notes,
            learn_refs: vec![],
        });
    }

    // connectsTo: names -> ids, so the diagram can draw the edges.
    let by_name: BTreeMap<String, String> = resources.iter().map(|r| (r.name.to_lowercase(), r.id.clone())).collect();
    for r in &mut resources {
        r.connects_to = r.connects_to.iter().filter_map(|n| by_name.get(&n.to_lowercase()).cloned()).collect();
    }

    // Deterministic check: anything the rules cannot price without more input becomes a question.
    let mut questions: Vec<Question> = raw_questions
        .into_iter()
        .filter(|q| !q.text.trim().is_empty())
        .enumerate()
        .map(|(i, q)| Question {
            id: format!("{id_seed}-q{i}"),
            text: q.text.trim().to_string(),
            resource_id: by_name.get(&q.resource_name.to_lowercase()).cloned().unwrap_or_default(),
            answer: String::new(),
        })
        .collect();
    for r in &mut resources {
        if let Err(e @ (RuleError::Missing(_) | RuleError::Invalid(_))) = expand(r) {
            r.status = "needs-input".into();
            if !questions.iter().any(|q| q.resource_id == r.id) {
                questions.push(Question {
                    id: format!("{}-check", r.id),
                    text: format!("{}: {e}", r.name),
                    resource_id: r.id.clone(),
                    answer: String::new(),
                });
            }
        }
    }

    let estimate = Estimate {
        id: id_seed.to_string(),
        name: name.to_string(),
        description: format!("Imported from a design with {} ({model}).", cfg.provider().map(Provider::label).unwrap_or("AI")),
        source_document: name.to_string(),
        created_at: String::new(),
        updated_at: String::new(),
        resources,
        questions,
    };
    Ok(ImportResult { estimate, chunks: parts.len(), warnings })
}

// -- AI review of a Bicep build (task 009) --------------------------------------------------------

/// Learn pages for the kinds in a build, one per kind. A failed search just means fewer notes.
/// The searches run in parallel, so an offline PC waits for one timeout, not eight in a row.
pub fn learn_notes(http: &Client, kinds: &[String]) -> Vec<azprice_bicep::LearnNote> {
    let defs = catalog();
    let mut seen = std::collections::BTreeSet::new();
    let queries: Vec<String> = kinds
        .iter()
        .filter(|k| k.as_str() != "custom" && seen.insert(k.as_str()))
        .take(8)
        .map(|k| {
            let label = defs.iter().find(|d| d.id == k).map(|d| d.label).unwrap_or(k);
            format!("Azure {label} Bicep deployment best practices")
        })
        .collect();
    std::thread::scope(|s| {
        let jobs: Vec<_> = queries.iter().map(|q| s.spawn(move || crate::learn::search(http, q, 1).ok()?.into_iter().next())).collect();
        jobs.into_iter()
            .filter_map(|j| j.join().ok().flatten())
            .map(|d| azprice_bicep::LearnNote { title: d.title, url: d.url, content: d.content })
            .collect()
    })
}

/// Asks the chosen AI to review a build. Returns advice only; the caller stores it with
/// `azprice_bicep::apply_advice`, which never changes the build's status, findings or files.
pub fn review_build(http: &Client, cfg: &AiConfig, b: &azprice_bicep::BicepBuild, kinds: &[String], now_iso: &str) -> Result<azprice_bicep::Advice, String> {
    if cfg.model.trim().is_empty() {
        return Err("No model selected. Open AI Setup and pick a provider and model.".into());
    }
    let p = cfg.provider()?;
    let notes = learn_notes(http, kinds);
    // Advice is short; the cap stops a local model that starts repeating itself.
    let reply = providers::chat_capped(http, cfg, &cfg.model, azprice_bicep::review::SYSTEM, &azprice_bicep::review_prompt(b, &notes), Some(4096)).map_err(|e| {
        if e.contains("cut off at the length limit") {
            "The model's advice ran past 4,096 tokens, so it was stopped (small models sometimes repeat themselves). Try again, or pick a stronger model in AI Setup.".to_string()
        } else if !is_cloud(p, &cfg.base_url) && e.contains("context") {
            format!("The model's context window is too small for this build (a build needs about 16,000 tokens). Load the model with a larger context length in LM Studio, or pick a cloud provider. Details: {e}")
        } else {
            e
        }
    })?;
    let mut advice = azprice_bicep::parse_advice(&reply);
    advice.provider = p.label().into();
    advice.model = cfg.model.clone();
    advice.created_at = now_iso.into();
    advice.sources = notes.into_iter().map(|n| n.url).collect();
    Ok(advice)
}
