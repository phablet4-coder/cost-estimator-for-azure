//! Golden tests against real Retail Prices API rows saved on 2026-12-03 (`tests/fixtures`).
//!
//! Every expected value is worked out by hand from the fixture prices in the comment next to it,
//! never copied from the engine's output. Region: East US 2 unless stated.

mod common;

use common::*;

#[test]
fn vm_linux_payg() {
    // 0.096/h x 730 h x 3
    let mut r = res("vm", &[("sku", "Standard_D2s_v5"), ("os", "linux")]);
    r.quantity = 3;
    assert_eq!(total(r), d("210.24"));
}

#[test]
fn vm_windows_payg_includes_license() {
    // "Virtual Machines Dsv5 Series Windows" 0.188/h x 730
    assert_eq!(total(res("vm", &[("sku", "Standard_D2s_v5"), ("os", "windows")])), d("137.24"));
}

#[test]
fn vm_reservation_is_whole_term_price() {
    // Reservation 1 Year unitPrice 519 (whole term, though unitOfMeasure says "1 Hour") / 12 x 2
    let mut r = res("vm", &[("sku", "Standard_D2s_v5")]);
    r.quantity = 2;
    r.commitment = "ri-1y".into();
    assert_eq!(total(r), d("86.5"));
    // 3 Years 997 / 36
    let mut r = res("vm", &[("sku", "Standard_D2s_v5")]);
    r.commitment = "ri-3y".into();
    assert_eq!(total(r), (d("997") / d("36")).round_dp(6));
}

#[test]
fn vm_windows_reservation_adds_license_at_payg() {
    // 519 / 12 = 43.25 compute, plus (0.188 - 0.096) x 730 = 67.16 Windows license
    let mut r = res("vm", &[("sku", "Standard_D2s_v5"), ("os", "windows")]);
    r.commitment = "ri-1y".into();
    assert_eq!(total(r), d("110.41"));
}

#[test]
fn vm_savings_plan() {
    // savingsPlan "3 Years" 0.04512/h x 730
    let mut r = res("vm", &[("sku", "Standard_D2s_v5")]);
    r.commitment = "sp-3y".into();
    assert_eq!(total(r), d("32.9376"));
}

#[test]
fn vm_with_os_disk() {
    // 0.096 x 730 = 70.08, plus P10 LRS Disk 17.92/month
    assert_eq!(total(res("vm", &[("sku", "Standard_D2s_v5"), ("osDisk", "P10")])), d("88.00"));
}

#[test]
fn managed_disks() {
    // E10 LRS Disk 9.6/month x 2
    let mut r = res("managed-disk", &[("tier", "E10")]);
    r.quantity = 2;
    assert_eq!(total(r), d("19.2"));
    // P10 ZRS Disk 26.88
    assert_eq!(total(res("managed-disk", &[("tier", "P10"), ("redundancy", "ZRS")])), d("26.88"));
}

#[test]
fn firewall_premium() {
    // Premium Deployment 1.75/h x 730 = 1277.50 (the design's "about $1,300 per region"),
    // plus Premium Data Processed 0.016 x 1000 GB = 16
    assert_eq!(total(res("firewall", &[("tier", "Premium")])), d("1277.5"));
    assert_eq!(total(res("firewall", &[("tier", "Premium"), ("gbProcessed", "1000")])), d("1293.5"));
    // Standard Deployment 1.25 x 730
    assert_eq!(total(res("firewall", &[("tier", "Standard")])), d("912.5"));
}

#[test]
fn bandwidth_is_tiered_and_non_primary() {
    // East US 2 egress rows are all isPrimaryMeterRegion=false; a primary-only filter would price this at 0.
    // Microsoft network routing: 0-100 GB free, then 0.087 to 10335 GB, then 0.083.
    assert_eq!(total(res("bandwidth", &[("gb", "1000")])), d("78.3"));
    // 10235 x 0.087 = 890.445, plus (20000 - 10335) x 0.083 = 802.195
    assert_eq!(total(res("bandwidth", &[("gb", "20000")])), d("1692.64"));
    // Internet routing: (1000 - 100) x 0.08
    assert_eq!(total(res("bandwidth", &[("gb", "1000"), ("routing", "internet")])), d("72"));
}

