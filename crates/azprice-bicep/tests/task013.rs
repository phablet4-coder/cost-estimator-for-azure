//! Acceptance tests for task 013: starter firewall rules
//! and logs. Every file here is compiled and linted with the real Bicep CLI.

use azprice_bicep::{cost_header, fingerprint, generate, plan_routes, starter_rules, values_for, BicepFiles};
use azprice_core::engine::EstimateResult;
use azprice_core::model::{Estimate, Resource};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

fn sample() -> Estimate {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/examples/sample-hub-spoke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn files(est: &Estimate, answers: &BTreeMap<String, String>) -> BicepFiles {
    let v = values_for(est, answers);
    let r = EstimateResult { estimate_id: est.id.clone(), currency: "USD".into(), lines: vec![], totals: Default::default() };
    generate(est, &v, &cost_header(est, &r, &fingerprint(est), "2026-12-04"))
}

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

fn names(est: &Estimate, answers: &BTreeMap<String, String>, fw: &str) -> (Vec<String>, Vec<String>) {
    let v = values_for(est, answers);
    let r = starter_rules(est, &v, &plan_routes(est, &v), fw);
    (r.network.iter().map(|n| n.name.clone()).collect(), r.application.iter().map(|a| a.name.clone()).collect())
}

/// `bicep build` and `bicep lint`; panics on any error or warning.
fn compile(name: &str, f: &BicepFiles) {
    let dir: PathBuf = std::env::temp_dir().join(format!("azprice-013-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.bicep"), &f.main_bicep).unwrap();
    for args in [vec!["build", "main.bicep", "--outfile", "main.json"], vec!["lint", "main.bicep"]] {
        let out = Command::new("bicep").args(&args).current_dir(&dir).output().expect("Bicep CLI (run the tests in Docker)");
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && !text.contains(": Error ") && !text.contains(": Warning "), "{name}: bicep {}:\n{text}\n{}", args.join(" "), f.main_bicep);
    }
}

fn hub_spoke(extra: Vec<Resource>) -> Estimate {
    let mut r = vec![
        res("hub", "vnet", "", "", &["spoke"], &[("addressSpace", "10.1.0.0/16")]),
        res("spoke", "vnet", "", "", &[], &[("addressSpace", "10.2.0.0/16")]),
        res("fw", "firewall", "hub", "AzureFirewallSubnet", &[], &[("tier", "Standard")]),
        res("gw", "vpn-gateway", "hub", "GatewaySubnet", &[], &[("sku", "VpnGw1AZ")]),
        res("logs", "log-analytics", "", "", &[], &[("gbPerMonth", "5")]),
    ];
    r.extend(extra);
    estimate(r)
}

#[test]
fn sample_hubs_get_the_rules_their_design_needs() {
    let est = sample();
    let none = BTreeMap::new();
    let (net, app) = names(&est, &none, "prod-eastus2-fw");
    assert_eq!(net, ["vpn-clients-to-spokes", "azure-sql", "azure-key-vault", "azure-monitor"], "the hub's gateway has point-to-site (task 014)");
    assert_eq!(app, ["ubuntu-updates"]);
    // Central US: the environment's vault and logs live in East US 2; the rules still apply.
    let (net, app) = names(&est, &none, "prod-centralus-fw");
    assert_eq!(net, ["azure-sql", "azure-key-vault", "azure-monitor"]);
    assert_eq!(app, ["ubuntu-updates"]);

    let f = files(&est, &none);
    assert!(f.main_bicep.contains("name: 'starter-rules'"));
    // Service tags name the services' own regions: Prod has SQL in both regions, its vault in East US 2.
    assert_eq!(f.main_bicep.matches("destinationAddresses: ['Sql.centralus', 'Sql.eastus2']").count(), 2, "both Prod hubs");
    assert_eq!(f.main_bicep.matches("destinationAddresses: ['AzureKeyVault.eastus2']").count(), 3, "both Prod hubs and the Nonprod hub");
    assert!(!f.main_bicep.contains("AzureKeyVault.centralus"));
    assert!(!f.main_bicep.contains("WindowsUpdate"), "the sample's servers are Linux");
    assert!(!f.main_bicep.contains("onprem-to-spokes"), "on-premises ranges not answered");
    assert!(!f.main_bicep.contains("denies all spoke traffic"));
}

