//! AI provider calls and API keys (task 011, decisions 16 and 17).
//!
//! Keys live in Windows Credential Manager (service `cost-estimator-for-azure`, one entry per
//! provider) and are read only here, just before a request. No function returns a whole key,
//! and every error passes through `scrub` so a key never reaches the UI or a log.
//! Request and reply shapes, and the consent rules, are in the `azprice-ai` crate.

use azprice_ai::{chat_request, gate, is_local_url, key_account, models_request, parse_chat, parse_models, scrub, AiConfig, Gate, HttpRequest, Provider};
use reqwest::blocking::Client;
use serde_json::Value;
use std::time::Duration;

const SERVICE: &str = "cost-estimator-for-azure";

fn entry(p: Provider, base_url: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, &key_account(p, base_url)?).map_err(|e| format!("Windows Credential Manager: {e}"))
}

/// The key saved for this provider (and, for a compatible provider, this server), or empty.
pub fn get_key(p: Provider, base_url: &str) -> Result<String, String> {
    // No usable address yet means no key, not an error: the setup screen asks while the user types.
    if key_account(p, base_url).is_err() {
        return Ok(String::new());
    }
    match entry(p, base_url)?.get_password() {
        Ok(k) => Ok(k),
        Err(keyring::Error::NoEntry) => Ok(String::new()),
        Err(e) => Err(format!("Windows Credential Manager: {e}")),
    }
}

pub fn set_key(p: Provider, base_url: &str, key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("The key is empty.".into());
    }
    entry(p, base_url)?.set_password(key).map_err(|e| scrub(&format!("Windows Credential Manager: {e}"), key))
}

pub fn clear_key(p: Provider, base_url: &str) -> Result<(), String> {
    match entry(p, base_url)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Windows Credential Manager: {e}")),
    }
}

fn send(http: &Client, p: Provider, req: &HttpRequest, key: &str, timeout: Duration) -> Result<Value, String> {
    // A server on this computer is called directly. A system proxy (HTTP_PROXY) would otherwise
    // receive the design, although the app treats the call as local and asks for no consent.
    let direct;
    let http = if is_local_url(&req.url) {
        direct = Client::builder()
            .user_agent(concat!("cost-estimator-for-azure/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .map_err(|e| scrub(&format!("{}: {e}", p.label()), key))?;
        &direct
    } else {
        http
    };
    let mut b = match req.method {
        "GET" => http.get(&req.url),
        _ => http.post(&req.url),
    }
    .timeout(timeout);
    for (k, v) in &req.headers {
        b = b.header(k.as_str(), v.as_str());
    }
    if let Some(body) = &req.body {
        b = b.json(body);
    }
    let res = b.send().map_err(|e| scrub(&format!("{}: {e}", p.label()), key))?;
    let status = res.status().as_u16();
    let text = res.text().map_err(|e| scrub(&format!("{}: {e}", p.label()), key))?;
    if !(200..300).contains(&status) {
        let detail: String = text.chars().take(400).collect();
        return Err(scrub(&format!("{} returned HTTP {status}: {detail}", p.label()), key));
    }
    serde_json::from_str(&text).map_err(|e| scrub(&format!("{}: the reply was not JSON ({e})", p.label()), key))
}

/// Runs the consent check. `once` is the one-time grant the command took from app state.
/// Returns the error the UI turns into the consent dialog, or a block message.
pub fn check_consent(cfg: &AiConfig, once: bool, purpose: &str) -> Result<(), String> {
    match gate(cfg, once, purpose)? {
        Gate::Send => Ok(()),
        Gate::Blocked(msg) => Err(msg),
        Gate::Ask(req) => Err(azprice_ai::consent_error(&req)),
    }
}

/// One chat turn with the configured provider. Call `check_consent` first.
pub fn chat(http: &Client, cfg: &AiConfig, model: &str, system: &str, user: &str) -> Result<String, String> {
    chat_capped(http, cfg, model, system, user, None)
}

/// `chat` with a reply cap for OpenAI-compatible servers (see `azprice_ai::cap_output`).
pub fn chat_capped(http: &Client, cfg: &AiConfig, model: &str, system: &str, user: &str, max_tokens: Option<u32>) -> Result<String, String> {
    let p = cfg.provider()?;
    let key = get_key(p, &cfg.base_url)?;
    let mut req = chat_request(p, &cfg.base_url, &key, model, system, user)?;
    if let Some(n) = max_tokens {
        azprice_ai::cap_output(&mut req, p, n);
    }
    let v = send(http, p, &req, &key, Duration::from_secs(900))?;
    parse_chat(p, &v).map_err(|e| scrub(&e, &key))
}

/// Chat-capable models. Sends only the key, no design data, so it needs no consent.
/// A compatible provider gets only the key saved for this server.
pub fn list_models(http: &Client, p: Provider, base_url: &str) -> Result<Vec<String>, String> {
    let key = get_key(p, base_url)?;
    let req = models_request(p, base_url, &key)?;
    let v = send(http, p, &req, &key, Duration::from_secs(15))?;
    Ok(parse_models(p, &v))
}

/// "Test connection": a one-word prompt with no design data.
pub fn test(http: &Client, cfg: &AiConfig) -> Result<String, String> {
    let key = cfg.provider().ok().and_then(|p| get_key(p, &cfg.base_url).ok()).unwrap_or_default();
    let reply = chat(http, cfg, &cfg.model, "Reply with the single word OK.", "Connection test.")?;
    Ok(scrub(&reply.chars().take(200).collect::<String>(), &key))
}
