//! Compare two priced estimates: the totals, where they differ (by environment, region and
//! category), and resource by resource what changed and what it costs.
//!
//! Typical use: duplicate an estimate, change one decision (Firewall Premium to Standard, DDoS
//! IP Protection to Network Protection, a VM size), and compare the two. All money is decimal.

use crate::engine::EstimateResult;
use crate::model::{Estimate, Resource};
use rust_decimal::Decimal;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GroupDiff {
    pub key: String,
    pub a: Decimal,
    pub b: Decimal,
    pub delta: Decimal,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ResourceDiff {
    pub name: String,
    pub kind: String,
    pub environment: String,
    pub region: String,
    /// Monthly cost in A, or None when the resource is not in A.
    pub a: Option<Decimal>,
    pub b: Option<Decimal>,
    pub delta: Decimal,
    /// What differs in the resource's settings, for example "tier: Premium -> Standard".
    pub changes: Vec<String>,
    /// A line of this resource has an error or needs input on that side, so its total is too low.
    pub a_incomplete: bool,
    pub b_incomplete: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub a_name: String,
    pub b_name: String,
    pub a_total: Decimal,
    pub b_total: Decimal,
    pub delta: Decimal,
    pub by_environment: Vec<GroupDiff>,
    pub by_environment_region: Vec<GroupDiff>,
    pub by_category: Vec<GroupDiff>,
    /// Only resources that differ in cost or settings, largest change first.
    pub resources: Vec<ResourceDiff>,
    pub unchanged_count: usize,
    pub a_errors: usize,
    pub b_errors: usize,
}

fn groups(a: &BTreeMap<String, Decimal>, b: &BTreeMap<String, Decimal>) -> Vec<GroupDiff> {
    let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    keys.into_iter()
        .map(|k| {
            let (x, y) = (a.get(k).copied().unwrap_or_default(), b.get(k).copied().unwrap_or_default());
            GroupDiff { key: k.clone(), a: x, b: y, delta: y - x }
        })
        .collect()
}

fn flat_env_region(m: &BTreeMap<String, BTreeMap<String, Decimal>>) -> BTreeMap<String, Decimal> {
    m.iter().flat_map(|(e, rs)| rs.iter().map(move |(r, v)| (format!("{e} / {r}"), *v))).collect()
}

/// The settings that change what a resource costs or deploys, as (name, value) pairs.
fn settings(r: &Resource) -> BTreeMap<String, String> {
    let mut m: BTreeMap<String, String> = r.params.iter().map(|(k, v)| (k.clone(), v.trim().to_string())).collect();
    m.insert("quantity".into(), r.quantity.to_string());
    m.insert("hours".into(), r.hours.normalize().to_string());
    m.insert("commitment".into(), r.commitment.clone());
    m.insert("environment".into(), r.environment.clone());
    m.insert("region".into(), r.region.clone());
    m
}

fn changes(a: &Resource, b: &Resource) -> Vec<String> {
    let (sa, sb) = (settings(a), settings(b));
    let keys: BTreeSet<&String> = sa.keys().chain(sb.keys()).collect();
    let show = |v: Option<&String>| v.filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| "(none)".into());
    keys.into_iter()
        .filter(|k| sa.get(*k).filter(|s| !s.is_empty()) != sb.get(*k).filter(|s| !s.is_empty()))
        .map(|k| format!("{k}: {} -> {}", show(sa.get(k)), show(sb.get(k))))
        .collect()
}

fn incomplete(res: &EstimateResult, id: &str) -> bool {
    res.lines.iter().any(|l| l.resource_id == id && l.error.is_some())
}

/// Compare A (the baseline) with B. Resources match by id (a duplicated estimate keeps its ids),
/// then by kind, name, environment and region.
pub fn compare(a_est: &Estimate, a: &EstimateResult, b_est: &Estimate, b: &EstimateResult) -> Comparison {
    let key = |r: &Resource| (r.kind.clone(), r.name.trim().to_lowercase(), r.environment.clone(), r.region.clone());
    let mut used_b: BTreeSet<usize> = BTreeSet::new();
    let mut pairs: Vec<(Option<&Resource>, Option<&Resource>)> = Vec::new();
    for ra in &a_est.resources {
        let found = b_est.resources.iter().position(|rb| rb.id == ra.id).filter(|i| !used_b.contains(i)).or_else(|| {
            b_est.resources.iter().enumerate().position(|(i, rb)| !used_b.contains(&i) && key(rb) == key(ra))
        });
        match found {
            Some(i) => {
                used_b.insert(i);
                pairs.push((Some(ra), Some(&b_est.resources[i])));
            }
            None => pairs.push((Some(ra), None)),
        }
    }
    for (i, rb) in b_est.resources.iter().enumerate() {
        if !used_b.contains(&i) {
            pairs.push((None, Some(rb)));
        }
    }

    let cost = |res: &EstimateResult, r: &Resource| res.totals.by_resource.get(&r.id).copied().unwrap_or_default();
    let mut resources = Vec::new();
    let mut unchanged_count = 0;
    for (ra, rb) in pairs {
        let ca = ra.map(|r| cost(a, r));
        let cb = rb.map(|r| cost(b, r));
        let ch = match (ra, rb) {
            (Some(x), Some(y)) => changes(x, y),
            (Some(_), None) => vec!["removed in B".into()],
            (None, Some(_)) => vec!["added in B".into()],
            (None, None) => unreachable!(),
        };
        let delta = cb.unwrap_or_default() - ca.unwrap_or_default();
        if ch.is_empty() && delta.is_zero() {
            unchanged_count += 1;
            continue;
        }
        let r = rb.or(ra).expect("one side");
        resources.push(ResourceDiff {
            name: r.name.clone(),
            kind: r.kind.clone(),
            environment: r.environment.clone(),
            region: r.region.clone(),
            a: ca,
            b: cb,
            delta,
            changes: ch,
            a_incomplete: ra.is_some_and(|x| incomplete(a, &x.id)),
            b_incomplete: rb.is_some_and(|y| incomplete(b, &y.id)),
        });
    }
    resources.sort_by(|x, y| y.delta.abs().cmp(&x.delta.abs()).then_with(|| x.name.cmp(&y.name)));

    Comparison {
        a_name: a_est.name.clone(),
        b_name: b_est.name.clone(),
        a_total: a.totals.monthly,
        b_total: b.totals.monthly,
        delta: b.totals.monthly - a.totals.monthly,
        by_environment: groups(&a.totals.by_environment, &b.totals.by_environment),
        by_environment_region: groups(&flat_env_region(&a.totals.by_environment_region), &flat_env_region(&b.totals.by_environment_region)),
        by_category: groups(&a.totals.by_category, &b.totals.by_category),
        resources,
        unchanged_count,
        a_errors: a.totals.error_count,
        b_errors: b.totals.error_count,
    }
}