#[test]
fn onprem_windows_and_logs() {
    let est = hub_spoke(vec![res("vm1", "vm", "spoke", "app", &[], &[("sku", "Standard_D2s_v5"), ("os", "windows")])]);
    let mut answers = BTreeMap::new();
    answers.insert("onpremRanges".to_string(), "192.168.0.0/16, 172.16.0.0/20".to_string());
    let (net, app) = names(&est, &answers, "fw");
    assert_eq!(net, ["spokes-to-onprem", "onprem-to-spokes", "azure-monitor", "windows-activation"]);
    assert_eq!(app, ["windows-platform"]);

    let f = files(&est, &answers);
    let b = &f.main_bicep;
    assert!(b.contains("sourceAddresses: ['10.2.0.0/16']\n                destinationAddresses: ['192.168.0.0/16', '172.16.0.0/20']"), "{b}");
    assert!(b.contains("destinationAddresses: ['20.118.99.224', '40.83.235.53']") && b.contains("destinationPorts: ['1688']"));
    assert!(b.contains("fqdnTags: ['WindowsUpdate', 'WindowsDiagnostics', 'MicrosoftActiveProtectionService']"));
    assert!(b.contains("workspaceResourceId: law_logs.outputs.resourceId"), "the firewall logs to the workspace");
    compile("onprem-windows", &f);
}

#[test]
fn two_spokes_reach_each_other_and_an_unrouted_firewall_gets_no_rules() {
    let mut est = hub_spoke(vec![res("vm1", "vm", "spoke", "app", &[], &[("sku", "Standard_D2s_v5")])]);
    est.resources.push(res("spoke2", "vnet", "", "", &["hub"], &[("addressSpace", "10.3.0.0/16")]));
    let (net, app) = names(&est, &BTreeMap::new(), "fw");
    assert_eq!(net[0], "spoke-to-spoke");
    assert_eq!(app, ["ubuntu-updates"]);
    compile("two-spokes", &files(&est, &BTreeMap::new()));

    let alone = estimate(vec![res("hub", "vnet", "", "", &[], &[("addressSpace", "10.1.0.0/16")]), res("fw", "firewall", "hub", "AzureFirewallSubnet", &[], &[("tier", "Premium")])]);
    let (net, app) = names(&alone, &BTreeMap::new(), "fw");
    assert!(net.is_empty() && app.is_empty());
    assert!(!files(&alone, &BTreeMap::new()).main_bicep.contains("ruleCollectionGroups"));
}

