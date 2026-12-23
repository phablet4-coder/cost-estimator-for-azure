//! Golden tests against the official Azure Pricing Calculator (azure.microsoft.com/pricing/calculator).
//!
//! Expected values were read from the calculator on 2026-12-03: East US 2, USD, Microsoft Customer
//! Agreement, 730 hours, no Dev/Test pricing. The settings used are in the comment on each check.
//! The engine runs on the API rows saved the same day (`tests/fixtures`), and its monthly total
//! must match the calculator to the cent. When Microsoft changes a price, refresh the fixtures and
//! re-read these values from the calculator; never copy them from the engine.

mod common;

use common::*;

/// Monthly total to the cent, the way the calculator shows it.
fn cents(r: Resource) -> Decimal {
    total(r).round_dp(2)
}

#[test]
fn calc_vm_windows_payg() {
    // Virtual Machines: Windows (License included), D2s v5, 1 VM, pay as you go.
    // Calculator: compute $70.08 + OS license $67.16 = $137.24.
    assert_eq!(cents(res("vm", &[("sku", "Standard_D2s_v5"), ("os", "windows")])), d("137.24"));
}

#[test]
fn calc_vm_windows_reserved_1y() {
    // Same VM, 1 year reserved, monthly payment. Calculator: compute $43.25 + license $67.16 = $110.41.
    let mut r = res("vm", &[("sku", "Standard_D2s_v5"), ("os", "windows")]);
    r.commitment = "ri-1y".into();
    assert_eq!(cents(r), d("110.41"));
}

#[test]
fn calc_vm_linux_reserved_1y() {
    // Linux (Ubuntu), D2s v5, 1 year reserved. Calculator: $43.25.
    let mut r = res("vm", &[("sku", "Standard_D2s_v5"), ("os", "linux")]);
    r.commitment = "ri-1y".into();
    assert_eq!(cents(r), d("43.25"));
}

#[test]
fn calc_vm_linux_savings_plan_3y() {
    // Linux (Ubuntu), D2s v5, 3 year savings plan. Calculator: $32.94.
    let mut r = res("vm", &[("sku", "Standard_D2s_v5"), ("os", "linux")]);
    r.commitment = "sp-3y".into();
    assert_eq!(cents(r), d("32.94"));
}

#[test]
fn calc_firewall() {
    // Azure Firewall, 1 logical firewall unit x 730 hours.
    // Standard, 0 GB: $912.50. Premium, 0 GB: $1,277.50. Premium, 1000 GB processed: $1,293.50.
    assert_eq!(cents(res("firewall", &[("tier", "Standard")])), d("912.50"));
    assert_eq!(cents(res("firewall", &[("tier", "Premium")])), d("1277.50"));
    assert_eq!(cents(res("firewall", &[("tier", "Premium"), ("gbProcessed", "1000")])), d("1293.50"));
}

#[test]
fn calc_bastion_standard() {
    // Azure Bastion, Standard tier, 730 hours, 0 additional scale units, 5 GB outbound
    // (inside the free 5 GB). Calculator: $211.70.
    assert_eq!(cents(res("bastion", &[("sku", "Standard")])), d("211.70"));
}

#[test]
fn calc_vpn_gateway() {
    // VPN Gateway, VpnGw1AZ, 730 gateway hours. 0 additional P2S: $153.30.
    // 72 additional P2S connections (200 in all; 128 included) x 730 hours: $678.90.
    assert_eq!(cents(res("vpn-gateway", &[("sku", "VpnGw1AZ")])), d("153.30"));
    assert_eq!(cents(res("vpn-gateway", &[("sku", "VpnGw1AZ"), ("p2sConnections", "200")])), d("678.90"));
}

#[test]
fn calc_bandwidth_internet_egress() {
    // Bandwidth, Internet Egress from East US 2 routed via Microsoft Global Network, 1000 GB.
    // Calculator: $78.30.
    assert_eq!(cents(res("bandwidth", &[("gb", "1000")])), d("78.30"));
}

#[test]
fn calc_sql_general_purpose_zone_redundant() {
    // Azure SQL Database: Single Database, vCore, General Purpose, Provisioned, Standard-series
    // (Gen 5), 2 vCore, Zone Redundant, pay as you go, 32 GB data.
    // Calculator: compute $355.58 + SQL license $145.95 + data $7.36 + log 9.6 GB $2.21 = $511.10.
    let base = [("vcores", "2"), ("zoneRedundant", "yes"), ("storageGb", "32")];
    assert_eq!(cents(res("sql-database", &base)), d("511.10"));
    // Same with "Bring Your Own License (Azure Hybrid Benefit)": $365.15.
    let mut ahb = base.to_vec();
    ahb.push(("license", "hybrid-benefit"));
    assert_eq!(cents(res("sql-database", &ahb)), d("365.15"));
}

