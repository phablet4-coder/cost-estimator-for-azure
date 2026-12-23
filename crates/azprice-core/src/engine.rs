//! Price an estimate: expand every resource, fetch its meters, add it up.

use crate::cost::{graduated, reservation_monthly, savings_plan_hourly, Commitment};
use crate::model::{Estimate, Resource};
use crate::price::PriceRow;
use crate::rules::{expand, LineSpec};
use crate::select::{select_rows, MeterSpec};
use crate::unit::parse_unit;
use rust_decimal::Decimal;
use serde::Serialize;
use std::collections::BTreeMap;

/// Where price rows come from: the local cache and the API in the app, fixtures in tests.
pub trait PriceSource {
    /// Rows for this meter's OData filter (a superset is fine; selection is done here).
    fn rows_for(&mut self, spec: &MeterSpec) -> Result<Vec<PriceRow>, String>;
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LineResult {
    pub resource_id: String,
    pub resource_name: String,
    pub kind: String,
    pub environment: String,
    pub region: String,
    pub label: String,
    pub service_name: String,
    pub product_name: String,
    pub sku_name: String,
    pub meter_name: String,
    pub meter_id: String,
    pub unit_of_measure: String,
    /// First tier's price (the reservation's whole-term price for reservations).
    pub unit_price: Option<Decimal>,
    pub tiered: bool,
    pub usage: Decimal,
    pub multiplier: Decimal,
    pub commitment: String,
    pub monthly: Decimal,
    pub effective_date: String,
    pub price_region: String,
    pub filter: String,
    pub note: String,
    pub reference: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub monthly: Decimal,
    pub annual: Decimal,
    pub by_environment: BTreeMap<String, Decimal>,
    pub by_region: BTreeMap<String, Decimal>,
    /// environment -> region -> monthly
    pub by_environment_region: BTreeMap<String, BTreeMap<String, Decimal>>,
    pub by_category: BTreeMap<String, Decimal>,
    pub by_resource: BTreeMap<String, Decimal>,
    pub line_count: usize,
    pub error_count: usize,
    pub needs_input_count: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EstimateResult {
    pub estimate_id: String,
    pub currency: String,
    pub lines: Vec<LineResult>,
    pub totals: Totals,
}

fn label_matches(expect: &str, uom: &str) -> bool {
    let norm = |s: &str| s.trim().trim_end_matches('s').to_ascii_lowercase();
    norm(&parse_unit(uom).label) == norm(expect)
}

fn base_line(r: &Resource, spec: &LineSpec) -> LineResult {
    LineResult {
        resource_id: r.id.clone(),
        resource_name: r.name.clone(),
        kind: r.kind.clone(),
        environment: r.environment.clone(),
        region: r.region.clone(),
        label: spec.label.clone(),
        service_name: spec.meter.service_name.clone(),
        product_name: spec.meter.product_name.clone().unwrap_or_default(),
        sku_name: spec.meter.sku_name.clone().unwrap_or_default(),
        meter_name: spec.meter.meter_name.clone().unwrap_or_default(),
        meter_id: String::new(),
        unit_of_measure: String::new(),
        unit_price: None,
        tiered: false,
        usage: spec.usage,
        multiplier: spec.multiplier,
        commitment: spec.commitment.as_str().to_string(),
        monthly: Decimal::ZERO,
        effective_date: String::new(),
        price_region: spec.meter.price_region.clone(),
        filter: spec.meter.odata_filter(),
        note: spec.note.clone().unwrap_or_default(),
        reference: spec.reference.clone().unwrap_or_default(),
        error: None,
    }
}

fn fetch_select(src: &mut dyn PriceSource, spec: &MeterSpec) -> Result<Vec<PriceRow>, String> {
    let rows = src.rows_for(spec)?;
    select_rows(spec, &rows).map_err(|e| e.to_string())
}

/// Price one line. Errors are kept on the line, never silently priced at zero.
pub fn price_line(r: &Resource, spec: &LineSpec, src: &mut dyn PriceSource) -> LineResult {
    let mut out = base_line(r, spec);
    let tiers = match fetch_select(src, &spec.meter) {
        Ok(t) => t,
        Err(e) => {
            out.error = Some(e);
            return out;
        }
    };
    let first = &tiers[0];
    out.product_name = first.product_name.clone();
    out.sku_name = first.sku_name.clone();
    out.meter_name = first.meter_name.clone();
    out.meter_id = first.meter_id.clone();
    out.unit_of_measure = first.unit_of_measure.clone();
    out.unit_price = Some(first.unit_price);
    out.tiered = tiers.len() > 1;
    out.effective_date = first.effective_start_date.chars().take(10).collect();

    if let Some(expect) = spec.expect_unit {
        if !spec.commitment.is_reservation() && !label_matches(expect, &first.unit_of_measure) {
            out.error = Some(format!("Expected a price per {expect}, but the meter is priced per '{}'", first.unit_of_measure));
            return out;
        }
    }

    let billable = (spec.usage - spec.free_units).max(Decimal::ZERO);
    let monthly = match spec.commitment {
        c if c.is_reservation() => reservation_monthly(first, c) * spec.multiplier,
        c if c.is_savings_plan() => match savings_plan_hourly(first, c) {
            Some(h) => {
                out.unit_price = Some(h);
                let per = parse_unit(&first.unit_of_measure).per;
                h * (billable / per) * spec.multiplier
            }
            None => {
                out.error = Some(format!("No {} savings plan price on this meter", c.term().unwrap_or("")));
                return out;
            }
        },
        _ => {
            let mut cost = graduated(&tiers, billable);
            if let Some(minus) = &spec.minus {
                match fetch_select(src, minus) {
                    Ok(m) => {
                        cost -= graduated(&m, billable);
                        out.unit_price = Some(first.unit_price - m[0].unit_price);
                    }
                    Err(e) => {
                        out.error = Some(e);
                        return out;
                    }
                }
            }
            cost * spec.multiplier
        }
    };
    out.monthly = monthly;
    out
}

/// Price every option and keep the cheapest one whose lines all priced. If none priced, keep the
/// first option with its errors, so a missing meter is never hidden.
fn cheapest(r: &Resource, options: &[Vec<LineSpec>], src: &mut dyn PriceSource) -> Vec<LineResult> {
    let priced: Vec<Vec<LineResult>> = options.iter().map(|o| o.iter().map(|s| price_line(r, s, src)).collect()).collect();
    let sum = |ls: &Vec<LineResult>| ls.iter().map(|l| l.monthly).sum::<Decimal>();
    let ok: Vec<usize> = (0..priced.len()).filter(|&i| priced[i].iter().all(|l| l.error.is_none())).collect();
    let Some(&best) = ok.iter().min_by(|&&a, &&b| sum(&priced[a]).cmp(&sum(&priced[b])).then(a.cmp(&b))) else {
        return priced.into_iter().next().unwrap_or_default();
    };
    let first = sum(&priced[0]);
    let mut out = priced[best].clone();
    if let Some(l) = out.first_mut() {
        let why = if best == 0 {
            format!("Cheapest of {} pricing options.", ok.len())
        } else {
            format!("Cheapest of {} pricing options; {} would cost {} a month.", ok.len(), priced[0].first().map(|l| l.label.as_str()).unwrap_or("the first option"), first.round_dp(2))
        };
        l.note = if l.note.is_empty() { why } else { format!("{} {why}", l.note) };
    }
    out
}

/// Price a whole estimate.
pub fn price_estimate(est: &Estimate, src: &mut dyn PriceSource) -> EstimateResult {
    let catalog = crate::rules::catalog();
    let mut lines = Vec::new();
    let mut totals = Totals::default();
    for r in &est.resources {
        if r.status == "needs-input" {
            totals.needs_input_count += 1;
        }
        if let Ok(Some(options)) = crate::rules::alternatives(r) {
            lines.extend(cheapest(r, &options, src));
            continue;
        }
        match expand(r) {
            Ok(specs) => {
                for s in &specs {
                    lines.push(price_line(r, s, src));
                }
            }
            Err(e) => {
                let mut l = base_line(
                    r,
                    &LineSpec {
                        label: r.name.clone(),
                        meter: MeterSpec::new("", ""),
                        usage: Decimal::ZERO,
                        free_units: Decimal::ZERO,
                        multiplier: Decimal::ZERO,
                        commitment: Commitment::Payg,
                        minus: None,
                        expect_unit: None,
                        note: None,
                        reference: None,
                    },
                );
                l.filter = String::new();
                l.error = Some(e.to_string());
                lines.push(l);
            }
        }
    }
    for l in &lines {
        totals.line_count += 1;
        if l.error.is_some() {
            totals.error_count += 1;
        }
        let env = if l.environment.is_empty() { "(none)".to_string() } else { l.environment.clone() };
        let reg = if l.region.is_empty() { "(global)".to_string() } else { l.region.clone() };
        let cat = catalog.iter().find(|k| k.id == l.kind).map(|k| k.category).unwrap_or("Other").to_string();
        totals.monthly += l.monthly;
        *totals.by_environment.entry(env.clone()).or_default() += l.monthly;
        *totals.by_region.entry(reg.clone()).or_default() += l.monthly;
        *totals.by_environment_region.entry(env).or_default().entry(reg).or_default() += l.monthly;
        *totals.by_category.entry(cat).or_default() += l.monthly;
        *totals.by_resource.entry(l.resource_id.clone()).or_default() += l.monthly;
    }
    totals.annual = totals.monthly * Decimal::from(12);
    EstimateResult { estimate_id: est.id.clone(), currency: "USD".into(), lines, totals }
}
