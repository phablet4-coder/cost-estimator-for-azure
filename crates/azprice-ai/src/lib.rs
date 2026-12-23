//! AI providers for the app (decisions 16 and 17; the spec "AI providers").
//!
//! This crate holds the parts that need no network and no key store, so Docker can test them:
//! the settings file, the consent rules, each provider's request and reply shape, and the
//! scrubbing that keeps a key out of error text. The app sends the requests and keeps the keys
//! in Windows Credential Manager.
//!
//! The AI only extracts a design or gives advice on a build. It never prices, adds up, writes
//! Bicep or passes a check.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

// -- Providers ------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Provider {
    Anthropic,
    OpenAi,
    Gemini,
    OllamaCloud,
    OpenAiCompatible,
}

pub const ALL_PROVIDERS: [Provider; 5] =
    [Provider::Anthropic, Provider::OpenAi, Provider::Gemini, Provider::OllamaCloud, Provider::OpenAiCompatible];

impl Provider {
    pub fn id(self) -> &'static str {
        match self {
            Provider::Anthropic => "anthropic",
            Provider::OpenAi => "openai",
            Provider::Gemini => "gemini",
            Provider::OllamaCloud => "ollama-cloud",
            Provider::OpenAiCompatible => "openai-compatible",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Provider::Anthropic => "Anthropic (Claude)",
            Provider::OpenAi => "OpenAI (ChatGPT)",
            Provider::Gemini => "Google (Gemini)",
            Provider::OllamaCloud => "Ollama Cloud",
            Provider::OpenAiCompatible => "OpenAI-compatible URL",
        }
    }

    pub fn from_id(id: &str) -> Result<Provider, String> {
        ALL_PROVIDERS.into_iter().find(|p| p.id() == id).ok_or_else(|| format!("Unknown AI provider '{id}'."))
    }

    /// Model to preselect when the user has not picked one. Empty: the user picks from the list.
    pub fn default_model(self) -> &'static str {
        match self {
            Provider::Anthropic => "claude-opus-5-5",
            _ => "",
        }
    }

    /// Whether this provider needs an API key. A local OpenAI-compatible server usually does not.
    pub fn needs_key(self) -> bool {
        self != Provider::OpenAiCompatible
    }
}

// -- Settings (`ai.json`) -------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Remembered {
    Always,
    Never,
}

/// What `ai.json` holds. Never a key: keys live in Windows Credential Manager.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiConfig {
    /// A provider id. Files written before task 011 have none and keep the local URL setup.
    #[serde(default = "default_provider")]
    pub provider: String,
    /// Only used by the OpenAI-compatible provider.
    #[serde(default = "default_base_url")]
    pub base_url: String,
    #[serde(default)]
    pub model: String,
    /// Remembered consent per provider id.
    #[serde(default)]
    pub consent: BTreeMap<String, Remembered>,
}

fn default_provider() -> String {
    Provider::OpenAiCompatible.id().into()
}

fn default_base_url() -> String {
    "http://127.0.0.1:1234/v1".into()
}

impl Default for AiConfig {
    fn default() -> Self {
        AiConfig { provider: default_provider(), base_url: default_base_url(), model: String::new(), consent: BTreeMap::new() }
    }
}

impl AiConfig {
    pub fn provider(&self) -> Result<Provider, String> {
        Provider::from_id(&self.provider)
    }
}

// -- Consent (decision 17) ------------------------------------------------------------------------