#[test]
fn calc_backup_protected_instances() {
    // Azure Backup, Azure VMs, Standard policy, 1 VM, read on 2026-12-04 (protected instance line only):
    // 40 GB = $5.00, 50 GB = $5.00, 600 GB = $20.00. Backup storage set to 0 here.
    for (gb, want) in [("40", "5"), ("50", "5"), ("600", "20")] {
        assert_eq!(cents(res("backup-vm", &[("sizeGb", gb), ("storedGb", "0")])), d(want), "{gb} GB");
    }
}

// Read on 2026-12-04, East US 2 (the settings above unless a comment says otherwise).

#[test]
fn calc_log_analytics_cheapest_tier() {
    // Azure Monitor, Log Data Ingestion, Analytics Logs. The calculator takes GB per day x 30 days and
    // picks the cheapest pricing tier. 2 GB/day = 60 GB: pay-as-you-go with 5 GB free = $151.80.
    // 150 GB/day = 4,500 GB: "uses 100 GB/day commitment tier" = $8,820.00.
    assert_eq!(cents(res("log-analytics", &[("gbPerMonth", "60")])), d("151.80"));
    assert_eq!(cents(res("log-analytics", &[("gbPerMonth", "4500")])), d("8820.00"));
}

#[test]
fn calc_blob_hot_gzrs_with_operations() {
    // Storage Accounts: Block Blob, General Purpose V2, flat namespace, Hot, GZRS, 1,000 GB, pay as you
    // go; 10 x 10,000 write, 10 x 10,000 list and create container, 10 x 10,000 read, 1 x 10,000 other
    // operations; 1,000 GB retrieval ($0 on Hot) and write (free); 1,000 GB geo-replication.
    // Calculator: capacity $41.40, monthly $63.69.
    let r = res("storage-blob", &[("redundancy", "GZRS"), ("gb", "1000"), ("writeOps", "100000"), ("listOps", "100000"), ("readOps", "100000"), ("otherOps", "10000"), ("geoGb", "1000")]);
    assert_eq!(cents(r), d("63.69"));
}

#[test]
fn calc_managed_disks() {
    // Managed Disks, 1 disk. Premium SSD P10: LRS $17.92, ZRS $26.88. Standard SSD E10 with
    // 100 transaction units (10,000 transactions each): LRS $9.80, ZRS $14.60.
    assert_eq!(cents(res("managed-disk", &[("tier", "P10")])), d("17.92"));
    assert_eq!(cents(res("managed-disk", &[("tier", "P10"), ("redundancy", "ZRS")])), d("26.88"));
    assert_eq!(cents(res("managed-disk", &[("tier", "E10"), ("transactions", "1000000")])), d("9.80"));
    assert_eq!(cents(res("managed-disk", &[("tier", "E10"), ("redundancy", "ZRS"), ("transactions", "1000000")])), d("14.60"));
}

#[test]
fn calc_front_door() {
    // Azure Front Door, zone North America, base cost on: 1,000 GB edge to client, 1,000 GB edge to
    // origin, 100 x 10,000 requests. Calculator: Premium $434.00, Standard $138.40.
    let fd = |tier| res("front-door", &[("tier", tier), ("gbOut", "1000"), ("gbToOrigin", "1000"), ("requests", "1000000")]);
    assert_eq!(cents(fd("Premium")), d("434.00"));
    assert_eq!(cents(fd("Standard")), d("138.40"));
}

#[test]
fn calc_app_configuration_standard() {
    // App Configuration, Standard: configuration store 30 days x $1.20 = $36.00, and 10,000 overage
    // requests = $0.06 (the calculator's default estimate showed $36.06 for both).
    let mut r = res("app-configuration", &[("tier", "Standard")]);
    r.hours = d("720");
    assert_eq!(cents(r), d("36.00"));
    // One day with 10,000 requests over the 200,000 included.
    let mut r = res("app-configuration", &[("tier", "Standard"), ("requestsPerDay", "210000")]);
    r.hours = d("24");
    assert_eq!(cents(r), d("1.26"));
}