#[test]
fn bastion_standard_and_scale_units() {
    // Standard Gateway 0.29 x 730 = 211.70
    assert_eq!(total(res("bastion", &[("sku", "Standard")])), d("211.7"));
    // plus 2 additional instances x 0.14 x 730 = 204.40
    assert_eq!(total(res("bastion", &[("sku", "Standard"), ("instances", "4")])), d("416.1"));
}

#[test]
fn vpn_gateway_and_p2s_beyond_included() {
    // VpnGw1AZ 0.21 x 730
    assert_eq!(total(res("vpn-gateway", &[("sku", "VpnGw1AZ")])), d("153.3"));
    // plus (200 - 128) connections x 730 h x 0.01 = 525.60
    assert_eq!(total(res("vpn-gateway", &[("sku", "VpnGw1AZ"), ("p2sConnections", "200")])), d("678.9"));
}

#[test]
fn sql_general_purpose_zone_redundant() {
    // "2 vCore" 0.304434 x 730 = 222.23682; "2 vCore Zone Redundancy" 0.18266 x 730 = 133.3418;
    // ZR storage 0.23 x 32 = 7.36; log 30% of 32 = 9.6 GB x 0.23 = 2.208;
    // license (Global) 0.099966 x 730 x 2 vCores = 145.95036
    let r = res("sql-database", &[("vcores", "2"), ("zoneRedundant", "yes"), ("storageGb", "32")]);
    assert_eq!(total(r), d("511.09698"));
    // Azure Hybrid Benefit drops the license line: 511.09698 - 145.95036
    let r = res("sql-database", &[("vcores", "2"), ("zoneRedundant", "yes"), ("storageGb", "32"), ("license", "hybrid-benefit")]);
    assert_eq!(total(r), d("365.14662"));
    // Central US secondary, not zone redundant: 2 vCore 0.36532 x 730 = 266.6836, storage 0.115 x 32 = 3.68
    let mut r = res("sql-database", &[("vcores", "2"), ("storageGb", "32")]);
    r.region = "centralus".into();
    let out = price(vec![r]);
    // Central US storage rows were not fetched into the fixtures: that line must fail loudly, not be zero.
    let compute = out.lines.iter().find(|l| l.label.contains("compute")).unwrap();
    assert_eq!(compute.monthly.round_dp(6), d("266.6836"));
    assert!(out.lines.iter().any(|l| l.label.contains("storage") && l.error.is_some()));
}

#[test]
fn load_balancer_priced_in_global_region() {
    // Standard Included LB Rules 0.025 x 730 = 18.25 (armRegionName "Global")
    assert_eq!(total(res("load-balancer", &[])), d("18.25"));
    // 8 rules: 3 extra x 730 x 0.01 = 21.90
    assert_eq!(total(res("load-balancer", &[("rules", "8")])), d("40.15"));
}

#[test]
fn nat_gateway_standardv2_with_data() {
    // Standard Gateway 0.045 x 730 = 32.85, plus 100 GB x 0.045 = 4.50
    assert_eq!(total(res("nat-gateway", &[("gbProcessed", "100")])), d("37.35"));
}

#[test]
fn ddos_ip_protection() {
    // IP Protection Resource 0.2726 x 730 x 3 IPs
    let mut r = res("ddos-ip-protection", &[]);
    r.quantity = 3;
    assert_eq!(total(r), d("596.994"));
}

#[test]
fn log_analytics_first_5gb_free() {
    // (100 - 5) x 2.76
    assert_eq!(total(res("log-analytics", &[("gbPerMonth", "100")])), d("262.2"));
}

#[test]
fn front_door_premium() {
    // Premium Base Fees 330/month (Zone 1); 1000 GB x 0.0825 = 82.50
    assert_eq!(total(res("front-door", &[("tier", "Premium")])), d("330"));
    assert_eq!(total(res("front-door", &[("tier", "Premium"), ("gbOut", "1000")])), d("412.5"));
}

#[test]
fn private_endpoints() {
    // Standard Private Endpoint 0.01 x 730 x 4
    let mut r = res("private-endpoint", &[]);
    r.quantity = 4;
    assert_eq!(total(r), d("29.2"));
}

#[test]
fn key_vault_premium() {
    // 100,000 operations = 10 x 10K x 0.03 = 0.30; 2 HSM keys x 1.00
    assert_eq!(total(res("key-vault", &[("tier", "Premium"), ("operations", "100000"), ("hsmKeys", "2")])), d("2.3"));
}

#[test]
fn dns_zones_tiered_by_count() {
    // 25 x 0.50 + 5 x 0.10
    let mut r = res("dns-zone", &[]);
    r.quantity = 30;
    assert_eq!(total(r), d("13"));
}

