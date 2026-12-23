use azprice_core::model::Estimate;
use azprice_core::store::Store;

fn est(id: &str, name: &str, updated: &str) -> Estimate {
    Estimate {
        id: id.into(),
        name: name.into(),
        description: String::new(),
        source_document: String::new(),
        created_at: updated.into(),
        updated_at: updated.into(),
        resources: vec![],
        questions: vec![],
    }
}

#[test]
fn estimates_round_trip() {
    let s = Store::open_in_memory().unwrap();
    s.save_estimate(&est("a", "First", "2026-12-01T10:00:00Z"), "100.00").unwrap();
    s.save_estimate(&est("b", "Second", "2026-12-02T10:00:00Z"), "").unwrap();
    s.save_estimate(&est("a", "First renamed", "2026-12-03T10:00:00Z"), "120.00").unwrap();
    let list = s.list_estimates().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].name, "First renamed");
    assert_eq!(list[0].last_total, "120.00");
    assert_eq!(s.get_estimate("b").unwrap().unwrap().name, "Second");
    assert!(s.delete_estimate("b").unwrap());
    assert!(s.get_estimate("b").unwrap().is_none());
}

#[test]
fn price_cache_round_trip() {
    let s = Store::open_in_memory().unwrap();
    assert!(s.cache_get("f").unwrap().is_none());
    let rows = r#"[{"unitPrice":0.096,"tierMinimumUnits":0,"serviceName":"Virtual Machines","unitOfMeasure":"1 Hour","type":"Consumption"}]"#;
    s.cache_put("f", 1700000000, rows, 1).unwrap();
    let (t, got) = s.cache_get("f").unwrap().unwrap();
    assert_eq!(t, 1700000000);
    assert_eq!(got[0].unit_price.to_string(), "0.096");
    assert_eq!(s.cache_info().unwrap().rows, 1);
}

fn build(id: &str, name: &str, updated: &str) -> azprice_core::store::BicepBuildMeta {
    azprice_core::store::BicepBuildMeta {
        id: id.into(),
        name: name.into(),
        estimate_id: "est-1".into(),
        fingerprint: "abcd".into(),
        mode: "auto".into(),
        created_at: "2026-12-01T10:00:00Z".into(),
        updated_at: updated.into(),
        total: "100.00".into(),
        status: "Draft".into(),
    }
}

#[test]
fn bicep_builds_round_trip() {
    let s = Store::open_in_memory().unwrap();
    s.save_bicep_build(&build("a", "First", "2026-12-01T10:00:00Z"), r#"{"x":1}"#).unwrap();
    s.save_bicep_build(&build("b", "Second", "2026-12-02T10:00:00Z"), r#"{"x":2}"#).unwrap();
    let mut a = build("a", "First checked", "2026-12-03T10:00:00Z");
    a.status = "Validated".into();
    a.created_at = "ignored on update".into();
    s.save_bicep_build(&a, r#"{"x":3}"#).unwrap();

    let list = s.list_bicep_builds().unwrap();
    assert_eq!(list.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(list[0].status, "Validated");
    assert_eq!(list[0].created_at, "2026-12-01T10:00:00Z", "created_at is kept on update");

    let (meta, body) = s.get_bicep_build("a").unwrap().unwrap();
    assert_eq!(meta.name, "First checked");
    assert_eq!(body, r#"{"x":3}"#);

    assert!(s.delete_bicep_build("b").unwrap());
    assert!(!s.delete_bicep_build("b").unwrap());
    assert!(s.get_bicep_build("b").unwrap().is_none());
    assert_eq!(s.list_bicep_builds().unwrap().len(), 1);
}
