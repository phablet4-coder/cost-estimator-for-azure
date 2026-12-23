#[test]
fn crate_loads_and_reports_version() {
    assert_eq!(azprice_core::version(), "0.1.1");
    assert_eq!(azprice_core::HOURS_PER_MONTH, 730);
}