#[test]
fn private_dns_resolver() {
    // 1 inbound + 1 outbound endpoint x 180/month
    assert_eq!(total(res("private-dns-resolver", &[])), d("360"));
}

#[test]
fn blob_hot_gzrs() {
    // Hot GZRS Data Stored 0.0414 x 1000 GB
    assert_eq!(total(res("storage-blob", &[("redundancy", "GZRS"), ("gb", "1000")])), d("41.4"));
}

#[test]
fn public_ips() {
    // Standard IPv4 Static Public IP 0.005 x 730 x 5
    let mut r = res("public-ip", &[]);
    r.quantity = 5;
    assert_eq!(total(r), d("18.25"));
}

#[test]
fn missing_input_is_an_error_not_zero() {
    let out = price(vec![res("sql-database", &[])]);
    assert_eq!(out.totals.error_count, 1);
    assert!(out.lines[0].error.as_deref().unwrap().contains("vCores"));
    let out = price(vec![res("no-such-kind", &[])]);
    assert!(out.lines[0].error.as_deref().unwrap().contains("No pricing rule"));
}

#[test]
fn unknown_sku_is_not_found() {
    // There is no "3 vCore" General Purpose SKU.
    let out = price(vec![res("sql-database", &[("vcores", "3")])]);
    assert!(out.lines[0].error.as_deref().unwrap().contains("No price found"));
}

#[test]
fn totals_split_by_environment_and_region() {
    let a = res("firewall", &[("tier", "Premium")]);
    let mut b = res("firewall", &[("tier", "Standard")]);
    b.id = "r-b".into();
    b.environment = "Nonprod".into();
    let out = price(vec![a, b]);
    assert_eq!(out.totals.by_environment["Prod"], d("1277.5"));
    assert_eq!(out.totals.by_environment["Nonprod"], d("912.5"));
    assert_eq!(out.totals.by_environment_region["Prod"]["eastus2"], d("1277.5"));
    assert_eq!(out.totals.monthly, d("2190"));
}

// ---- Pricing rules added on 2026-12-04 (fixtures saved the same day). ----

#[test]
fn defender_for_servers() {
    // Standard P2 Node 0.02/h x 730 x 3; Standard P1 Node 0.00672/h x 730 x 2
    let mut r = res("defender-servers", &[("plan", "P2")]);
    r.quantity = 3;
    assert_eq!(total(r), d("43.8"));
    let mut r = res("defender-servers", &[("plan", "P1")]);
    r.quantity = 2;
    assert_eq!(total(r), d("9.8112"));
}

#[test]
fn backup_for_vms() {
    // 600 GB = 2 started 500 GB blocks x 10/month; Standard GRS Data Stored 200 GB x 0.0448 = 8.96; x 2 VMs
    let mut r = res("backup-vm", &[("sizeGb", "600"), ("redundancy", "GRS"), ("storedGb", "200")]);
    r.quantity = 2;
    assert_eq!(total(r), d("57.92"));
    // 40 GB is half an instance (calculator: $5.00): 5 + 100 GB x LRS 0.0224
    assert_eq!(total(res("backup-vm", &[("sizeGb", "40"), ("redundancy", "LRS"), ("storedGb", "100")])), d("7.24"));
}

#[test]
fn app_configuration_per_day() {
    // Standard Instance 1.2/day x 730/24 days = 36.5; 300,000 - 200,000 included = 100,000 a day
    // x 30.41667 days / 10K x 0.06 = 18.25
    assert_eq!(total(res("app-configuration", &[("tier", "Standard")])), d("36.5"));
    assert_eq!(total(res("app-configuration", &[("tier", "Standard"), ("requestsPerDay", "300000")])), d("54.75"));
    // Premium Instance 9.6/day = 292; one extra replica 4.8/day = 146
    assert_eq!(total(res("app-configuration", &[("tier", "Premium"), ("replicas", "1")])), d("438"));
    assert_eq!(total(res("app-configuration", &[("tier", "Free")])), d("0"));
}

