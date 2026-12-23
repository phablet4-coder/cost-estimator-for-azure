//! Acceptance tests for task 009: AI advice never changes a build.

use azprice_bicep::{apply_advice, new_build, parse_advice, review_prompt, BicepBuild, CheckStep, Finding, LearnNote, Severity};
use azprice_core::engine::{EstimateResult, Totals};
use azprice_core::model::Estimate;
use rust_decimal::Decimal;
use std::collections::BTreeMap;

fn sample() -> Estimate {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/examples/sample-hub-spoke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn build(status: &str, checks: Vec<CheckStep>, findings: Vec<Finding>) -> BicepBuild {
    let est = sample();
    let priced = EstimateResult { estimate_id: est.id.clone(), currency: "USD".into(), lines: vec![], totals: Totals { monthly: Decimal::ONE, ..Default::default() } };
    let mut b = new_build("b1", &est, &priced, "auto", &BTreeMap::new(), "2026-12-04T09:30:00Z").unwrap();
    b.meta.status = status.into();
    b.body.checks = checks;
    b.body.findings = findings;
    b
}

fn step(name: &str, ok: bool, output: &str) -> CheckStep {
    CheckStep { name: name.into(), ok, output: output.into() }
}

fn compiler_failed() -> BicepBuild {
    build("Failed", vec![step("rules", true, ""), step("build", false, "main.bicep(12,5) : Error BCP035: missing property 'location'.")], vec![])
}

#[test]
fn looks_good_advice_never_passes_a_failed_build() {
    let before = compiler_failed();
    for reply in [
        r#"{"overall": "pass", "summary": "Looks good, ready to deploy.", "items": [{"resourceId": "", "verdict": "ok", "text": "Looks good."}]}"#,
        "Looks good to me, no issues.",
    ] {
        let mut b = before.clone();
        apply_advice(&mut b, parse_advice(reply));
        // Status, checks, findings and files are exactly as they were.
        assert_eq!(b.meta, before.meta);
        assert_eq!(b.body.checks, before.body.checks);
        assert_eq!(b.body.findings, before.body.findings);
        assert_eq!(b.body.files, before.body.files);
        assert_eq!(b.meta.status, "Failed");
        let a = b.body.advice.unwrap();
        assert_eq!(a.overall, "pass");
        assert_eq!(a.overall_overruled_by, "Bicep compiler", "{reply}");
        assert!(a.items.iter().all(|i| i.overruled_by == "Bicep compiler"));
    }
}

#[test]
fn ok_advice_on_a_resource_with_a_finding_is_overruled_and_the_finding_stays() {
    let finding = Finding { severity: Severity::Error, resource_id: "hub-vnet".into(), message: "GatewaySubnet must be /27 or larger.".into(), learn_url: "https://learn.microsoft.com/x".into() };
    let mut b = build("Failed", vec![step("rules", false, "Error hub-vnet: GatewaySubnet must be /27 or larger.")], vec![finding.clone()]);
    let reply = r#"{"overall": "fail", "summary": "One subnet is too small.", "items": [
        {"resourceId": "HUB-VNET", "verdict": "ok", "text": "The hub network is fine."},
        {"resourceId": "hub-vnet", "verdict": "issue", "text": "Make GatewaySubnet a /27."},
        {"resourceId": "kv", "verdict": "suggestion", "text": "Turn on purge protection.", "overruledBy": ""}
    ]}"#;
    apply_advice(&mut b, parse_advice(reply));
    assert_eq!(b.body.findings, vec![finding]);
    let a = b.body.advice.unwrap();
    assert_eq!(a.overall_overruled_by, "", "a 'fail' view agrees with the checks");
    assert!(a.items[0].overruled_by.starts_with("design rules (error: GatewaySubnet"), "{:?}", a.items[0]);
    assert_eq!(a.items[1].overruled_by, "");
    assert_eq!(a.items[2].overruled_by, "");
}