/// True only for http(s) URLs whose host is exactly localhost, 127.0.0.1 or ::1.
/// Anything else, including look-alikes such as `localhost.example.com`, counts as the internet.
pub fn is_local_url(url: &str) -> bool {
    let u = url.trim();
    let lower = u.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("http://") {
        r
    } else if let Some(r) = lower.strip_prefix("https://") {
        r
    } else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return false; // user info can hide the real host
    }
    let host = if let Some(v6) = authority.strip_prefix('[') {
        match v6.split_once(']') {
            Some((h, after)) if after.is_empty() || after.starts_with(':') => h,
            _ => return false,
        }
    } else {
        authority.split(':').next().unwrap_or("")
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

/// Whether a request to this provider leaves the machine.
pub fn is_cloud(provider: Provider, base_url: &str) -> bool {
    !(provider == Provider::OpenAiCompatible && is_local_url(base_url))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsentRequest {
    pub provider: String,
    pub provider_label: String,
    /// What will be sent, in one sentence for the dialog.
    pub purpose: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Gate {
    Send,
    Blocked(String),
    Ask(ConsentRequest),
}

/// The consent check, run before a request is built. `once` is a one-time "Allow this time"
/// the app holds in memory for the next request only.
pub fn gate(cfg: &AiConfig, once: bool, purpose: &str) -> Result<Gate, String> {
    let p = cfg.provider()?;
    if !is_cloud(p, &cfg.base_url) {
        return Ok(Gate::Send);
    }
    Ok(match cfg.consent.get(p.id()) {
        Some(Remembered::Never) => {
            Gate::Blocked(format!("Blocked: you chose Never for {}. Reset it in AI Setup to use it again.", p.label()))
        }
        Some(Remembered::Always) => Gate::Send,
        None if once => Gate::Send,
        None => Gate::Ask(ConsentRequest {
            provider: p.id().into(),
            provider_label: p.label().into(),
            purpose: format!("{purpose} will be sent to {} over the public internet.", p.label()),
        }),
    })
}

/// Prefix of the error a command returns when the UI must ask first. The JSON follows it.
pub const CONSENT_NEEDED: &str = "CONSENT_NEEDED ";

pub fn consent_error(req: &ConsentRequest) -> String {
    format!("{CONSENT_NEEDED}{}", serde_json::to_string(req).unwrap_or_default())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Always,
    Once,
    Cancel,
    Never,
}

impl Choice {
    pub fn from_id(s: &str) -> Result<Choice, String> {
        match s {
            "always" => Ok(Choice::Always),
            "once" => Ok(Choice::Once),
            "cancel" => Ok(Choice::Cancel),
            "never" => Ok(Choice::Never),
            _ => Err(format!("Unknown consent choice '{s}'.")),
        }
    }
}

/// Applies a dialog answer to the settings. Returns true when the app should hold a one-time grant.
pub fn apply_choice(cfg: &mut AiConfig, provider: Provider, choice: Choice) -> bool {
    match choice {
        Choice::Always => {
            cfg.consent.insert(provider.id().into(), Remembered::Always);
            false
        }
        Choice::Never => {
            cfg.consent.insert(provider.id().into(), Remembered::Never);
            false
        }
        Choice::Once => true,
        Choice::Cancel => false,
    }
}

// -- Keys -------------------------------------------------------------------------------------------

/// The last 4 characters of a key, for the settings screen. Short keys show nothing.
pub fn key_hint(key: &str) -> String {
    let k: Vec<char> = key.trim().chars().collect();
    if k.len() < 8 {
        return String::new();
    }
    k[k.len() - 4..].iter().collect()
}

/// Removes the key (and any bearer token, case-insensitively) from text before it reaches the UI or a log.
pub fn scrub(text: &str, key: &str) -> String {
    let mut out = text.to_string();
    let key = key.trim();
    if key.len() >= 4 {
        out = out.replace(key, "***");
    }
    // Belt and braces: any "Bearer <token>" (any ASCII case) that is not the key we know.
    let mut cleaned = String::with_capacity(out.len());
    let mut rest = out.as_str();
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(i) = lower.find("bearer ") else {
            break;
        };
        cleaned.push_str(&rest[..i + 7]);
        let after = &rest[i + 7..];
        let end = after.find(|c: char| c.is_whitespace() || c == '"' || c == '\'').unwrap_or(after.len());
        cleaned.push_str(if end > 0 { "***" } else { "" });
        rest = &after[end..];
    }
    cleaned.push_str(rest);
    cleaned
}

// -- Requests and replies ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct HttpRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Value>,
}

pub const ANTHROPIC_VERSION: &str = "2026-10-21";
const ANTHROPIC_FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Claude models that take the server-side refusal fallback.
const ANTHROPIC_FALLBACK_MODELS: [&str; 5] = ["claude-opus-5-5", "claude-sonnet-5-5", "claude-fable-5-2", "claude-fable-5-1", "claude-opus-5"];
const MAX_TOKENS: u32 = 16000;

/// Validates an OpenAI-compatible base URL: must be http(s), no userinfo or whitespace,
/// and non-local URLs must use https:// so API keys and design documents are never sent in cleartext.
pub fn validate_base_url(url: &str) -> Result<String, String> {
    let u = url.trim().trim_end_matches('/');
    if u.is_empty() {
        return Err("Enter a base URL for the OpenAI-compatible provider.".into());
    }
    // A backslash reads as a slash to the HTTP client, which would hide the real host.
    if u.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return Err("The base URL cannot contain spaces, backslashes or control characters.".into());
    }
    let lower = u.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") {
        r
    } else if let Some(r) = lower.strip_prefix("http://") {
        if !is_local_url(u) {
            return Err("Remote OpenAI-compatible URLs must use https:// (http:// is only allowed for localhost, 127.0.0.1 or ::1).".into());
        }
        r
    } else {
        return Err("The base URL must start with https:// (or http:// for a local server).".into());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("The base URL must have a valid host and must not include credentials.".into());
    }
    Ok(u.to_string())
}

