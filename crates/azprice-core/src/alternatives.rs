//! Deterministic alternative configuration ("What-If") generator and pricer.
//!
//! Clones an estimate into concrete architectural or commitment variants, prices each one
//! through the same `rust_decimal` engine and local price cache, and compares them against
//! the baseline using `crate::compare::compare`.

use crate::compare::{compare, Comparison};
use crate::engine::{price_estimate, EstimateResult, PriceSource};
use crate::model::{Estimate, Resource};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlternativeScenario {
    pub id: String,
    pub title: String,
    pub category: String,
    pub summary: String,
    pub tradeoffs: Vec<String>,
    pub estimate: Estimate,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PricedAlternative {
    pub id: String,
    pub title: String,
    pub category: String,
    pub summary: String,
    pub tradeoffs: Vec<String>,
    pub monthly: Decimal,
    pub annual: Decimal,
    pub monthly_delta: Decimal,
    pub annual_delta: Decimal,
    /// Positive percentage means savings relative to baseline (e.g. 24.5 = 24.5% cheaper).
    pub percent_saved: Decimal,
    pub incomplete: bool,
    pub comparison: Comparison,
    pub estimate: Estimate,
}

fn is_nonprod(env: &str) -> bool {
    let e = env.trim().to_ascii_lowercase();
    e.contains("nonprod")
        || e.contains("non-prod")
        || e.contains("dev")
        || e.contains("test")
        || e.contains("stage")
        || e.contains("staging")
        || e.contains("qa")
        || e.contains("uat")
        || e.contains("sandbox")
}

fn clone_with_name(base: &Estimate, suffix: &str) -> Estimate {
    let mut e = base.clone();
    e.name = format!("{} ({suffix})", base.name);
    e
}

fn apply_commitment(resources: &mut [Resource], commit: &str, only_prod: bool) -> bool {
    let mut changed = false;
    for r in resources {
        if !matches!(r.kind.as_str(), "vm" | "vmss") {
            continue;
        }
        if only_prod && is_nonprod(&r.environment) {
            continue;
        }
        if r.commitment != commit {
            r.commitment = commit.into();
            changed = true;
        }
    }
    changed
}

fn apply_nonprod_schedule(resources: &mut [Resource]) -> bool {
    let target = Decimal::from(220); // ~10 hours/day, 22 weekdays/month
    let mut changed = false;
    for r in resources {
        if matches!(r.kind.as_str(), "vm" | "vmss") && is_nonprod(&r.environment) && r.hours > target {
            r.hours = target;
            changed = true;
        }
    }
    changed
}

fn apply_nonprod_lean_tiers(resources: &mut [Resource]) -> bool {
    let mut changed = false;
    for r in resources {
        if !is_nonprod(&r.environment) {
            continue;
        }
        match r.kind.as_str() {
            "sql-database" => {
                if matches!(r.params.get("zoneRedundant").map(String::as_str), Some("yes" | "true" | "1")) {
                    r.params.insert("zoneRedundant".into(), "no".into());
                    changed = true;
                }
            }
            "storage-blob" => {
                let cur = r.params.get("redundancy").map(String::as_str).unwrap_or("LRS");
                if !cur.eq_ignore_ascii_case("LRS") {
                    r.params.insert("redundancy".into(), "LRS".into());
                    // LRS has no geo-replication; clear geoGb so pricing does not fail on a geo meter.
                    r.params.remove("geoGb");
                    changed = true;
                }
            }
            "firewall" => {
                // Firewall defaults to Premium when tier is omitted.
                let cur = r.params.get("tier").map(String::as_str).unwrap_or("Premium");
                if cur.eq_ignore_ascii_case("Premium") {
                    r.params.insert("tier".into(), "Standard".into());
                    changed = true;
                }
            }
            "bastion" => {
                // Bastion uses `sku` (default Standard), not `tier`.
                let cur = r.params.get("sku").map(String::as_str).unwrap_or("Standard");
                if cur.eq_ignore_ascii_case("Standard") || cur.eq_ignore_ascii_case("Premium") {
                    r.params.insert("sku".into(), "Basic".into());
                    changed = true;
                }
            }
            _ => {}
        }
    }
    changed
}

fn apply_ddos_ip_protection(est: &mut Estimate) -> bool {
    // Count public IPs per environment so each DDoS plan only covers its own environment's IPs.
    let mut pips_by_env: BTreeMap<String, u32> = BTreeMap::new();
    for r in &est.resources {
        if r.kind == "public-ip" {
            let env = r.environment.trim().to_ascii_lowercase();
            *pips_by_env.entry(env).or_default() += r.quantity.max(1);
        }
    }
    let mut changed = false;
    for r in &mut est.resources {
        if r.kind == "ddos-network-protection" {
            let env = r.environment.trim().to_ascii_lowercase();
            let pip_count = pips_by_env.get(&env).copied().unwrap_or(0);
            if pip_count > 0 && pip_count <= 10 {
                r.kind = "ddos-ip-protection".into();
                r.quantity = pip_count;
                r.params = BTreeMap::new();
                r.notes = format!("Switched from DDoS Network Protection to per-IP Protection for {pip_count} public IP(s) in {}.", if r.environment.is_empty() { "this environment" } else { &r.environment });
                changed = true;
            }
        }
    }
    changed
}

/// Generates deterministic alternative configurations for `est`. Only scenarios that actually
/// modify at least one resource are returned.
pub fn generate_alternatives(est: &Estimate) -> Vec<AlternativeScenario> {
    let mut out = Vec::new();

    // 1. 1-Year Reserved Instances (compute)
    let mut ri1 = clone_with_name(est, "1-Year Reserved");
    if apply_commitment(&mut ri1.resources, "ri-1y", false) {
        out.push(AlternativeScenario {
            id: "commit-ri-1y".into(),
            title: "1-Year Reserved Compute".into(),
            category: "Commitment".into(),
            summary: "Switch all VMs and VM Scale Sets to 1-Year Reserved Instances.".into(),
            tradeoffs: vec![
                "1-year billing commitment on VM compute (Windows license stays pay-as-you-go).".into(),
                "Less flexibility to switch VM families compared to Savings Plans.".into(),
            ],
            estimate: ri1,
        });
    }

    // 2. 3-Year Reserved Instances (compute)
    let mut ri3 = clone_with_name(est, "3-Year Reserved");
    if apply_commitment(&mut ri3.resources, "ri-3y", false) {
        out.push(AlternativeScenario {
            id: "commit-ri-3y".into(),
            title: "3-Year Reserved Compute".into(),
            category: "Commitment".into(),
            summary: "Switch all VMs and VM Scale Sets to 3-Year Reserved Instances for the deepest compute discount.".into(),
            tradeoffs: vec![
                "3-year billing commitment on VM compute.".into(),
                "Best for steady-state workloads unlikely to shrink or move off VMs.".into(),
            ],
            estimate: ri3,
        });
    }

    // 3. 3-Year Savings Plan (compute)
    let mut sp3 = clone_with_name(est, "3-Year Savings Plan");
    if apply_commitment(&mut sp3.resources, "sp-3y", false) {
        out.push(AlternativeScenario {
            id: "commit-sp-3y".into(),
            title: "3-Year Azure Savings Plan".into(),
            category: "Commitment".into(),
            summary: "Apply a 3-Year Savings Plan across VMs and VM Scale Sets.".into(),
            tradeoffs: vec![
                "Slightly lower discount than 3-Year Reserved Instances, but applies flexibly across VM families and regions.".into(),
                "3-year hourly spend commitment.".into(),
            ],
            estimate: sp3,
        });
    }

    // 4. Nonprod business-hours schedule (220 hrs/month)
    let mut sched = clone_with_name(est, "Nonprod Business Hours");
    if apply_nonprod_schedule(&mut sched.resources) {
        out.push(AlternativeScenario {
            id: "nonprod-schedule".into(),
            title: "Nonprod Auto-Shutdown (220 hrs/mo)".into(),
            category: "Right-sizing".into(),
            summary: "Run Dev/Test/Nonprod VMs and Scale Sets 10 hours/day on weekdays (~220 hrs/month instead of 730).".into(),
            tradeoffs: vec![
                "Requires VM auto-shutdown/start automation (e.g., Azure Automation or DevTest schedules).".into(),
                "Managed disks and static IPs still bill 24/7 while VMs are deallocated.".into(),
            ],
            estimate: sched,
        });
    }

    // 5. Nonprod lean tiers
    let mut lean = clone_with_name(est, "Nonprod Lean Tiers");
    if apply_nonprod_lean_tiers(&mut lean.resources) {
        out.push(AlternativeScenario {
            id: "nonprod-lean-tiers".into(),
            title: "Lean Tiers for Nonprod".into(),
            category: "Right-sizing".into(),
            summary: "Use LRS storage, non-zone-redundant SQL, Firewall Standard (instead of Premium), and Bastion Basic in Nonprod.".into(),
            tradeoffs: vec![
                "Lower availability/feature parity between Nonprod and Prod.".into(),
                "Verify TLS inspection / IDPS testing isn't required in Nonprod before dropping Firewall Premium.".into(),
            ],
            estimate: lean,
        });
    }

    // 6. DDoS IP Protection vs Network Protection
    let mut ddos = clone_with_name(est, "DDoS IP Protection");
    if apply_ddos_ip_protection(&mut ddos) {
        out.push(AlternativeScenario {
            id: "ddos-ip-vs-network".into(),
            title: "DDoS IP Protection (Per-IP)".into(),
            category: "Security".into(),
            summary: "Replace DDoS Network Protection with DDoS IP Protection for small public-IP footprints (<= 10 IPs).".into(),
            tradeoffs: vec![
                "Substantially lower fixed monthly cost when protecting only a few public IPs.".into(),
                "Does not include DDoS Rapid Response support or DDoS cost protection.".into(),
            ],
            estimate: ddos,
        });
    }

    // 7. Combined balanced optimization (Prod 1Y RI + Nonprod schedule + Nonprod lean tiers + DDoS IP if applicable)
    let mut combined = clone_with_name(est, "Balanced Optimization");
    let c1 = apply_commitment(&mut combined.resources, "ri-1y", true);
    let c2 = apply_nonprod_schedule(&mut combined.resources);
    let c3 = apply_nonprod_lean_tiers(&mut combined.resources);
    let c4 = apply_ddos_ip_protection(&mut combined);
    let count = [c1, c2, c3, c4].into_iter().filter(|&x| x).count();
    if count >= 2 {
        out.push(AlternativeScenario {
            id: "combined-optimized".into(),
            title: "Balanced Optimization (Recommended)".into(),
            category: "Combined".into(),
            summary: "Combines 1-Year Reserved compute for Prod with business-hours auto-shutdown and lean tiers for Nonprod.".into(),
            tradeoffs: vec![
                "Keeps Production resilience and tiers intact while cutting waste in Nonprod.".into(),
                "Requires 1-year Prod compute commitment and Nonprod VM shutdown automation.".into(),
            ],
            estimate: combined,
        });
    }

    out
}

/// Evaluates and prices every applicable alternative against `baseline` using `src`.
/// Sorted by highest monthly savings first.
pub fn evaluate_alternatives(base: &Estimate, baseline: &EstimateResult, src: &mut dyn PriceSource) -> Vec<PricedAlternative> {
    let scenarios = generate_alternatives(base);
    let mut out = Vec::with_capacity(scenarios.len());
    for sc in scenarios {
        let res = price_estimate(&sc.estimate, src);
        let cmp = compare(base, baseline, &sc.estimate, &res);
        let monthly_delta = res.totals.monthly - baseline.totals.monthly;
        let annual_delta = res.totals.annual - baseline.totals.annual;
        let percent_saved = if baseline.totals.monthly > Decimal::ZERO {
            ((baseline.totals.monthly - res.totals.monthly) * Decimal::from(100) / baseline.totals.monthly).round_dp(1)
        } else {
            Decimal::ZERO
        };
        let incomplete = res.totals.error_count > 0 || baseline.totals.error_count > 0;
        out.push(PricedAlternative {
            id: sc.id,
            title: sc.title,
            category: sc.category,
            summary: sc.summary,
            tradeoffs: sc.tradeoffs,
            monthly: res.totals.monthly,
            annual: res.totals.annual,
            monthly_delta,
            annual_delta,
            percent_saved,
            incomplete,
            comparison: cmp,
            estimate: sc.estimate,
        });
    }
    // Complete alternatives always rank ahead of incomplete ones so a broken $0 line never
    // appears to be the "best saving".
    out.sort_by(|a, b| a.incomplete.cmp(&b.incomplete).then_with(|| a.monthly_delta.cmp(&b.monthly_delta)).then_with(|| a.id.cmp(&b.id)));
    out
}
