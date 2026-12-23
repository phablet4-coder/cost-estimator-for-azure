//! Shared test helpers: the saved API fixtures as a price source, and a one-resource estimate.
#![allow(dead_code)]

pub use azprice_core::engine::{price_estimate, EstimateResult, PriceSource};
pub use azprice_core::model::{Estimate, Resource};
pub use azprice_core::price::{parse_rows, PriceRow};
pub use azprice_core::select::{row_matches, MeterSpec};
pub use rust_decimal::Decimal;
pub use std::collections::BTreeMap;
pub use std::str::FromStr;

pub struct Fixtures(Vec<PriceRow>);

impl Fixtures {
    pub fn load() -> Fixtures {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
        let mut rows = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                let text = std::fs::read_to_string(&path).unwrap();
                rows.extend(parse_rows(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display())));
            }
        }
        Fixtures(rows)
    }
}

impl PriceSource for Fixtures {
    fn rows_for(&mut self, spec: &MeterSpec) -> Result<Vec<PriceRow>, String> {
        // Like the API: return what the filter's exact fields match; selection does the rest.
        Ok(self.0.iter().filter(|r| row_matches(spec, r) || r.service_name == spec.service_name).cloned().collect())
    }
}

pub fn d(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

pub fn res(kind: &str, params: &[(&str, &str)]) -> Resource {
    Resource {
        id: format!("r-{kind}"),
        name: kind.into(),
        kind: kind.into(),
        environment: "Prod".into(),
        region: "eastus2".into(),
        quantity: 1,
        hours: d("730"),
        commitment: "payg".into(),
        params: params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>(),
        vnet: String::new(),
        subnet: String::new(),
        connects_to: vec![],
        status: "known".into(),
        source: String::new(),
        notes: String::new(),
        learn_refs: vec![],
    }
}

pub fn price(resources: Vec<Resource>) -> EstimateResult {
    let est = Estimate {
        id: "e1".into(),
        name: "test".into(),
        description: String::new(),
        source_document: String::new(),
        created_at: String::new(),
        updated_at: String::new(),
        resources,
        questions: vec![],
    };
    price_estimate(&est, &mut Fixtures::load())
}

/// Total of one resource, failing on any line error.
pub fn total(r: Resource) -> Decimal {
    let out = price(vec![r]);
    for l in &out.lines {
        assert!(l.error.is_none(), "{}: {:?} (filter {})", l.label, l.error, l.filter);
    }
    out.totals.monthly.round_dp(6)
}
