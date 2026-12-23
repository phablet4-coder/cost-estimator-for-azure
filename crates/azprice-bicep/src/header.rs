//! The cost comment at the top of every `main.bicep`, and the estimate fingerprint.

use azprice_core::engine::EstimateResult;
use azprice_core::model::Estimate;
use azprice_core::price::API_VERSION;
use rust_decimal::{Decimal, RoundingStrategy};
use sha2::{Digest, Sha256};

/// Stable SHA-256 of the estimate's content. Timestamps are left out so saving without changes
/// doesn't make a build look stale.
pub fn fingerprint(est: &Estimate) -> String {
    let mut e = est.clone();
    e.created_at.clear();
    e.updated_at.clear();
    let body = serde_json::to_string(&e).unwrap_or_default();
    let hash = Sha256::digest(body.as_bytes());
    hash.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Text from the estimate goes into comments: drop anything that could end the comment line.
fn clean(s: &str) -> String {
    s.chars().map(|c| if c.is_control() || c == '\u{2028}' || c == '\u{2029}' { ' ' } else { c }).collect::<String>().trim().to_string()
}

pub fn money(d: Decimal) -> String {
    let r = d.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);
    let s = format!("{:.2}", r.abs());
    let (int, frac) = s.split_once('.').unwrap_or((&s, "00"));
    let mut grouped = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    format!("{}${grouped}.{frac}", if r.is_sign_negative() && !r.is_zero() { "-" } else { "" })
}

pub fn cost_header(est: &Estimate, priced: &EstimateResult, fingerprint: &str, priced_at: &str) -> String {
    let t = &priced.totals;
    let rule = format!("// {}", "=".repeat(76));
    let mut l = vec![
        rule.clone(),
        format!("// Cost estimate: {}", clean(&est.name)),
        format!("// Estimate fingerprint: {}    Priced: {}    Currency: {}", clean(fingerprint), clean(priced_at), clean(&priced.currency)),
        format!("// Prices: Azure Retail Prices API {API_VERSION}; list prices before discounts and tax."),
        format!("// Monthly total: {}", money(t.monthly)),
    ];
    if t.error_count > 0 {
        l.push(format!("// WARNING: {} cost line(s) could not be priced and are NOT in the total.", t.error_count));
    }
    l.push("//".into());
    l.push("// By environment and region:".into());
    for (env, regions) in &t.by_environment_region {
        for (region, v) in regions {
            l.push(format!("//   {:<40} {:>14}", clean(&format!("{env} / {region}")), money(*v)));
        }
    }
    l.push("//".into());
    l.push("// By resource:".into());
    for r in &est.resources {
        if let Some(v) = t.by_resource.get(&r.id) {
            l.push(format!("//   {:<40} {:<22} {:>14}", clean(&r.name), clean(&r.kind), money(*v)));
        }
    }
    l.push("//".into());
    l.push("// This header is a snapshot. The app re-prices the estimate when the build is opened.".into());
    l.push(rule);
    l.join("\n") + "\n"
}
