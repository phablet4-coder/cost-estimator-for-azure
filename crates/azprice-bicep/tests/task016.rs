//! Acceptance tests for task 016: private endpoints, Blob
//! storage, managed disks, DNS zones and the Private DNS Resolver.

use azprice_bicep::{check_rules, cost_header, fingerprint, generate, values_for, BicepFiles, Severity};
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
    let dir: PathBuf = std::env::temp_dir().join(format!("azprice-016-{name}"));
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
fn sample_private_endpoints_serve_their_region_and_say_so() {
    let f = files(&sample(), &BTreeMap::new());
    let b = &f.main_bicep;
    // East US 2 Prod: SQL and Key Vault; the estimate prices 4 endpoints.
    assert!(b.contains("serves every SQL database, Key Vault and Blob storage in Prod / eastus2: prod-eastus2-kv, prod-eastus2-sql."), "{b}");
    assert!(b.contains("WARNING: the estimate prices 4 endpoint(s); this file creates 2."));
    assert!(b.contains("name: 'privatelink${environment().suffixes.sqlServerHostname}'"));
    assert!(b.contains("name: 'privatelink.vaultcore.azure.net'"));
    assert!(b.contains("service: 'sqlServer'") && b.contains("service: 'vault'"));
    assert!(b.contains("registrationEnabled: false"));
    // One zone per environment and service: Prod and Nonprod each have a SQL zone.
    assert_eq!(b.matches("name: 'privatelink${environment().suffixes.sqlServerHostname}'").count(), 2);
}

#[test]
fn storage_endpoint_turns_public_access_off() {
    let est = estimate(vec![
        res("hub", "vnet", "", "", &[], &[("addressSpace", "10.0.0.0/16")]),
        res("st", "storage-blob", "", "", &[], &[("accessTier", "Hot"), ("redundancy", "GZRS"), ("gb", "500")]),
        res("pe", "private-endpoint", "hub", "endpoints", &["st"], &[]),
    ]);
    let f = files(&est, &BTreeMap::new());
    let b = &f.main_bicep;
    assert!(b.contains("skuName: 'Standard_GZRS'") && b.contains("allowBlobPublicAccess: false"));
    assert!(b.contains("publicNetworkAccess: 'Disabled'") && b.contains("service: 'blob'"));
    assert!(b.contains("name: 'privatelink.blob.${environment().suffixes.storage}'"));
    assert!(b.contains("// Serves st."), "a linked target is not a default");
    compile("storage-pe", &f);
}

#[test]
fn disks_dns_zones_and_the_resolver() {
    // Standard SSD ZRS is not in the AVM disk module.
    let est = estimate(vec![res("d", "managed-disk", "", "", &[], &[("tier", "E10"), ("redundancy", "ZRS")])]);
    assert!(files(&est, &BTreeMap::new()).main_bicep.contains("does not offer Standard SSD ZRS"));

    // DNS zones: names from the wizard; none means a TODO.
    let est = estimate(vec![
        res("hub", "vnet", "", "", &[], &[("addressSpace", "10.0.0.0/16")]),
        res("pub", "dns-zone", "", "", &[], &[("type", "public")]),
        res("priv", "dns-zone", "", "", &[], &[("type", "private")]),
    ]);
    assert!(files(&est, &BTreeMap::new()).main_bicep.contains("No zone names were given"));
    let mut a = BTreeMap::new();
    a.insert("dns:pub:zones".to_string(), "Contoso.com., contoso.net".to_string());
    a.insert("dns:priv:zones".to_string(), "corp.contoso.internal".to_string());
    let f = files(&est, &a);
    let b = &f.main_bicep;
    assert!(b.contains("name: 'contoso.com'") && b.contains("name: 'contoso.net'"));
    assert!(b.contains("WARNING: the estimate prices 1 zone(s); the wizard named 2."));
    assert!(b.contains("name: 'corp.contoso.internal'") && b.contains("virtualNetworkResourceId: vnet_hub.outputs.resourceId"));
    compile("dns", &f);

    // Resolver: one delegated /28 per endpoint, no route table, no design rule error.
    let est = estimate(vec![
        res("hub", "vnet", "", "", &["spoke"], &[("addressSpace", "10.0.0.0/16")]),
        res("spoke", "vnet", "", "", &[], &[("addressSpace", "10.1.0.0/16")]),
        res("fw", "firewall", "hub", "AzureFirewallSubnet", &[], &[("tier", "Standard")]),
        res("dnspr", "private-dns-resolver", "spoke", "", &[], &[("inbound", "1"), ("outbound", "1"), ("rulesets", "1")]),
    ]);
    let v = values_for(&est, &BTreeMap::new());
    let spoke = v.vnets.iter().find(|p| p.resource_id == "spoke").unwrap();
    let names: Vec<(&str, &str)> = spoke.subnets.iter().map(|s| (s.name.as_str(), s.prefix.as_str())).collect();
    assert_eq!(names.len(), 2);
    assert!(names.iter().all(|(n, p)| n.starts_with("snet-dns-") && p.ends_with("/28")), "{names:?}");
    assert!(check_rules(&est, &v).iter().all(|f| f.severity != Severity::Error));
    let f = files(&est, &BTreeMap::new());
    let b = &f.main_bicep;
    assert_eq!(b.matches("delegation: 'Microsoft.Network/dnsResolvers'").count(), 2);
    assert!(b.contains("inboundEndpoints: [") && b.contains("outboundEndpoints: ["));
    assert!(b.contains("TODO: DNS forwarding rulesets"));
    // The spoke has a route table, but not on the resolver subnets.
    let vnet_block = b.split("module vnet_spoke").nth(1).unwrap().split("\nmodule ").next().unwrap();
    assert!(!vnet_block.contains("routeTableResourceId"), "{vnet_block}");
    compile("resolver", &f);
}
