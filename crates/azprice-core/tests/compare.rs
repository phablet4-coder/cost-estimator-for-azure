//! Comparing two priced estimates (task 019). Prices come from the saved fixtures; the expected
//! differences are worked out by hand from the rows named in each comment.

mod common;

use azprice_core::compare::compare;
use common::*;

fn est(name: &str, resources: Vec<Resource>) -> Estimate {
    Estimate {
        id: name.into(),
        name: name.into(),
        description: String::new(),
        source_document: String::new(),
        created_at: String::new(),
        updated_at: String::new(),
        resources,
        questions: vec![],
    }
}

fn priced(e: &Estimate) -> EstimateResult {
    price(e.resources.clone())
}

#[test]
fn firewall_premium_against_standard() {
    let mut fw = res("firewall", &[("tier", "Premium")]);
    fw.id = "fw".into();
    let mut vm = res("vm", &[("sku", "Standard_D2s_v5")]);
    vm.id = "vm".into();
    let a = est("A", vec![fw.clone(), vm.clone()]);
    let mut fw_b = fw.clone();
    fw_b.params.insert("tier".into(), "Standard".into());
    let mut kv = res("key-vault", &[("tier", "Premium"), ("hsmKeys", "2")]);
    kv.id = "kv".into();
    let b = est("B", vec![fw_b, vm, kv]);
    let c = compare(&a, &priced(&a), &b, &priced(&b));

    // Premium 1.75/h vs Standard 1.25/h x 730 = -365; Key Vault 2 HSM keys x 1.00 = +2
    assert_eq!(c.delta, d("-363"));
    assert_eq!(c.unchanged_count, 1, "the VM is the same");
    assert_eq!(c.resources.len(), 2);
    let f = &c.resources[0];
    assert_eq!((f.name.as_str(), f.delta), ("firewall", d("-365")));
    assert_eq!(f.changes, vec!["tier: Premium -> Standard".to_string()]);
    let k = &c.resources[1];
    assert_eq!((k.a, k.b, k.changes.clone()), (None, Some(d("2")), vec!["added in B".to_string()]));
    let prod = c.by_environment.iter().find(|g| g.key == "Prod").unwrap();
    assert_eq!(prod.delta, d("-363"));
    assert!(c.by_environment_region.iter().any(|g| g.key == "Prod / eastus2"));
}

#[test]
fn matches_by_name_when_ids_differ_and_flags_incomplete_lines() {
    let mut a1 = res("log-analytics", &[("gbPerMonth", "100")]);
    a1.id = "x1".into();
    let mut b1 = a1.clone();
    b1.id = "y1".into();
    b1.params.insert("gbPerMonth".into(), "105".into());
    // A Central US SQL database: its storage rows are not in the fixtures, so that line errors.
    let mut sql = res("sql-database", &[("vcores", "2"), ("storageGb", "32")]);
    sql.region = "centralus".into();
    let a = est("A", vec![a1]);
    let b = est("B", vec![b1, sql]);
    let c = compare(&a, &priced(&a), &b, &priced(&b));
    // 5 more GB x 2.76 = 13.80
    let la = c.resources.iter().find(|r| r.kind == "log-analytics").unwrap();
    assert_eq!(la.delta, d("13.8"));
    assert_eq!(la.changes, vec!["gbPerMonth: 100 -> 105".to_string()]);
    let s = c.resources.iter().find(|r| r.kind == "sql-database").unwrap();
    assert!(s.b_incomplete && !s.a_incomplete);
    assert!(c.b_errors > 0 && c.a_errors == 0);
}