/// Fixes from the medium code review of tasks 012 and 013.
#[test]
fn review_fixes() {
    // 1. A shared hub in its own environment still allows the spokes' SQL and Key Vault.
    let mut est = hub_spoke(vec![
        res("db", "sql-database", "", "", &[], &[("vcores", "2")]),
        res("kv", "key-vault", "", "", &[], &[]),
        res("vm1", "vm", "spoke", "app", &[], &[("sku", "Standard_D2s_v5")]),
    ]);
    for r in est.resources.iter_mut().filter(|r| matches!(r.id.as_str(), "hub" | "fw" | "gw" | "logs")) {
        r.environment = "Shared".into();
    }
    let (net, _) = names(&est, &BTreeMap::new(), "fw");
    assert_eq!(net, ["azure-sql", "azure-key-vault"], "no Log Analytics in Prod, so no azure-monitor rule");

    // 2. A NAT gateway on a routed spoke subnet gets a warning.
    let est = hub_spoke(vec![res("nat", "nat-gateway", "spoke", "app", &[], &[]), res("vm1", "vm", "spoke", "app", &[], &[("sku", "Standard_D2s_v5")])]);
    let b = files(&est, &BTreeMap::new()).main_bicep;
    assert!(b.contains("WARNING: the 0.0.0.0/0 route to the hub firewall wins over this subnet's NAT gateway"), "{b}");

    // 3. A firewall that is not generated (no resource group) is no hub: no routes to it.
    let mut est = hub_spoke(vec![]);
    est.resources.iter_mut().find(|r| r.id == "fw").unwrap().environment = String::new();
    let b = files(&est, &BTreeMap::new()).main_bicep;
    assert!(!b.contains("0.0.0.0/0") && !b.contains("module rt_"), "{b}");

    // 4. Tier case is ignored: 'basic' is Basic, 'standard' is Standard; anything else is an error.
    let mut est = hub_spoke(vec![]);
    est.resources.iter_mut().find(|r| r.id == "fw").unwrap().params.insert("tier".into(), "basic".into());
    assert!(files(&est, &BTreeMap::new()).main_bicep.contains("azureSkuTier: 'Basic'"));
    est.resources.iter_mut().find(|r| r.id == "fw").unwrap().params.insert("tier".into(), "gold".into());
    let b = files(&est, &BTreeMap::new()).main_bicep;
    assert!(b.contains("Unknown Azure Firewall tier 'gold'") && !b.contains("0.0.0.0/0"), "{b}");
    est.resources.iter_mut().find(|r| r.id == "fw").unwrap().params.insert("tier".into(), "standard".into());
    let b = files(&est, &BTreeMap::new()).main_bicep;
    assert!(b.contains("0.0.0.0/0") && b.contains("tier: 'Standard'"), "{b}");

    // 5. Names that would collide get a hash inside the limit (Key Vault deployments: 40); others are unchanged.
    let est = estimate(vec![
        res("kv1", "key-vault", "", "", &[], &[]),
        res("kv2", "key-vault", "", "", &[], &[]),
        res("kv3", "key-vault", "", "", &[], &[]),
        res("pip1", "public-ip", "", "", &[], &[]),
        res("pip2", "public-ip", "", "", &[], &[]),
    ]);
    let mut est = est;
    for (r, n) in est.resources.iter_mut().zip(["finance-secrets-for-the-whole-team-primary", "finance-secrets-for-the-whole-team-secondary", "hr", "a-very-long-public-ip-name-that-goes-on-and-on-one", "a-very-long-public-ip-name-that-goes-on-and-on-two"]) {
        r.name = n.into();
    }
    let f = files(&est, &BTreeMap::new());
    let kv: Vec<String> = f.main_bicep.lines().filter(|l| l.trim_start().starts_with("name: 'kv-kv-")).map(|l| l.trim().to_string()).collect();
    assert_eq!(kv.len(), 3, "{kv:?}");
    assert!(kv[0] != kv[1] && kv[..2].iter().all(|n| n.len() <= "name: ''".len() + "kv-".len() + 40 + "-deploy".len()), "{kv:?}");
    assert!(kv[2].ends_with("-eastus2-hr-deploy'"), "a name that collides with nothing is unchanged: {kv:?}");
    let deploys: Vec<&str> = f.main_bicep.lines().filter(|l| l.contains("-deploy'")).collect();
    let unique: std::collections::HashSet<&&str> = deploys.iter().collect();
    assert_eq!(deploys.len(), unique.len(), "{deploys:?}");
    compile("review-fixes", &f);
}

#[test]
fn multi_env_hub_isolates_prod_and_dev_spokes() {
    let mut est = hub_spoke(vec![]);
    let mut dev1 = res("dev1", "vnet", "", "", &["hub"], &[("addressSpace", "10.10.0.0/16")]);
    dev1.environment = "Dev".into();
    let mut dev2 = res("dev2", "vnet", "", "", &["hub"], &[("addressSpace", "10.11.0.0/16")]);
    dev2.environment = "Dev".into();
    est.resources.push(dev1);
    est.resources.push(dev2);
    let v = values_for(&est, &BTreeMap::new());
    let rules = starter_rules(&est, &v, &plan_routes(&est, &v), "fw");
    let s2s: Vec<_> = rules.network.iter().filter(|r| r.name.starts_with("spoke-to-spoke")).collect();
    assert_eq!(s2s.len(), 1, "only Dev has >=2 spokes; Prod spoke must not be mixed in: {s2s:?}");
    assert_eq!(s2s[0].name, "spoke-to-spoke-dev");
    assert!(!s2s[0].sources.contains(&"10.2.0.0/16".to_string()));
    assert!(!s2s[0].destinations.contains(&"10.2.0.0/16".to_string()));
}
