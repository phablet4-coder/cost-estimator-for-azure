//! Acceptance tests for task 006.
//!
//! The compile tests run the real Bicep CLI, which the Docker test image includes, and restore the
//! pinned Azure Verified Modules from mcr.microsoft.com (internet needed on the first run).

use azprice_bicep::{cost_header, defaults_for, fingerprint, generate, values_for, BicepFiles, PHASE1_KINDS};
use azprice_core::engine::EstimateResult;
use azprice_core::model::{Estimate, Resource};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

fn sample() -> Estimate {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/examples/sample-hub-spoke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn empty_result(est: &Estimate) -> EstimateResult {
    EstimateResult { estimate_id: est.id.clone(), currency: "USD".into(), lines: vec![], totals: Default::default() }
}

fn files_for(est: &Estimate, answers: &BTreeMap<String, String>) -> BicepFiles {
    let v = values_for(est, answers);
    let h = cost_header(est, &empty_result(est), &fingerprint(est), "2026-12-03");
    generate(est, &v, &h)
}

fn res(id: &str, kind: &str, vnet: &str, subnet: &str, params: &[(&str, &str)]) -> Resource {
    let mut r: Resource = serde_json::from_value(serde_json::json!({
        "id": id, "name": id, "kind": kind, "environment": "Prod", "region": "eastus2", "vnet": vnet, "subnet": subnet
    }))
    .unwrap();
    r.params = params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    r
}

fn estimate(resources: Vec<Resource>) -> Estimate {
    Estimate {
        id: "t".into(),
        name: "test".into(),
        description: String::new(),
        source_document: String::new(),
        created_at: String::new(),
        updated_at: String::new(),
        resources,
        questions: vec![],
    }
}

/// Writes the files and runs `bicep build`, `bicep build-params` and `bicep lint`.
/// Returns the combined output; panics with it if any step fails or reports an error.
fn compile(name: &str, f: &BicepFiles) -> String {
    let dir: PathBuf = std::env::temp_dir().join(format!("azprice-bicep-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.bicep"), &f.main_bicep).unwrap();
    std::fs::write(dir.join("main.bicepparam"), &f.main_bicepparam).unwrap();
    let mut log = String::new();
    for args in [
        vec!["build", "main.bicep", "--outfile", "main.json"],
        vec!["build-params", "main.bicepparam", "--outfile", "main.parameters.json"],
        vec!["lint", "main.bicep"],
    ] {
        // Placeholders so the parameters file builds; staff set the real values at deploy time.
        let out = Command::new("bicep")
            .env("AZPRICE_VM_ADMIN_PASSWORD", "placeholder-not-a-secret")
            .env("AZPRICE_SQL_ADMIN_PASSWORD", "placeholder-not-a-secret")
            .args(&args)
            .current_dir(&dir)
            .output()
            .unwrap_or_else(|e| panic!("Bicep CLI not found ({e}). Run the tests in Docker: docker compose run --rm core cargo test --workspace --locked"));
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        log.push_str(&format!("$ bicep {}\n{text}", args.join(" ")));
        assert!(out.status.success() && !text.contains(": Error "), "{name}: bicep {} failed:\n{text}\n--- main.bicep ---\n{}", args.join(" "), f.main_bicep);
    }
    // Warnings count too: an unknown module parameter or a linter finding must fail the test.
    let warnings: Vec<&str> = log.lines().filter(|l| l.contains(": Warning ")).collect();
    assert!(warnings.is_empty(), "{name}: warnings:\n{}\n--- main.bicep ---\n{}", warnings.join("\n"), f.main_bicep);
    log
}

#[test]
fn sample_compiles_and_every_kind_alone_compiles() {
    // 1. The sample estimate with default values.
    let est = sample();
    let f = files_for(&est, &BTreeMap::new());
    compile("sample", &f);

    // 2. Each phase 1 kind on its own (with a VNet when it needs one).
    let hub = || res("hub", "vnet", "", "", &[("addressSpace", "10.0.0.0/16")]);
    let cases: Vec<(&str, Vec<Resource>)> = vec![
        ("vnet", vec![hub()]),
        ("vpn-gateway", vec![hub(), res("gw", "vpn-gateway", "hub", "GatewaySubnet", &[("sku", "VpnGw1AZ"), ("p2sConnections", "40")])]),
        ("bastion", vec![hub(), res("bas", "bastion", "hub", "AzureBastionSubnet", &[("sku", "Standard"), ("instances", "3")])]),
        ("firewall", vec![hub(), res("fw", "firewall", "hub", "AzureFirewallSubnet", &[("tier", "Premium")])]),
        ("public-ip", vec![res("ip", "public-ip", "", "", &[])]),
        ("nat-gateway", vec![hub(), res("nat", "nat-gateway", "hub", "app", &[("sku", "standardv2")]), res("vm1", "vm", "hub", "app", &[("sku", "Standard_D2s_v5")])]),
        ("vm", vec![hub(), res("vm1", "vm", "hub", "app", &[("sku", "Standard_D2s_v5"), ("os", "windows"), ("osDisk", "P10")])]),
        ("vmss", vec![hub(), res("ss", "vmss", "hub", "app", &[("sku", "Standard_D2s_v5"), ("osDisk", "E10"), ("osDiskRedundancy", "ZRS")])]),
        ("sql-database", vec![res("db", "sql-database", "", "", &[("vcores", "2"), ("zoneRedundant", "yes"), ("storageGb", "64")])]),
        ("key-vault", vec![res("kv", "key-vault", "", "", &[("tier", "Premium")])]),
        ("log-analytics", vec![res("logs", "log-analytics", "", "", &[("gbPerMonth", "10")])]),
        ("storage-blob", vec![res("st", "storage-blob", "", "", &[("accessTier", "Cool"), ("redundancy", "RA-GZRS"), ("gb", "100")])]),
        ("managed-disk", vec![res("d", "managed-disk", "", "", &[("tier", "P20"), ("redundancy", "ZRS")])]),
        ("private-endpoint", vec![hub(), res("db", "sql-database", "", "", &[("vcores", "2")]), res("kv", "key-vault", "", "", &[]), res("st", "storage-blob", "", "", &[("gb", "1")]), res("pe", "private-endpoint", "hub", "endpoints", &[])]),
        ("private-dns-resolver", vec![hub(), res("dnspr", "private-dns-resolver", "hub", "", &[("inbound", "2"), ("outbound", "1")])]),
        ("load-balancer", vec![res("lb", "load-balancer", "", "", &[("tier", "standard"), ("rules", "3")])]),
        ("front-door", vec![res("afd", "front-door", "", "", &[("tier", "Premium")])]),
        ("ddos-ip-protection", vec![res("ip", "public-ip", "", "", &[]), res("ddos", "ddos-ip-protection", "", "", &[])]),
        ("ddos-network-protection", vec![hub(), res("ddos", "ddos-network-protection", "", "", &[])]),
        ("app-configuration", vec![res("appcs", "app-configuration", "", "", &[("tier", "Standard")])]),
    ];
    for (kind, resources) in cases {
        let est = estimate(resources);
        let f = files_for(&est, &BTreeMap::new());
        assert!(!f.main_bicep.contains("TODO: not generated"), "{kind} was not generated:\n{}", f.main_bicep);
        compile(kind, &f);
    }
}

#[test]
fn every_phase1_kind_has_a_case() {
    // dns-zone needs its names answered, so its compile case is in task016.rs.
    let covered = ["vnet", "vpn-gateway", "bastion", "firewall", "public-ip", "nat-gateway", "vm", "vmss", "sql-database", "key-vault", "log-analytics", "storage-blob", "managed-disk", "private-endpoint", "private-dns-resolver", "dns-zone", "load-balancer", "front-door", "ddos-ip-protection", "ddos-network-protection", "app-configuration"];
    for k in PHASE1_KINDS {
        assert!(covered.contains(k), "no compile case for {k}");
    }
}

#[test]
fn no_secret_values_in_the_files() {
    let est = sample();
    let mut answers = BTreeMap::new();
    answers.insert("adminUser".to_string(), "opsadmin".to_string());
    answers.insert("sshPublicKey".to_string(), "ssh-rsa AAAAB3Nza-test-key".to_string());
    let f = files_for(&est, &answers);
    // No line gives a password a literal value: passwords are only secure params and env vars.
    for text in [&f.main_bicep, &f.main_bicepparam, &f.readme] {
        for line in text.lines().filter(|l| l.to_ascii_lowercase().contains("password")) {
            assert!(!line.contains("= '") && !line.contains(": '"), "a password value is written: {line}");
        }
    }
    assert!(f.main_bicep.contains("@secure()\n@minLength(12)\nparam adminPassword string"));
    assert!(f.main_bicepparam.contains("readEnvironmentVariable('AZPRICE_VM_ADMIN_PASSWORD'"));
    assert!(f.main_bicepparam.contains("readEnvironmentVariable('AZPRICE_SQL_ADMIN_PASSWORD'"));
    // The public key is not a secret; it goes in the parameters file.
    assert!(f.main_bicepparam.contains("param sshPublicKey = 'ssh-rsa AAAAB3Nza-test-key'"));
}

#[test]
fn generating_twice_gives_identical_bytes() {
    let est = sample();
    assert_eq!(files_for(&est, &BTreeMap::new()), files_for(&est, &BTreeMap::new()));
}

#[test]
fn text_from_the_estimate_cannot_inject_bicep() {
    let mut est = sample();
    est.resources[0].name = "hub'\nresource evil 'Microsoft.Storage/storageAccounts@2023-01-01' = { name: '${x}' }".into();
    est.resources[0].id = "prod-eastus2-hub".into();
    let f = files_for(&est, &BTreeMap::new());
    assert!(!f.main_bicep.lines().any(|l| l.trim_start().starts_with("resource evil")), "{}", f.main_bicep);
    compile("inject", &f);
}

#[test]
fn unsupported_kinds_are_comments_not_dropped() {
    let est = sample();
    let f = files_for(&est, &BTreeMap::new());
    for r in est.resources.iter().filter(|r| !PHASE1_KINDS.contains(&r.kind.as_str())) {
        assert!(f.main_bicep.contains(&format!("[{}]\n// TODO: not generated.", r.id)), "{} missing", r.id);
    }
    assert!(defaults_for(&est).defaults_used.iter().all(|d| f.main_bicep.contains(&format!("//   - {d}"))));
}

#[test]
fn app_configuration_compiles_and_lints_cleanly() {
    let est = estimate(vec![res("appcs1", "app-configuration", "", "", &[("tier", "Standard")])]);
    let f = files_for(&est, &BTreeMap::new());
    assert!(f.main_bicep.contains("avm/res/app-configuration/configuration-store:0.9.3"));
    assert!(f.main_bicep.contains("sku: 'Standard'"));
    assert!(f.main_bicep.contains("disableLocalAuth: true"));
    let log = compile("app-configuration", &f);
    assert!(!log.contains(": Error "), "{log}");
}

#[test]
fn app_configuration_matches_the_priced_quantity_replicas_and_tier() {
    let mut two = res("appcs2", "app-configuration", "", "", &[("tier", "Standard"), ("replicas", "2")]);
    two.quantity = 2;
    let est = estimate(vec![
        two,
        res("appcsfree", "app-configuration", "", "", &[("tier", "Free"), ("replicas", "1")]),
        res("appcsprem", "app-configuration", "", "", &[("tier", "Premium")]),
        res("appcsbad", "app-configuration", "", "", &[("tier", "Gold")]),
    ]);
    let f = files_for(&est, &BTreeMap::new());
    let b = &f.main_bicep;
    let block = |id: &str| {
        let start = b.find(&format!("[{id}]
")).unwrap_or_else(|| panic!("{id} in
{b}"));
        let end = b[start..].find("
// ---").map(|e| start + e).unwrap_or(b.len());
        b[start..end].to_string()
    };
    let (two, free, prem, bad) = (block("appcs2"), block("appcsfree"), block("appcsprem"), block("appcsbad"));
    // Two stores priced: a loop of two, each with its own name.
    assert!(two.contains("[for i in range(0, 2)") && two.contains("${i}"), "{two}");
    // Replicas priced but regions unknown: a TODO with the count.
    assert!(two.contains("TODO: the estimate prices 2 extra replica(s)"), "{two}");
    // Free has no geo-replication.
    assert!(free.contains("not available in the Free tier") && free.contains("sku: 'Free'"), "{free}");
    assert!(prem.contains("sku: 'Premium'") && prem.contains("Premium includes one replica"), "{prem}");
    // Unknown tier: not generated, never a silent Standard.
    assert!(bad.contains("TODO: not generated.") && !bad.contains("sku: 'Standard'"), "{bad}");
    let log = compile("app-configuration-027", &f);
    assert!(!log.contains(": Error ") && !log.contains(": Warning "), "{log}");
}
