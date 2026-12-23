//! Acceptance tests for task 015: Azure Firewall Basic.

use azprice_bicep::{check_rules, cost_header, fingerprint, generate, plan_routes, values_for, BicepFiles};
use azprice_core::engine::EstimateResult;
use azprice_core::model::{Estimate, Resource};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

fn res(id: &str, kind: &str, vnet: &str, subnet: &str, connects: &[&str], params: &[(&str, &str)]) -> Resource {
    let mut r: Resource = serde_json::from_value(serde_json::json!({
        "id": id, "name": id, "kind": kind, "environment": "Prod", "region": "eastus2", "vnet": vnet, "subnet": subnet, "connectsTo": connects
    }))
    .unwrap();
    r.params = params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    r
}

fn estimate(resources: Vec<Resource>) -> Estimate {
    serde_json::from_value(serde_json::json!({"id": "t", "name": "test", "resources": resources})).unwrap()
}

fn files(est: &Estimate) -> BicepFiles {
    let v = values_for(est, &BTreeMap::new());
    let r = EstimateResult { estimate_id: est.id.clone(), currency: "USD".into(), lines: vec![], totals: Default::default() };
    generate(est, &v, &cost_header(est, &r, &fingerprint(est), "2026-12-04"))
}

fn compile(name: &str, f: &BicepFiles) {
    let dir: PathBuf = std::env::temp_dir().join(format!("azprice-015-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.bicep"), &f.main_bicep).unwrap();
    for args in [vec!["build", "main.bicep", "--outfile", "main.json"], vec!["lint", "main.bicep"]] {
        let out = Command::new("bicep").args(&args).current_dir(&dir).output().expect("Bicep CLI (run the tests in Docker)");
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && !text.contains(": Error ") && !text.contains(": Warning "), "{name}: bicep {}:\n{text}\n{}", args.join(" "), f.main_bicep);
    }
}

#[test]
fn firewall_basic_gets_a_management_subnet_alert_mode_and_routes() {
    let est = estimate(vec![
        res("hub", "vnet", "", "", &["spoke"], &[("addressSpace", "10.1.0.0/16")]),
        res("spoke", "vnet", "", "", &[], &[("addressSpace", "10.2.0.0/16")]),
        res("fw", "firewall", "hub", "AzureFirewallSubnet", &[], &[("tier", "Basic")]),
        res("vm1", "vm", "spoke", "app", &[], &[("sku", "Standard_B2s")]),
    ]);
    let v = values_for(&est, &BTreeMap::new());
    let hub = v.vnets.iter().find(|p| p.resource_id == "hub").unwrap();
    let names: Vec<&str> = hub.subnets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["AzureFirewallSubnet", "AzureFirewallManagementSubnet"]);
    assert!(hub.subnets.iter().all(|s| s.prefix.ends_with("/26")), "{:?}", hub.subnets);
    assert!(check_rules(&est, &v).iter().all(|f| !f.message.contains("Management")));
    assert!(plan_routes(&est, &v).hubs.contains_key("fw"));

    let f = files(&est);
    let b = &f.main_bicep;
    assert!(b.contains("azureSkuTier: 'Basic'") && b.contains("tier: 'Basic'\n    threatIntelMode: 'Alert'"), "{b}");
    assert!(b.contains("name: 'AzureFirewallManagementSubnet'"));
    assert!(b.contains("management NIC"), "the file explains the management IP");
    assert!(b.contains("name: 'starter-rules'") && b.contains("ubuntu-updates"));
    assert!(!b.contains("TODO: not generated") && !b.contains("no template for this kind"));
    compile("basic", &f);
}