/// The name a provider's key is stored under. A compatible provider can be any server, so its key
/// belongs to one scheme, host and port and is never sent anywhere else.
pub fn key_account(provider: Provider, base_url: &str) -> Result<String, String> {
    if provider != Provider::OpenAiCompatible {
        return Ok(provider.id().to_string());
    }
    let url = validate_base_url(base_url)?.to_ascii_lowercase();
    let (scheme, rest) = url.split_once("://").ok_or("The base URL has no scheme.")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    Ok(format!("{}@{scheme}://{authority}", provider.id()))
}

/// Model names go into a URL path for Gemini, so only plain characters are accepted.
fn safe_model(model: &str) -> Result<&str, String> {
    let m = model.trim();
    if m.is_empty() {
        return Err("Pick a model first.".into());
    }
    if !m.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '/')) || m.contains("..") {
        return Err(format!("'{m}' is not a valid model name."));
    }
    Ok(m)
}

fn bearer(key: &str) -> Vec<(String, String)> {
    if key.trim().is_empty() {
        vec![]
    } else {
        vec![("Authorization".into(), format!("Bearer {}", key.trim()))]
    }
}

/// Caps the reply length on an OpenAI-compatible server, where a small local model can repeat
/// itself until its context is full. Other providers are left alone: their own limits apply, and
/// reasoning models count thinking against a cap.
pub fn cap_output(req: &mut HttpRequest, p: Provider, max_tokens: u32) {
    if p == Provider::OpenAiCompatible {
        if let Some(body) = req.body.as_mut() {
            body["max_tokens"] = json!(max_tokens);
        }
    }
}

/// One chat turn: a system prompt and one user message, text back.
pub fn chat_request(p: Provider, base_url: &str, key: &str, model: &str, system: &str, user: &str) -> Result<HttpRequest, String> {
    let model = safe_model(model)?;
    if p.needs_key() && key.trim().is_empty() {
        return Err(format!("No API key saved for {}. Add one in AI Setup.", p.label()));
    }
    Ok(match p {
        Provider::Anthropic => {
            let mut headers = vec![
                ("x-api-key".into(), key.trim().to_string()),
                ("anthropic-version".into(), ANTHROPIC_VERSION.into()),
            ];
            let mut body = json!({
                "model": model,
                "max_tokens": MAX_TOKENS,
                "system": system,
                "messages": [{"role": "user", "content": user}]
            });
            if ANTHROPIC_FALLBACK_MODELS.contains(&model) {
                headers.push(("anthropic-beta".into(), ANTHROPIC_FALLBACK_BETA.into()));
                body["fallbacks"] = json!("default");
            }
            HttpRequest { method: "POST", url: "https://api.anthropic.com/v1/messages".into(), headers, body: Some(body) }
        }
        Provider::OpenAi | Provider::OpenAiCompatible => {
            let url = if p == Provider::OpenAi {
                "https://api.openai.com/v1/chat/completions".to_string()
            } else {
                format!("{}/chat/completions", validate_base_url(base_url)?)
            };
            let body = json!({
                "model": model,
                "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}]
            });
            HttpRequest { method: "POST", url, headers: bearer(key), body: Some(body) }
        }
        Provider::Gemini => HttpRequest {
            method: "POST",
            url: format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"),
            headers: vec![("x-goog-api-key".into(), key.trim().to_string())],
            body: Some(json!({
                "systemInstruction": {"parts": [{"text": system}]},
                "contents": [{"role": "user", "parts": [{"text": user}]}]
            })),
        },
        Provider::OllamaCloud => HttpRequest {
            method: "POST",
            url: "https://ollama.com/api/chat".into(),
            headers: bearer(key),
            body: Some(json!({
                "model": model,
                "stream": false,
                "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}]
            })),
        },
    })
}

