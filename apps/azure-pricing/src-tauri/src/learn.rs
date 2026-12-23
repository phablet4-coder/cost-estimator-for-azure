//! Microsoft Learn MCP (https://learn.microsoft.com/api/mcp): grounds design decisions and
//! pricing rules in official documentation. Public, no sign-in.

use reqwest::blocking::Client;
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Duration;

const LEARN_MCP: &str = "https://learn.microsoft.com/api/mcp";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnDoc {
    pub title: String,
    pub url: String,
    pub content: String,
}

fn call(http: &Client, tool: &str, args: Value) -> Result<Value, String> {
    let res = http
        .post(LEARN_MCP)
        .timeout(Duration::from_secs(30))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}}))
        .send()
        .map_err(|e| format!("Learn MCP: {e}"))?;
    if !res.status().is_success() {
        return Err(format!("Learn MCP HTTP {}", res.status().as_u16()));
    }
    let body = res.text().map_err(|e| e.to_string())?;
    // Streamable HTTP may answer as server-sent events: take the last data line.
    let payload = body
        .lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .last()
        .map(|s| s.trim().to_string())
        .unwrap_or(body);
    serde_json::from_str(&payload).map_err(|e| format!("Learn MCP reply: {e}"))
}

/// Search Microsoft Learn.
pub fn search(http: &Client, query: &str, max: usize) -> Result<Vec<LearnDoc>, String> {
    let v = call(http, "microsoft_docs_search", json!({ "query": query }))?;
    let mut out = Vec::new();
    for c in v["result"]["content"].as_array().cloned().unwrap_or_default() {
        let text = c["text"].as_str().unwrap_or("");
        if let Ok(parsed) = serde_json::from_str::<Value>(text) {
            for r in parsed["results"].as_array().cloned().unwrap_or_default() {
                let raw_url = r["contentUrl"].as_str().or_else(|| r["url"].as_str()).unwrap_or("");
                let url = if raw_url.starts_with("https://learn.microsoft.com/") { raw_url.to_string() } else { String::new() };
                out.push(LearnDoc {
                    title: r["title"].as_str().unwrap_or("Microsoft Learn").to_string(),
                    url,
                    content: r["content"].as_str().unwrap_or("").chars().take(1500).collect(),
                });
            }
        }
    }
    out.truncate(max);
    Ok(out)
}
