//! Acceptance tests for task 014: point-to-site settings and the
//! site-to-site connection. Every file here is compiled and linted with the real Bicep CLI.

use azprice_bicep::{cost_header, fingerprint, generate, plan_routes, questions_for, starter_rules, values_for, BicepFiles};
use azprice_core::engine::EstimateResult;
use azprice_core::model::Estimate;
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

fn answers(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// `bicep build` and `bicep lint`; panics on any error or warning.
fn compile(name: &str, f: &BicepFiles) {
    let dir: PathBuf = std::env::temp_dir().join(format!("azprice-014-{name}"));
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
fn point_to_site_uses_entra_id_and_a_free_pool() {
    let est = sample();
    let v = values_for(&est, &BTreeMap::new());
    // Both sample gateways price 40 P2S connections: each gets its own /24 that overlaps nothing.
    let pools: Vec<&String> = v.p2s_pools.values().collect();
    assert_eq!(pools.len(), 2);
    assert_ne!(pools[0], pools[1]);
    assert!(pools.iter().all(|p| p.starts_with("172.") && p.ends_with("/24")), "{pools:?}");
    assert!(v.defaults_used.iter().any(|d| d.starts_with("Point-to-site client pool")));
    let q: Vec<String> = questions_for(&est).into_iter().map(|q| q.id).collect();
    assert!(q.contains(&"vpn:prod-eastus2-vpn:clientPool".to_string()));

    let f = files(&est, &BTreeMap::new());
    let b = &f.main_bicep;
    assert_eq!(b.matches("aadAudience: 'c632b3df-fb67-4d84-bdcf-b95ad541b5c8'").count(), 2, "{b}");
    assert!(b.contains("aadIssuer: 'https://sts.windows.net/${tenant().tenantId}/'"));
    assert!(b.contains("'OpenVPN'") && b.contains("vpnClientAddressPoolPrefix: '172."));
    assert!(!b.contains("TODO: point-to-site"));
    // The hub firewall lets VPN clients reach the spokes.
    let plan = plan_routes(&est, &v);
    let r = starter_rules(&est, &v, &plan, "prod-eastus2-fw");
    let rule = r.network.iter().find(|n| n.name == "vpn-clients-to-spokes").expect("rule");
    assert_eq!(rule.sources, [v.p2s_pools["prod-eastus2-vpn"].clone()]);
    compile("p2s", &f);

    // An answered pool is used as given.
    let f = files(&est, &answers(&[("vpn:prod-eastus2-vpn:clientPool", "192.168.250.0/24")]));
    assert!(f.main_bicep.contains("vpnClientAddressPoolPrefix: '192.168.250.0/24'\n"));
    // A pool that is not a CIDR block leaves P2S out with a TODO.
    let f = files(&est, &answers(&[("vpn:prod-eastus2-vpn:clientPool", "nonsense")]));
    assert!(f.main_bicep.contains("TODO: point-to-site settings left out"));
}

#[test]
fn site_to_site_needs_ranges_and_a_public_device_ip() {
    let est = sample();
    let ranges = ("onpremRanges", "192.168.0.0/16");
    // Ranges only: a TODO, and no shared-key parameter.
    let f = files(&est, &answers(&[ranges]));
    assert!(f.main_bicep.contains("needs the on-premises VPN device's public IP"));
    assert!(!f.main_bicep.contains("vpnSharedKey"));
    // A private address is not a VPN device on the internet.
    let f = files(&est, &answers(&[ranges, ("onpremGatewayIp", "10.0.0.1")]));
    assert!(f.main_bicep.contains("is not a public IPv4 address"));
    // Nor are carrier-grade NAT, benchmarking, documentation or reserved addresses.
    for ip in ["100.64.1.1", "198.18.0.1", "203.0.113.10", "240.0.0.1"] {
        assert!(files(&est, &answers(&[ranges, ("onpremGatewayIp", ip)])).main_bicep.contains("is not a public IPv4 address"), "{ip}");
    }

    let f = files(&est, &answers(&[ranges, ("onpremGatewayIp", "20.30.40.50")]));
    let b = &f.main_bicep;
    assert_eq!(b.matches("localGatewayPublicIpAddress: '20.30.40.50'").count(), 2, "one per VPN gateway");
    assert!(b.contains("addressPrefixes: ['192.168.0.0/16']"));
    assert!(b.contains("connectionType: 'IPsec'") && b.contains("vpnSharedKey: vpnSharedKey"));
    assert!(b.contains("@secure()\n@minLength(1)\n@maxLength(128)\nparam vpnSharedKey string"));
    assert!(f.main_bicepparam.contains("param vpnSharedKey = readEnvironmentVariable('AZPRICE_VPN_SHARED_KEY')"));
    assert!(f.readme.contains("AZPRICE_VPN_SHARED_KEY"));
    assert!(!b.contains("TODO: site-to-site"));
    compile("s2s", &f);
}