/// The text of a chat reply, or why there is none.
pub fn parse_chat(p: Provider, v: &Value) -> Result<String, String> {
    let text = match p {
        Provider::Anthropic => {
            match v["stop_reason"].as_str() {
                Some("refusal") => return Err("Claude declined this request.".into()),
                Some("max_tokens") => return Err("The reply was cut off at the length limit. Try a shorter document.".into()),
                _ => {}
            }
            v["content"]
                .as_array()
                .map(|blocks| {
                    blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("")
                })
                .unwrap_or_default()
        }
        Provider::OpenAi | Provider::OpenAiCompatible => {
            if v["choices"][0]["finish_reason"] == "length" {
                return Err("The reply was cut off at the length limit. Try a shorter document.".into());
            }
            v["choices"][0]["message"]["content"].as_str().unwrap_or_default().to_string()
        }
        Provider::Gemini => v["candidates"][0]["content"]["parts"]
            .as_array()
            .map(|parts| parts.iter().filter_map(|x| x["text"].as_str()).collect::<Vec<_>>().join(""))
            .unwrap_or_default(),
        Provider::OllamaCloud => v["message"]["content"].as_str().unwrap_or_default().to_string(),
    };
    if text.trim().is_empty() {
        Err(format!("{} returned no text.", p.label()))
    } else {
        Ok(text)
    }
}

pub fn models_request(p: Provider, base_url: &str, key: &str) -> Result<HttpRequest, String> {
    if p.needs_key() && key.trim().is_empty() {
        return Err(format!("No API key saved for {}. Add one in AI Setup.", p.label()));
    }
    Ok(match p {
        Provider::Anthropic => HttpRequest {
            method: "GET",
            url: "https://api.anthropic.com/v1/models?limit=100".into(),
            headers: vec![("x-api-key".into(), key.trim().into()), ("anthropic-version".into(), ANTHROPIC_VERSION.into())],
            body: None,
        },
        Provider::OpenAi => HttpRequest { method: "GET", url: "https://api.openai.com/v1/models".into(), headers: bearer(key), body: None },
        Provider::OpenAiCompatible => {
            HttpRequest { method: "GET", url: format!("{}/models", validate_base_url(base_url)?), headers: bearer(key), body: None }
        }
        Provider::Gemini => HttpRequest {
            method: "GET",
            url: "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1000".into(),
            headers: vec![("x-goog-api-key".into(), key.trim().into())],
            body: None,
        },
        Provider::OllamaCloud => HttpRequest { method: "GET", url: "https://ollama.com/api/tags".into(), headers: bearer(key), body: None },
    })
}

/// Chat-capable model ids from a models list, sorted.
pub fn parse_models(p: Provider, v: &Value) -> Vec<String> {
    let mut out: Vec<String> = match p {
        Provider::Anthropic | Provider::OpenAi | Provider::OpenAiCompatible => {
            v["data"].as_array().map(|a| a.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect()).unwrap_or_default()
        }
        Provider::Gemini => v["models"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|m| {
                        m["supportedGenerationMethods"].as_array().map(|g| g.iter().any(|x| x == "generateContent")).unwrap_or(false)
                    })
                    .filter_map(|m| m["name"].as_str().map(|n| n.trim_start_matches("models/").to_string()))
                    .collect()
            })
            .unwrap_or_default(),
        Provider::OllamaCloud => {
            v["models"].as_array().map(|a| a.iter().filter_map(|m| m["name"].as_str().map(String::from)).collect()).unwrap_or_default()
        }
    };
    // Models that cannot chat.
    const SKIP: [&str; 9] = ["embed", "whisper", "tts", "dall-e", "image", "audio", "moderation", "transcribe", "realtime"];
    out.retain(|m| {
        let l = m.to_ascii_lowercase();
        !SKIP.iter().any(|s| l.contains(s))
    });
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod key_account_tests {
    use super::{key_account, Provider};

    #[test]
    fn a_compatible_key_belongs_to_one_server() {
        let a = |u| key_account(Provider::OpenAiCompatible, u).unwrap();
        assert_eq!(a("https://One.example/v1"), a("https://one.example/other/"));
        assert_ne!(a("https://one.example/v1"), a("https://two.example/v1"));
        assert_ne!(a("http://127.0.0.1:1234/v1"), a("http://127.0.0.1:11434/v1"));
        assert!(key_account(Provider::OpenAiCompatible, "").is_err());
        assert!(key_account(Provider::OpenAiCompatible, "https://\\/a.example/v1").is_err());
    }
}
