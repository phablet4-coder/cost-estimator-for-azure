//! Prints the Bicep files for an estimate JSON file with auto-build defaults (no prices).
//! `cargo run -p azprice-bicep --example generate_sample -- docs/examples/sample-hub-spoke.json`

use azprice_bicep::{cost_header, defaults_for, fingerprint, generate};
use azprice_core::engine::EstimateResult;
use azprice_core::model::Estimate;

fn main() {
    let path = std::env::args().nth(1).expect("estimate JSON path");
    let est: Estimate = serde_json::from_str(&std::fs::read_to_string(path).expect("read")).expect("estimate JSON");
    let priced = EstimateResult { estimate_id: est.id.clone(), currency: "USD".into(), lines: vec![], totals: Default::default() };
    let f = generate(&est, &defaults_for(&est), &cost_header(&est, &priced, &fingerprint(&est), "not priced (example)"));
    print!("{}\n===== main.bicepparam =====\n{}\n===== README.md =====\n{}", f.main_bicep, f.main_bicepparam, f.readme);
}