#[test]
fn email_and_artifact_signing_are_global() {
    // Basic Sent Email 100,000 x 0.00025 = 25; Basic Data Transferred 2,000 MB x 0.00012 = 0.24
    assert_eq!(total(res("email", &[("emails", "100000"), ("mb", "2000")])), d("25.24"));
    // Basic Account 9.99 + (8,000 - 5,000) x 0.005 = 15; Premium Account 99.99 within quota
    assert_eq!(total(res("trusted-signing", &[("tier", "Basic"), ("signatures", "8000")])), d("24.99"));
    assert_eq!(total(res("trusted-signing", &[("tier", "Premium"), ("signatures", "8000")])), d("99.99"));
}

#[test]
fn sql_backup_storage_beyond_the_free_amount() {
    // 100 GB PITR backups - 64 GB data size free = 36 GB x RA-GRS 0.2 = 7.2; LTR 500 GB x Backup RA-GRS 0.05 = 25
    let base = [("vcores", "2"), ("storageGb", "64")];
    let without = total(res("sql-database", &base));
    let with = |extra: &[(&str, &str)]| total(res("sql-database", &[base.as_slice(), extra].concat()));
    assert_eq!(with(&[("pitrBackupGb", "100"), ("ltrBackupGb", "500")]) - without, d("32.2"));
    // LRS: 36 x 0.1 + 500 x 0.025
    assert_eq!(with(&[("pitrBackupGb", "100"), ("ltrBackupGb", "500"), ("backupRedundancy", "LRS")]) - without, d("16.1"));
    // Within the free amount: nothing.
    assert_eq!(with(&[("pitrBackupGb", "60")]), without);
}

#[test]
fn log_analytics_commitment_tiers() {
    // 100 GB/day tier 196/day (Azure Monitor fixture); a month is 730 / 24 days.
    // 3,000 GB (98.6 GB a day): pay-as-you-go (3000 - 5) x 2.76 = 8,266.20; the 100 GB tier
    // 30.416667 days x 196 = 5,961.67 is cheaper, so Cheapest picks it.
    let r = res("log-analytics", &[("gbPerMonth", "3000")]);
    let out = price(vec![r]);
    assert_eq!(out.lines.len(), 1);
    assert!(out.lines[0].label.contains("100 GB/day"), "{}", out.lines[0].label);
    assert!(out.lines[0].note.contains("Cheapest"), "{}", out.lines[0].note);
    assert_eq!(out.totals.monthly.round_dp(2), d("5961.67"));
    // Forced to pay-as-you-go.
    assert_eq!(total(res("log-analytics", &[("gbPerMonth", "3000"), ("pricingTier", "Pay-as-you-go")])), d("8266.2"));
    // Forced to 200 GB/day with 9,000 GB (295.9 GB a day): 9000 / 200 = 45 units x 368.
    assert_eq!(total(res("log-analytics", &[("gbPerMonth", "9000"), ("pricingTier", "200")])), d("16560"));
}

#[test]
fn log_analytics_retention() {
    // Task 025. 3,000 GB a month = 3000 x 24 / 730 = 98.630137 GB a day.
    // 90 days analytics: 59 days beyond the free 31 = 72000 x 59 / 730 = 5,819.178 GB x 0.12 = 698.3014.
    // 365 days total: 275 days long-term = 72000 x 275 / 730 = 27,123.288 GB x 0.02 (Data Archive) = 542.4658.
    let base = [("gbPerMonth", "3000"), ("pricingTier", "Pay-as-you-go")];
    let with = |extra: &[(&str, &str)]| {
        let mut v = base.to_vec();
        v.extend_from_slice(extra);
        price(vec![res("log-analytics", &v)])
    };
    let out = with(&[("retentionDays", "90"), ("totalRetentionDays", "365")]);
    assert_eq!(out.totals.error_count, 0);
    assert_eq!(out.lines.len(), 3);
    assert_eq!(out.lines[1].monthly.round_dp(2), d("698.30"));
    assert_eq!(out.lines[2].monthly.round_dp(2), d("542.47"));
    // 8,266.20 ingestion + 1,240.7671 retention.
    assert_eq!(out.totals.monthly.round_dp(2), d("9506.97"));
    // A Sentinel workspace keeps 90 days free: only the long-term line.
    let out = with(&[("retentionDays", "90"), ("totalRetentionDays", "365"), ("freeRetentionDays", "90")]);
    assert_eq!((out.lines.len(), out.totals.monthly.round_dp(2)), (2, d("8808.67")));
    // Defaults (31 days, no long-term) add nothing.
    assert_eq!(with(&[]).lines.len(), 1);
    // Cheapest keeps the retention lines on the tier it picks: 100 GB/day 5,961.6667 + 1,240.7671.
    let out = price(vec![res("log-analytics", &[("gbPerMonth", "3000"), ("retentionDays", "90"), ("totalRetentionDays", "365")])]);
    assert!(out.lines[0].label.contains("100 GB/day"), "{}", out.lines[0].label);
    assert_eq!((out.lines.len(), out.totals.monthly.round_dp(2)), (3, d("7202.43")));
    // Out-of-range retention is an error line, never $0.
    assert_eq!(with(&[("retentionDays", "800")]).totals.error_count, 1);
    assert_eq!(with(&[("retentionDays", "90"), ("totalRetentionDays", "60")]).totals.error_count, 1);
}