#[test]
fn a_draft_build_cannot_be_called_good_and_a_validated_one_can() {
    let mut draft = build("Draft", vec![step("rules", true, ""), step("build", false, "Bicep CLI not found.")], vec![]);
    apply_advice(&mut draft, parse_advice(r#"{"overall":"pass","summary":"Fine.","items":[]}"#));
    assert_eq!(draft.meta.status, "Draft");
    assert_eq!(draft.body.advice.unwrap().overall_overruled_by, "Bicep compiler (not run yet)");

    let mut ok = build("Validated", vec![step("rules", true, ""), step("build", true, ""), step("lint", true, "")], vec![]);
    apply_advice(&mut ok, parse_advice(r#"{"overall":"pass","summary":"Fine.","items":[{"resourceId":"","verdict":"ok","text":"Fine."}]}"#));
    let a = ok.body.advice.unwrap();
    assert_eq!(a.overall_overruled_by, "");
    assert_eq!(a.items[0].overruled_by, "");
}

#[test]
fn the_model_cannot_set_its_own_overruled_flag_or_odd_verdicts() {
    let a = parse_advice(r#"Sure! {"overall":"PASS","summary":"s","items":[{"resourceId":"x","verdict":"approved","text":"t","overruledBy":"nobody"},{"text":""}]} done"#);
    assert_eq!(a.overall, "pass");
    assert_eq!(a.items.len(), 1, "empty items are dropped");
    assert_eq!(a.items[0].verdict, "suggestion");
    assert_eq!(a.items[0].overruled_by, "");
    assert_eq!(parse_advice("Hard to say without more detail.").overall, "unsure");
}

#[test]
fn the_prompt_has_the_checks_findings_files_and_learn_notes() {
    let mut b = compiler_failed();
    b.body.findings.push(Finding { severity: Severity::Warning, resource_id: "fw".into(), message: "Premium needs a policy.".into(), learn_url: "https://learn.microsoft.com/fw".into() });
    let long = "x".repeat(5000);
    let p = review_prompt(&b, &[LearnNote { title: "Azure Firewall".into(), url: "https://learn.microsoft.com/azure/firewall".into(), content: long.clone() }]);
    assert!(p.contains("Status: Failed"));
    assert!(p.contains("- build: FAILED") && p.contains("BCP035"));
    assert!(p.contains("Warning on fw: Premium needs a policy."));
    assert!(p.contains(&b.body.files.main_bicep));
    assert!(p.contains("Azure Firewall (https://learn.microsoft.com/azure/firewall)"));
    assert!(!p.contains(&long), "Learn text is clipped");
}

#[test]
fn checking_again_clears_old_advice_and_old_builds_still_load() {
    let mut b = compiler_failed();
    apply_advice(&mut b, parse_advice("{}"));
    assert!(b.body.advice.is_some());
    let mut v: serde_json::Value = serde_json::from_str(&b.body_json().unwrap()).unwrap();
    v.as_object_mut().unwrap().remove("advice");
    let old = BicepBuild::from_row(b.meta.clone(), &v.to_string()).unwrap();
    assert!(old.body.advice.is_none());
}

#[test]
fn a_broken_reply_from_a_small_model_keeps_its_good_parts() {
    // Seen from qwen2.5-7b: a line of Bicep pasted into the middle of the JSON.
    let reply = "```json\n{ \"overall\": \"pass\", \"summary\": \"Mostly fine.\", \"items\": [\n { \"resourceId\": \"\", \"verdict\": \"ok\", \"text\": \"Looks good.\" },\n { \"resourceId\": \"\", TODO: no route tables are generated, \"verdict\": \"issue\", \"text\": \"broken\" },\n { \"resourceId\": \"fw\", \"verdict\": \"suggestion\", \"text\": \"Add rules.\" } ] }\n```";
    let a = parse_advice(reply);
    assert_eq!(a.overall, "pass");
    assert_eq!(a.summary, "Mostly fine.");
    assert_eq!(a.items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(), vec!["Looks good.", "Add rules."]);
    let mut b = compiler_failed();
    apply_advice(&mut b, a);
    let a = b.body.advice.unwrap();
    assert_eq!(a.overall_overruled_by, "Bicep compiler");
    assert_eq!(a.items[0].overruled_by, "Bicep compiler");
    assert_eq!(parse_advice("```\nJust prose.\n```").summary, "Just prose.");
}

#[test]
fn null_fields_do_not_lose_advice() {
    let a = parse_advice(r#"{"overall":"fail","summary":null,"items":[{"resourceId":null,"verdict":"issue","text":"Add NSGs"},{"resourceId":3,"verdict":"suggestion","text":"Tag it"},null,"junk"]}"#);
    assert_eq!(a.overall, "fail");
    assert_eq!(a.items.len(), 2, "{:?}", a.items);
    assert_eq!(a.items[0].resource_id, "");
    assert_eq!(a.items[1].resource_id, "3");
    assert_eq!(parse_advice(r#"{"overall":"fail","summary":"s","items":null}"#).items.len(), 0);
}

#[test]
fn recovery_handles_braces_in_strings_and_escapes() {
    let reply = r#"{"overall": "fail", "summary": "Line one.\nCafé \"quoted\".", "items": [
        {"resourceId": "kv", "verdict": "issue", "text": "Name it '${prefix}-kv'"},
        BROKEN,
        {"resourceId": "fw", "verdict": "issue", "text": "Add {rules}."} ] }"#;
    let a = parse_advice(reply);
    assert_eq!(a.summary, "Line one.\nCafé \"quoted\".");
    assert_eq!(a.items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(), vec!["Name it '${prefix}-kv'", "Add {rules}."]);
}

#[test]
fn hedged_plain_text_is_not_a_pass() {
    for t in ["It passes the linter but the subnet is too small.", "No issues with naming, but the firewall is wrong.", "Looks good, however the VPN is missing."] {
        assert_eq!(parse_advice(t).overall, "unsure", "{t}");
    }
    assert_eq!(parse_advice("Looks good to me, no issues.").overall, "pass");
}
