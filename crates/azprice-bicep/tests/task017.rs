//! Acceptance tests for task 017: load balancers,
//! Front Door with its WAF policy, and DDoS protection.

use azprice_bicep::{check_rules, cost_header, fingerprint, generate, values_for, BicepFiles};
use azprice_core::engine::EstimateResult;
use azprice_core::model::{Estimate, Resource};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

fn sample() -> Estimate {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/examples/sample-hub-spoke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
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

fn files(est: &Estimate, answers: &BTreeMap<String, String>) -> BicepFiles {
    let v = values_for(est, answers);
    let r = EstimateResult { estimate_id: est.id.clone(), currency: "USD".into(), lines: vec![], totals: Default::default() };
    generate(est, &v, &cost_header(est, &r, &fingerprint(est), "2026-12-04"))
}

fn compile(name: &str, f: &BicepFiles) {
    let dir: PathBuf = std::env::temp_dir().join(format!("azprice-017-{name}"));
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
fn sample_front_door_and_ddos() {
    let f = files(&sample(), &BTreeMap::new());
    let b = &f.main_bicep;
    assert!(b.contains("sku: 'Premium_AzureFrontDoor'"));
    assert!(b.contains("ruleSetType: 'Microsoft_DefaultRuleSet'") && b.contains("ruleSetVersion: '2.2'"));
    assert!(b.contains("rules: []"), "the module's default geo filter blocks every country");
    assert!(b.contains("TODO: add an origin group with prod-eastus2-app, prod-centralus-app"), "{b}");
    assert!(b.contains("wafPolicyResourceId: afdwaf_"));
    // The sample's IP Protection links no public IP and the sample has none: a TODO, not a guess.
    assert!(b.contains("TODO: the estimate prices 3 protected IP(s) but links no public IP resource."));
    assert!(!b.contains("protectionMode: 'Enabled'"));
}

#[test]
fn load_balancers_front_door_standard_and_ddos() {
    let est = estimate(vec![
        res("hub", "vnet", "", "", &[], &[("addressSpace", "10.0.0.0/16")]),
        res("vm1", "vm", "hub", "app", &[], &[("sku", "Standard_D2s_v5")]),
        res("ilb", "load-balancer", "hub", "app", &["vm1"], &[("rules", "2")]),
        res("plb", "load-balancer", "", "", &[], &[]),
        res("glb", "load-balancer", "", "", &["plb"], &[("tier", "global")]),
        res("afd", "front-door", "", "", &[], &[("tier", "Standard")]),
        res("ip1", "public-ip", "", "", &[], &[]),
        res("ip2", "public-ip", "", "", &[], &[]),
        res("ddosip", "ddos-ip-protection", "", "", &["ip1"], &[]),
        res("ddos", "ddos-network-protection", "", "", &[], &[]),
        res("ddos2", "ddos-network-protection", "", "", &[], &[]),
    ]);
    let f = files(&est, &BTreeMap::new());
    let b = &f.main_bicep;
    // Internal, public and cross-region frontends.
    assert!(b.contains("subnetResourceId: vnet_hub.outputs.subnetResourceIds["), "{b}");
    assert!(b.contains("the estimate prices 2 rule(s)") && b.contains("the estimate prices 5 rule(s)"));
    assert!(b.contains("TODO: add vm1 to the backend pool"));
    assert!(b.contains("skuTier: 'Global'\n          availabilityZones: []") && b.contains("skuTier: 'Global'\n    frontendIPConfigurations"));
    // Front Door Standard: no managed rule sets.
    assert!(b.contains("sku: 'Standard_AzureFrontDoor'") && b.contains("managedRuleSets: []"));
    // A Network Protection plan in the same environment: no IP Protection, and a warning.
    assert_eq!(b.matches("protectionMode: 'Enabled'").count(), 0);
    assert!(b.contains("WARNING: Prod also has DDoS Network Protection plan ddos"));
    // One plan per environment, joined by its VNets.
    assert!(b.contains("ddosProtectionPlanResourceId: ddos_ddos.outputs.resourceId"), "{b}");
    assert!(b.contains("Environment Prod already has DDoS plan ddos"));
    compile("edge", &f);

    // IP Protection on the linked IP only.
    let est = estimate(vec![res("ip1", "public-ip", "", "", &[], &[]), res("ip2", "public-ip", "", "", &[], &[]), res("ddosip", "ddos-ip-protection", "", "", &["ip1"], &[])]);
    let b = files(&est, &BTreeMap::new()).main_bicep;
    assert_eq!(b.matches("protectionMode: 'Enabled'").count(), 1);
    assert!(b.contains("IP Protection is turned on for ip1."));

    // Unknown tiers are errors, not Premium or regional.
    let est = estimate(vec![res("afd", "front-door", "", "", &[], &[("tier", "classic")]), res("lb", "load-balancer", "", "", &[], &[("tier", "Global")])]);
    let b = files(&est, &BTreeMap::new()).main_bicep;
    assert!(b.contains("Unknown Front Door tier 'classic'") && !b.contains("Premium_AzureFrontDoor"));
    assert!(b.contains("skuTier: 'Global'"), "tier case is ignored");

    // No link, but the environment's public IPs match the priced count: all of them, marked.
    let est = estimate(vec![
        res("ip1", "public-ip", "", "", &[], &[]),
        res("ip2", "public-ip", "", "", &[], &[]),
        {
            let mut d = res("ddosip", "ddos-ip-protection", "", "", &[], &[]);
            d.quantity = 2;
            d
        },
    ]);
    let b = files(&est, &BTreeMap::new()).main_bicep;
    assert_eq!(b.matches("protectionMode: 'Enabled'").count(), 2);
    assert!(b.contains("DEFAULT: review - no public IP is linked"));
}

/// Fixes from the medium code review of tasks 014 to 017.
#[test]
fn review_fixes() {
    // 1. Spokes use the hub's VPN gateway (gateway transit) and wait for it.
    let f = files(&sample(), &BTreeMap::new());
    let b = &f.main_bicep;
    assert!(b.contains("useRemoteGateways: true\n        remotePeeringAllowGatewayTransit: true"), "{b}");
    let spoke = b.split("module vnet_prod_eastus2_spoke ").nth(1).expect("the apps spoke").split("\nmodule ").next().unwrap();
    assert!(spoke.contains("dependsOn: [\n    rg_") && spoke.contains("    vpngw_"), "{spoke}");
    assert!(spoke.contains("useRemoteGateways: true"));

    // 2. A private endpoint sits in its VNet's region, whatever the target's region.
    assert!(b.contains("        location: 'eastus2'\n        subnetResourceId: "));

    // 4. A point-to-site pool that overlaps a VNet, or is too small, is an error.
    let est = sample();
    let mut a = BTreeMap::new();
    a.insert("vpn:prod-eastus2-vpn:clientPool".to_string(), "10.10.0.0/24".to_string());
    a.insert("vpn:nonprod-eastus2-vpn:clientPool".to_string(), "172.16.250.0/29".to_string());
    let v = values_for(&est, &a);
    let msgs: Vec<String> = check_rules(&est, &v).into_iter().map(|f| f.message).collect();
    assert!(msgs.iter().any(|m| m.starts_with("Point-to-site client pool 10.10.0.0/24 overlaps VNet")), "{msgs:?}");
    assert!(msgs.iter().any(|m| m.contains("172.16.250.0/29 is too small")), "{msgs:?}");

    // 7. A gateway that is not generated asks for no shared key.
    let est = estimate(vec![res("gw", "vpn-gateway", "", "", &[], &[("sku", "VpnGw1AZ")])]);
    let mut a = BTreeMap::new();
    a.insert("onpremRanges".to_string(), "192.168.0.0/16".to_string());
    a.insert("onpremGatewayIp".to_string(), "20.30.40.50".to_string());
    let f = files(&est, &a);
    assert!(!f.main_bicep.contains("vpnSharedKey") && !f.main_bicepparam.contains("AZPRICE_VPN_SHARED_KEY"));

    // 9. A user subnet named snet-dns-... keeps its route and gets no delegation.
    let mut hub = res("hub", "vnet", "", "", &["spoke"], &[("addressSpace", "10.0.0.0/16")]);
    hub.connects_to = vec!["spoke".into()];
    let est = estimate(vec![
        hub,
        res("spoke", "vnet", "", "", &[], &[("addressSpace", "10.1.0.0/16")]),
        res("fw", "firewall", "hub", "AzureFirewallSubnet", &[], &[("tier", "Standard")]),
        res("dns1", "vm", "spoke", "snet-dns-servers", &[], &[("sku", "Standard_D2s_v5")]),
    ]);
    let b = files(&est, &BTreeMap::new()).main_bicep;
    assert!(!b.contains("delegation:"));
    let vnet = b.split("module vnet_spoke ").nth(1).unwrap().split("\nmodule ").next().unwrap();
    assert!(vnet.contains("name: 'snet-dns-servers'") && vnet.contains("routeTableResourceId"), "{vnet}");
}
