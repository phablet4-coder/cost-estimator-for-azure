//! Acceptance tests for task 005.

use azprice_bicep::header::money;
use azprice_bicep::{check_rules, cost_header, defaults_for, fingerprint, questions_for, values_for, Severity};
use azprice_core::engine::{price_estimate, PriceSource};
use azprice_core::model::Estimate;
use azprice_core::price::{parse_rows, PriceRow};
use azprice_core::select::{row_matches, MeterSpec};
use std::collections::BTreeMap;

fn sample() -> Estimate {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/examples/sample-hub-spoke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

struct Fixtures(Vec<PriceRow>);

impl PriceSource for Fixtures {
    fn rows_for(&mut self, spec: &MeterSpec) -> Result<Vec<PriceRow>, String> {
        Ok(self.0.iter().filter(|r| row_matches(spec, r) || r.service_name == spec.service_name).cloned().collect())
    }
}

fn fixtures() -> Fixtures {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../azprice-core/tests/fixtures");
    let mut rows = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.extension().and_then(|x| x.to_str()) == Some("json") {
            rows.extend(parse_rows(&std::fs::read_to_string(&p).unwrap()).unwrap());
        }
    }
    Fixtures(rows)
}

fn errors(est: &Estimate, v: &azprice_bicep::DeployValues) -> Vec<String> {
    check_rules(est, v).into_iter().filter(|f| f.severity == Severity::Error).map(|f| f.message).collect()
}

#[test]
fn sample_defaults_pass_the_rules() {
    let est = sample();
    let v = defaults_for(&est);
    assert_eq!(errors(&est, &v), Vec::<String>::new());
    // Reserved subnets first, at the Learn sizes; then the app subnets.
    let hub = v.vnets.iter().find(|p| p.resource_id == "prod-eastus2-hub").unwrap();
    let got: Vec<(&str, &str)> = hub.subnets.iter().map(|s| (s.name.as_str(), s.prefix.as_str())).collect();
    assert_eq!(got, vec![("GatewaySubnet", "10.0.0.0/27"), ("AzureFirewallSubnet", "10.0.0.64/26"), ("AzureBastionSubnet", "10.0.0.128/26")]);
    let spoke = v.vnets.iter().find(|p| p.resource_id == "prod-eastus2-spoke").unwrap();
    assert_eq!(spoke.subnets.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["app", "data", "endpoints"]);
    assert_eq!(hub.peers, vec!["prod-eastus2-spoke".to_string()]);
    assert_eq!(v.resource_groups.len(), 3);
    assert!(v.resource_groups.iter().any(|g| g.name == format!("rg-{}-prod-centralus", v.prefix)));
    assert!(v.defaults_used.iter().any(|d| d == "Naming prefix"));
}

#[test]
fn small_bastion_subnet_is_an_error_with_learn_link() {
    let est = sample();
    let mut v = defaults_for(&est);
    let hub = v.vnets.iter_mut().find(|p| p.resource_id == "prod-eastus2-hub").unwrap();
    hub.subnets.iter_mut().find(|s| s.name == "AzureBastionSubnet").unwrap().prefix = "10.0.0.128/27".into();
    let errs: Vec<_> = check_rules(&est, &v).into_iter().filter(|f| f.severity == Severity::Error).collect();
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].message.contains("/26"));
    assert!(errs[0].learn_url.starts_with("https://learn.microsoft.com/"));
}

#[test]
fn overlapping_peered_vnets_are_an_error() {
    let mut est = sample();
    let spoke = est.resources.iter_mut().find(|r| r.id == "prod-eastus2-spoke").unwrap();
    spoke.params.insert("addressSpace".into(), "10.0.0.0/16".into());
    let errs = errors(&est, &defaults_for(&est));
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].contains("overlap"));
}

#[test]
fn wrong_case_reserved_name_and_onprem_overlap() {
    let mut est = sample();
    est.resources.iter_mut().find(|r| r.id == "prod-eastus2-bastion").unwrap().subnet = "azurebastionsubnet".into();
    let mut answers = BTreeMap::new();
    answers.insert("onpremRanges".to_string(), "192.168.0.0/16, 10.1.0.0/24".to_string());
    let v = values_for(&est, &answers);
    let errs = errors(&est, &v);
    assert!(errs.iter().any(|e| e.contains("named exactly AzureBastionSubnet")), "{errs:?}");
    assert!(errs.iter().any(|e| e.contains("10.1.0.0/24 overlaps")), "{errs:?}");
    assert!(!v.defaults_used.iter().any(|d| d.starts_with("On-premises")));
}

#[test]
fn answers_replace_defaults_and_questions_cover_only_unknowns() {
    let mut est = sample();
    est.resources.iter_mut().find(|r| r.id == "prod-centralus-spoke").unwrap().params.remove("addressSpace");
    let qs = questions_for(&est);
    let ids: Vec<&str> = qs.iter().map(|q| q.id.as_str()).collect();
    assert_eq!(ids, vec!["prefix", "vnet:prod-centralus-spoke:addressSpace", "adminUser", "sshPublicKey", "sqlAdminLogin", "onpremRanges", "onpremGatewayIp", "dns:prod-dns:zones", "vpn:prod-eastus2-vpn:clientPool", "vpn:nonprod-eastus2-vpn:clientPool"]);
    // The default /16 avoids every address space already in the estimate.
    let default = &qs[1].default;
    assert!(!["10.0.0.0/16", "10.1.0.0/16", "10.10.0.0/16", "10.11.0.0/16"].contains(&default.as_str()), "{default}");
    let mut answers = BTreeMap::new();
    answers.insert("prefix".to_string(), "Contoso-01".to_string());
    answers.insert("vnet:prod-centralus-spoke:addressSpace".to_string(), "10.21.0.0/16".to_string());
    let v = values_for(&est, &answers);
    assert_eq!(v.prefix, "contoso01");
    assert_eq!(v.vnets.iter().find(|p| p.resource_id == "prod-centralus-spoke").unwrap().address_space, "10.21.0.0/16");
    assert!(!v.defaults_used.iter().any(|d| d == "Naming prefix" || d.contains("Address space")));
}

#[test]
fn fingerprint_ignores_timestamps_but_not_content() {
    let a = sample();
    let mut b = a.clone();
    b.updated_at = "2027-01-01T00:00:00Z".into();
    assert_eq!(fingerprint(&a), fingerprint(&b));
    b.resources[0].quantity += 1;
    assert_ne!(fingerprint(&a), fingerprint(&b));
}

#[test]
fn cost_header_is_comments_with_the_exact_total() {
    let mut est = sample();
    // A name that tries to break out of the comment must stay inside it.
    est.resources[0].name = "hub\nresource evil 'x' = {}".into();
    let priced = price_estimate(&est, &mut fixtures());
    let h = cost_header(&est, &priced, &fingerprint(&est), "2026-12-03");
    assert!(h.lines().all(|l| l.starts_with("//")), "{h}");
    assert!(h.contains(&format!("Monthly total: {}", money(priced.totals.monthly))));
    assert!(h.contains("2023-01-01-preview"));
    if priced.totals.error_count > 0 {
        assert!(h.contains("NOT in the total"));
    }
}

#[test]
fn money_format() {
    use rust_decimal::Decimal;
    use std::str::FromStr;
    assert_eq!(money(Decimal::from_str("7439.255").unwrap()), "$7,439.26");
    assert_eq!(money(Decimal::from_str("0").unwrap()), "$0.00");
    assert_eq!(money(Decimal::from_str("1234567.5").unwrap()), "$1,234,567.50");
}
