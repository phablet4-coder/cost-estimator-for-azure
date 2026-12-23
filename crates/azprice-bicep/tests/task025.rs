//! Acceptance tests for task 025: a Log Analytics
//! workspace deploys the analytics retention its price uses; total retention is a TODO (set per table).

use azprice_bicep::{cost_header, fingerprint, generate, values_for, BicepFiles};
use azprice_core::engine::EstimateResult;
use azprice_core::model::{Estimate, Resource};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

fn law(id: &str, retention: &str, total: &str) -> Resource {
    let mut params = serde_json::json!({"gbPerMonth": "3000"});
    if !retention.is_empty() {
        params["retentionDays"] = retention.into();
    }
    if !total.is_empty() {
        params["totalRetentionDays"] = total.into();
    }
    serde_json::from_value(serde_json::json!({"id": id, "name": id, "kind": "log-analytics", "environment": "Prod", "region": "eastus2", "params": params})).unwrap()
}

fn files(est: &Estimate) -> BicepFiles {
    let r = EstimateResult { estimate_id: est.id.clone(), currency: "USD".into(), lines: vec![], totals: Default::default() };
    generate(est, &values_for(est, &BTreeMap::new()), &cost_header(est, &r, &fingerprint(est), "2026-12-05"))
}

#[test]
fn workspace_deploys_the_priced_retention() {
    let est: Estimate = serde_json::from_value(serde_json::json!({"id": "t", "name": "test", "resources": [
        law("a", "", ""),
        law("b", "90", "365"),
        law("c", "800", ""),
        law("d", "180; x", ""),
    ]}))
    .unwrap();
    let f = files(&est);
    let b = &f.main_bicep;
    let block = |id: &str| {
        let start = b.find(&format!("[{id}]\n")).unwrap_or_else(|| panic!("{id} in\n{b}"));
        let end = b[start..].find("\n// ---").map(|e| start + e).unwrap_or(b.len());
        b[start..end].to_string()
    };
    let (a, bb, c, d) = (block("a"), block("b"), block("c"), block("d"));
    // Default: the included 31 days (the workspace default of 30 costs the same).
    assert!(a.contains("dataRetention: 30 //") && !a.contains("TODO"), "{a}");
    // 90 days analytics, and a TODO for the 365-day total (set per table).
    assert!(bb.contains("dataRetention: 90 //") && bb.contains("totalRetentionInDays: 365"), "{bb}");
    // Out of range, or not a number: a TODO, and nothing from the value reaches the file.
    assert!(c.contains("TODO: the estimate's analytics retention") && c.contains("dataRetention: 30\n"), "{c}");
    assert!(d.contains("TODO: the estimate's analytics retention") && !b.contains("; x"), "{d}");
    compile(&f);
}

fn compile(f: &BicepFiles) {
    let dir: PathBuf = std::env::temp_dir().join("azprice-025");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.bicep"), &f.main_bicep).unwrap();
    for args in [vec!["build", "main.bicep", "--outfile", "main.json"], vec!["lint", "main.bicep"]] {
        let out = Command::new("bicep").args(&args).current_dir(&dir).output().expect("Bicep CLI (run the tests in Docker)");
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && !text.contains(": Error ") && !text.contains(": Warning "), "bicep {}:\n{text}\n{}", args.join(" "), f.main_bicep);
    }
}
