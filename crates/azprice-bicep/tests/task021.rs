//! Acceptance tests for task 021: a Log Analytics
//! workspace deploys the commitment tier its price uses.

use azprice_bicep::{cost_header, fingerprint, generate, values_for, with_law_tiers, BicepFiles};
use azprice_core::engine::{EstimateResult, LineResult};
use azprice_core::model::{Estimate, Resource};
use rust_decimal::Decimal;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

fn law(id: &str) -> Resource {
    serde_json::from_value(serde_json::json!({"id": id, "name": id, "kind": "log-analytics", "environment": "Prod", "region": "eastus2", "params": {"gbPerMonth": "4500"}})).unwrap()
}

fn line(id: &str, sku: &str, error: Option<&str>) -> LineResult {
    LineResult {
        resource_id: id.into(),
        resource_name: id.into(),
        kind: "log-analytics".into(),
        environment: "Prod".into(),
        region: "eastus2".into(),
        label: "Analytics logs".into(),
        service_name: "Azure Monitor".into(),
        product_name: "Azure Monitor".into(),
        sku_name: sku.into(),
        meter_name: format!("{sku} Capacity Reservation"),
        meter_id: String::new(),
        unit_of_measure: "1/Day".into(),
        unit_price: None,
        tiered: false,
        usage: Decimal::ONE,
        multiplier: Decimal::ONE,
        commitment: "payg".into(),
        monthly: Decimal::ONE,
        effective_date: String::new(),
        price_region: "eastus2".into(),
        filter: String::new(),
        note: String::new(),
        reference: String::new(),
        error: error.map(str::to_string),
    }
}

fn files(est: &Estimate, lines: Vec<LineResult>) -> BicepFiles {
    let r = EstimateResult { estimate_id: est.id.clone(), currency: "USD".into(), lines, totals: Default::default() };
    let v = with_law_tiers(values_for(est, &BTreeMap::new()), &r);
    generate(est, &v, &cost_header(est, &r, &fingerprint(est), "2026-12-05"))
}

#[test]
fn workspace_deploys_the_priced_commitment_tier() {
    let est: Estimate = serde_json::from_value(serde_json::json!({"id": "t", "name": "test", "resources": [law("a"), law("b"), law("c"), law("d")]})).unwrap();
    let f = files(
        &est,
        vec![
            line("a", "100 GB Commitment Tier", None),
            line("b", "10000 GB Commitment Tier", None),
            line("c", "Analytics Logs", None),
            line("d", "200 GB Commitment Tier", Some("no price")),
        ],
    );
    let b = &f.main_bicep;
    let block = |id: &str| {
        let start = b.find(&format!("[{id}]\n")).unwrap_or_else(|| panic!("{id} in\n{b}"));
        let end = b[start..].find("\n// ---").map(|e| start + e).unwrap_or(b.len());
        b[start..end].to_string()
    };
    let (a, bb, c, d) = (block("a"), block("b"), block("c"), block("d"));
    assert!(a.contains("skuName: 'CapacityReservation'") && a.contains("skuCapacityReservationLevel: 100"), "{a}");
    // Above the module's 5,000 GB/day limit: pay-as-you-go plus a TODO, never a level it rejects.
    assert!(bb.contains("TODO: the estimate prices the 10000 GB/day commitment tier") && bb.contains("skuName: 'PerGB2018'") && !bb.contains("skuCapacityReservationLevel"), "{bb}");
    // Pay-as-you-go price, or a tier line with an error: pay-as-you-go.
    assert!(c.contains("skuName: 'PerGB2018'") && !c.contains("CapacityReservation"), "{c}");
    assert!(d.contains("skuName: 'PerGB2018'") && !d.contains("CapacityReservation"), "{d}");
    compile(&f);
}

fn compile(f: &BicepFiles) {
    let dir: PathBuf = std::env::temp_dir().join("azprice-021");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.bicep"), &f.main_bicep).unwrap();
    for args in [vec!["build", "main.bicep", "--outfile", "main.json"], vec!["lint", "main.bicep"]] {
        let out = Command::new("bicep").args(&args).current_dir(&dir).output().expect("Bicep CLI (run the tests in Docker)");
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && !text.contains(": Error ") && !text.contains(": Warning "), "bicep {}:\n{text}\n{}", args.join(" "), f.main_bicep);
    }
}