#[test]
fn log_analytics_basic_and_auxiliary_plans() {
    // Task 026 (Azure Monitor fixture): Basic 1,000 GB x 0.50 = 500; Auxiliary 2,000 GB x 0.05 = 100;
    // 500 GB scanned x 0.005 = 2.50. Pay-as-you-go analytics (3000 - 5) x 2.76 = 8,266.20.
    let plans = [("basicGbPerMonth", "1000"), ("auxiliaryGbPerMonth", "2000"), ("queryGbScanned", "500")];
    let mut v = vec![("gbPerMonth", "3000"), ("pricingTier", "Pay-as-you-go")];
    v.extend_from_slice(&plans);
    let out = price(vec![res("log-analytics", &v)]);
    assert_eq!((out.lines.len(), out.totals.error_count, out.totals.monthly), (4, 0, d("8868.7")));
    // Cheapest: the 100 GB/day tier (5,961.6667) plus the same 602.50.
    let mut v = vec![("gbPerMonth", "3000")];
    v.extend_from_slice(&plans);
    assert_eq!(price(vec![res("log-analytics", &v)]).totals.monthly.round_dp(2), d("6564.17"));
}

#[test]
fn defender_plans() {
    // Task 026 (defender_plans fixture, East US 2), 730 hours a month.
    let plan = |plan: &str, qty: u32, extra: &[(&str, &str)]| {
        let mut v = vec![("plan", plan)];
        v.extend_from_slice(extra);
        let mut r = res("defender-plan", &v);
        r.quantity = qty;
        price(vec![r])
    };
    // Storage: 3 accounts x 0.0134 x 730 = 29.346; 100 GB scanned x 0.15 x 3 = 45; 10M x 0.1492 x 3 = 4.476.
    let st = plan("Storage", 3, &[("malwareGb", "100"), ("extraTransactionsM", "10")]);
    assert_eq!((st.lines.len(), st.totals.monthly), (3, d("78.822")));
    // Key Vault 2 x 0.00034 x 730; Resource Manager 0.0069 x 730; App Service 4 x 0.02 x 730.
    assert_eq!(plan("Key Vault", 2, &[]).totals.monthly, d("0.4964"));
    assert_eq!(plan("Resource Manager", 1, &[]).totals.monthly, d("5.037"));
    assert_eq!(plan("App Service", 4, &[]).totals.monthly, d("58.4"));
    // Monthly per server: Azure SQL 2 x 15; PostgreSQL 15; MySQL 15.
    assert_eq!(plan("Azure SQL", 2, &[]).totals.monthly, d("30"));
    assert_eq!(plan("PostgreSQL", 1, &[]).totals.monthly, d("15"));
    assert_eq!(plan("MySQL", 1, &[]).totals.monthly, d("15"));
    // Cosmos DB 1,000 RU/s = 10 units x 0.0012 x 730; Containers 16 vCores x 0.00941 x 730.
    assert_eq!(plan("Cosmos DB", 10, &[]).totals.monthly, d("8.76"));
    assert_eq!(plan("Containers", 16, &[]).totals.monthly, d("109.9088"));
    // Storage-only inputs on another plan: an error line, never $0.
    assert_eq!(plan("Key Vault", 1, &[("malwareGb", "5")]).totals.error_count, 1);
}

#[test]
fn blob_operations_need_the_right_redundancy() {
    // Geo-replication is an error on LRS, never a silent $0.
    let out = price(vec![res("storage-blob", &[("gb", "10"), ("geoGb", "5")])]);
    assert_eq!(out.totals.error_count, 1);
    // Premium SSD has no transaction charge: entering one is an error.
    let out = price(vec![res("managed-disk", &[("tier", "P10"), ("transactions", "1000")])]);
    assert_eq!(out.totals.error_count, 1);
}
