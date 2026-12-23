//! Acceptance tests for task 007: library storage, checks, stale builds.

use azprice_bicep::{check_build, export_files, find_cli, find_cli_in, is_stale, iso_utc, new_build, BicepBuild, BicepCli, BuildStatus};
use azprice_core::engine::{EstimateResult, Totals};
use azprice_core::model::Estimate;
use azprice_core::store::Store;
use rust_decimal::Decimal;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::str::FromStr;

fn sample() -> Estimate {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/examples/sample-hub-spoke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn priced(est: &Estimate, monthly: &str) -> EstimateResult {
    let totals = Totals { monthly: Decimal::from_str(monthly).unwrap(), ..Default::default() };
    EstimateResult { estimate_id: est.id.clone(), currency: "USD".into(), lines: vec![], totals }
}

const NOW: &str = "2026-12-04T09:30:00Z";

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("azprice-007-{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_build_round_trips_through_the_store() {
    let est = sample();
    let mut answers = BTreeMap::new();
    answers.insert("prefix".to_string(), "contoso".to_string());
    let b = new_build("b1", &est, &priced(&est, "1234.567"), "guided", &answers, NOW).unwrap();
    assert_eq!(b.meta.status, "Draft");
    assert_eq!(b.meta.total, "1234.57");
    assert!(b.body.files.main_bicep.contains("// Monthly total: $1,234.57"));

    let s = Store::open_in_memory().unwrap();
    s.save_bicep_build(&b.meta, &b.body_json().unwrap()).unwrap();
    assert_eq!(s.list_bicep_builds().unwrap(), vec![b.meta.clone()]);
    let (meta, body) = s.get_bicep_build("b1").unwrap().unwrap();
    assert_eq!(BicepBuild::from_row(meta, &body).unwrap(), b);
    assert!(s.delete_bicep_build("b1").unwrap());
    assert!(s.list_bicep_builds().unwrap().is_empty());
}

#[test]
fn auto_mode_ignores_answers_and_unknown_modes_fail() {
    let est = sample();
    let mut answers = BTreeMap::new();
    answers.insert("prefix".to_string(), "contoso".to_string());
    let b = new_build("b", &est, &priced(&est, "1"), "auto", &answers, NOW).unwrap();
    assert!(b.body.answers.is_empty());
    assert!(new_build("b", &est, &priced(&est, "1"), "magic", &answers, NOW).is_err());
}

#[test]
fn without_a_bicep_cli_the_build_stays_draft() {
    assert_eq!(find_cli_in(None), BicepCli::None);
    assert_eq!(find_cli_in(Some(OsStr::new(""))), BicepCli::None);

    let est = sample();
    let mut b = new_build("b", &est, &priced(&est, "1"), "auto", &BTreeMap::new(), NOW).unwrap();
    check_build(&mut b, &est, &BicepCli::None, &tmp("nocli"), "2026-12-04T10:00:00Z");
    assert_eq!(b.status(), BuildStatus::Draft);
    assert!(b.body.message.contains("Bicep CLI not found"), "{}", b.body.message);
    assert_eq!(b.body.checks[0].name, "rules");
    assert!(b.body.checks[0].ok);
    assert_eq!(b.meta.updated_at, "2026-12-04T10:00:00Z");
}

#[test]
fn a_design_rule_error_fails_before_the_compiler() {
    let mut est = sample();
    // A Bastion host outside any VNet breaks rule 1.
    let bastion = est.resources.iter_mut().find(|r| r.kind == "bastion").expect("sample has a bastion");
    bastion.vnet = String::new();
    let mut b = new_build("b", &est, &priced(&est, "1"), "auto", &BTreeMap::new(), NOW).unwrap();
    check_build(&mut b, &est, &BicepCli::None, &tmp("rules"), NOW);
    assert_eq!(b.status(), BuildStatus::Failed);
    assert_eq!(b.body.checks.len(), 1, "the compiler must not run after a rule error");
}

#[test]
fn with_the_real_cli_the_sample_is_validated() {
    // Docker has the Bicep CLI; on a machine without it this test has nothing to check.
    let cli = find_cli();
    if cli == BicepCli::None {
        eprintln!("skipped: no Bicep CLI on PATH");
        return;
    }
    let est = sample();
    let mut b = new_build("b", &est, &priced(&est, "1"), "auto", &BTreeMap::new(), NOW).unwrap();
    check_build(&mut b, &est, &cli, &tmp("cli"), NOW);
    assert_eq!(b.status(), BuildStatus::Validated, "{}\n{:#?}", b.body.message, b.body.checks);
    assert_eq!(b.body.checks.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["rules", "build", "lint", "build-params"]);
}

#[test]
fn a_build_whose_estimate_changed_is_stale() {
    let est = sample();
    let b = new_build("b", &est, &priced(&est, "500.004"), "auto", &BTreeMap::new(), NOW).unwrap();
    assert!(!is_stale(&b, &est, &priced(&est, "500.00")), "same estimate and total");
    // Prices moved.
    assert!(is_stale(&b, &est, &priced(&est, "512.10")));
    // Resources changed, even with the same total.
    let mut changed = est.clone();
    changed.resources[0].quantity += 1;
    assert!(is_stale(&b, &changed, &priced(&changed, "500.00")));
}

#[test]
fn export_writes_three_files_and_never_overwrites() {
    let est = sample();
    let b = new_build("b", &est, &priced(&est, "1"), "auto", &BTreeMap::new(), NOW).unwrap();
    let dir = tmp("export");
    let written = export_files(&b.body.files, &dir).unwrap();
    assert_eq!(written.len(), 3);
    assert_eq!(std::fs::read_to_string(dir.join("main.bicep")).unwrap(), b.body.files.main_bicep);
    let err = export_files(&b.body.files, &dir).unwrap_err();
    assert!(err.contains("already exists"), "{err}");
    assert!(export_files(&b.body.files, &dir.join("missing")).is_err());
}

#[test]
fn iso_utc_formats_epoch_seconds() {
    assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(iso_utc(1_796_376_600), "2026-12-04T09:30:00Z");
}
