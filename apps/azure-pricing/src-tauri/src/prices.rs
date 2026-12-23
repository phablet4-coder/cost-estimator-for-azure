//! Price rows from the local cache, or from the Retail Prices API when the cache is missing or old.
//!
//! The API throttles hard (HTTP 429 after a few quick calls), so every read goes through the cache,
//! fetches back off and retry, and one pricing run never fetches the same filter twice.

use azprice_core::engine::PriceSource;
use azprice_core::price::{parse_page, PriceRow, API_ENDPOINT, API_VERSION};
use azprice_core::select::MeterSpec;
use azprice_core::store::Store;
use reqwest::blocking::Client;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Cached prices older than this are fetched again.
pub const MAX_AGE_SECS: i64 = 7 * 24 * 3600;
const MAX_ROWS: usize = 5000;
const MAX_PAGES: usize = 100;
const ALLOWED_PRICE_PREFIX: &str = "https://prices.azure.com/";

pub fn now_epoch() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Fetch every page for one OData filter. Returns the raw items as a JSON array string and the rows.
pub fn fetch_filter(http: &Client, filter: &str) -> Result<(String, Vec<PriceRow>), String> {
    let mut url = Some(format!(
        "{API_ENDPOINT}?api-version={API_VERSION}&$filter={}",
        encode(filter)
    ));
    let mut raw_items: Vec<serde_json::Value> = Vec::new();
    let mut rows: Vec<PriceRow> = Vec::new();
    let mut pages = 0usize;
    while let Some(u) = url.take() {
        if !u.starts_with(ALLOWED_PRICE_PREFIX) {
            return Err("Price API returned an unexpected NextPageLink host.".into());
        }
        pages += 1;
        if pages > MAX_PAGES {
            break;
        }
        let body = get_with_backoff(http, &u)?;
        let page = parse_page(&body)?;
        let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
        if let Some(items) = v.get("Items").and_then(|i| i.as_array()) {
            raw_items.extend(items.iter().cloned());
        }
        rows.extend(page.items);
        if rows.len() >= MAX_ROWS {
            break;
        }
        url = page.next_page_link.filter(|s| !s.is_empty());
        if url.is_some() {
            std::thread::sleep(Duration::from_millis(600));
        }
    }
    let raw = serde_json::to_string(&raw_items).map_err(|e| e.to_string())?;
    Ok((raw, rows))
}

fn get_with_backoff(http: &Client, url: &str) -> Result<String, String> {
    let mut wait = 4u64;
    let mut last_status = 429u16;
    for _ in 0..8 {
        let res = http.get(url).timeout(Duration::from_secs(60)).send().map_err(|e| format!("Price API: {e}"))?;
        let status = res.status().as_u16();
        if status == 429 || status >= 500 {
            last_status = status;
            let retry_after = res
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .map(|s| s.clamp(1, 60));
            std::thread::sleep(Duration::from_secs(retry_after.unwrap_or(wait)));
            wait = (wait * 2).min(40);
            continue;
        }
        if !res.status().is_success() {
            let text = res.text().unwrap_or_default();
            return Err(format!("Price API HTTP {status}: {}", text.chars().take(300).collect::<String>()));
        }
        return res.text().map_err(|e| e.to_string());
    }
    Err(format!("Price API kept refusing (HTTP {last_status}). Try again in a minute; cached prices are still used."))
}

/// Percent-encode a query value (RFC 3986 unreserved characters pass through).
fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// A price source for one pricing run.
pub struct CachedApi<'a> {
    pub store: &'a Mutex<Store>,
    pub http: &'a Client,
    pub refresh: bool,
    pub seen: HashMap<String, Vec<PriceRow>>,
    pub fetched: usize,
    pub from_cache: usize,
    pub stale_used: usize,
}

impl<'a> CachedApi<'a> {
    pub fn new(store: &'a Mutex<Store>, http: &'a Client, refresh: bool) -> Self {
        CachedApi { store, http, refresh, seen: HashMap::new(), fetched: 0, from_cache: 0, stale_used: 0 }
    }
}

impl PriceSource for CachedApi<'_> {
    fn rows_for(&mut self, spec: &MeterSpec) -> Result<Vec<PriceRow>, String> {
        let filter = spec.odata_filter();
        if let Some(rows) = self.seen.get(&filter) {
            return Ok(rows.clone());
        }
        let cached = self.store.lock().map_err(|e| e.to_string())?.cache_get(&filter)?;
        if let Some((t, rows)) = &cached {
            if !self.refresh && now_epoch() - t < MAX_AGE_SECS {
                self.from_cache += 1;
                self.seen.insert(filter, rows.clone());
                return Ok(rows.clone());
            }
        }
        match fetch_filter(self.http, &filter) {
            Ok((raw, rows)) => {
                // Only cache complete result sets; truncated responses should not poison the 7-day cache.
                if rows.len() < MAX_ROWS {
                    self.store.lock().map_err(|e| e.to_string())?.cache_put(&filter, now_epoch(), &raw, rows.len())?;
                }
                self.fetched += 1;
                self.seen.insert(filter, rows.clone());
                Ok(rows)
            }
            Err(e) => match cached {
                // Offline or throttled: an older price beats no price, and the UI says so.
                Some((_, rows)) => {
                    self.stale_used += 1;
                    self.seen.insert(filter, rows.clone());
                    Ok(rows)
                }
                None => Err(e),
            },
        }
    }
}
