//! What each kind of resource bills, as meters.
//!
//! This is the "dependency engine" the Azure Pricing Calculator has and the pricing MCP servers
//! do not: one resource expands into every meter it really bills. Every meter name below was
//! copied from live Retail Prices API rows (fixtures in `tests/fixtures`), and every included
//! amount cites where it comes from.

use crate::cost::Commitment;
use crate::model::Resource;
use crate::select::MeterSpec;
use rust_decimal::Decimal;
use serde::Serialize;
use std::str::FromStr;

// ---------------------------------------------------------------------------------------------
// Catalog: the kinds and their parameters. The UI builds its forms from this.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ParamDef {
    pub key: &'static str,
    pub label: &'static str,
    /// text, number, select, bool
    pub kind: &'static str,
    pub default: &'static str,
    pub options: Vec<&'static str>,
    pub required: bool,
    pub help: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KindDef {
    pub id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    /// Uses `quantity` as instance count.
    pub uses_quantity: bool,
    /// Uses `hours`.
    pub uses_hours: bool,
    /// Can be bought with reservations or savings plans.
    pub uses_commitment: bool,
    /// Draws as a container (VNet) rather than a node.
    pub is_network: bool,
    pub params: Vec<ParamDef>,
    pub notes: &'static str,
}

fn p(key: &'static str, label: &'static str, kind: &'static str, default: &'static str, help: &'static str) -> ParamDef {
    ParamDef { key, label, kind, default, options: vec![], required: false, help }
}
fn req(mut d: ParamDef) -> ParamDef {
    d.required = true;
    d
}
fn sel(key: &'static str, label: &'static str, default: &'static str, options: &[&'static str], help: &'static str) -> ParamDef {
    ParamDef { key, label, kind: "select", default, options: options.to_vec(), required: false, help }
}

const DISK_TIERS: &[&str] = &[
    "", "P1", "P2", "P3", "P4", "P6", "P10", "P15", "P20", "P30", "P40", "P50", "P60", "P70", "P80", "E1", "E2", "E3",
    "E4", "E6", "E10", "E15", "E20", "E30", "E40", "E50", "E60", "E70", "E80", "S4", "S6", "S10", "S15", "S20", "S30",
    "S40", "S50", "S60", "S70", "S80",
];

#[allow(clippy::too_many_lines)]
pub fn catalog() -> Vec<KindDef> {
    let k = |id, label, category, q, h, c, params: Vec<ParamDef>, notes| KindDef {
        id,
        label,
        category,
        uses_quantity: q,
        uses_hours: h,
        uses_commitment: c,
        is_network: false,
        params,
        notes,
    };
    vec![
        k("vm", "Virtual machine", "Compute", true, true, true, vec![
            req(p("sku", "VM size (armSkuName)", "text", "Standard_D2s_v5", "For example Standard_D2s_v5")),
            sel("os", "Operating system", "linux", &["linux", "windows"], "Windows prices include the license"),
            sel("osDisk", "OS disk tier", "", DISK_TIERS, "Leave empty if priced as its own managed disk"),
            sel("osDiskRedundancy", "OS disk redundancy", "LRS", &["LRS", "ZRS"], ""),
        ], "Compute, Windows license under reservations and savings plans, and the OS disk."),
        k("vmss", "VM scale set", "Compute", true, true, true, vec![
            req(p("sku", "VM size (armSkuName)", "text", "Standard_D2s_v5", "")),
            sel("os", "Operating system", "linux", &["linux", "windows"], ""),
            sel("osDisk", "OS disk tier", "", DISK_TIERS, ""),
            sel("osDiskRedundancy", "OS disk redundancy", "LRS", &["LRS", "ZRS"], ""),
        ], "Quantity is the instance count. Scale sets have no charge of their own."),
        k("managed-disk", "Managed disk", "Storage", true, false, false, vec![
            req(sel("tier", "Disk tier", "P10", &DISK_TIERS[1..], "P = Premium SSD, E = Standard SSD, S = Standard HDD")),
            sel("redundancy", "Redundancy", "LRS", &["LRS", "ZRS"], ""),
            p("transactions", "Transactions per disk per month", "number", "0", "Standard SSD and HDD only, in 256 KiB I/O units; Premium SSD includes them"),
        ], "Priced per disk per month."),
        k("public-ip", "Public IP address", "Networking", true, true, false, vec![
            sel("sku", "SKU", "standard", &["standard", "global"], "Global is the cross-region load balancer's IP"),
        ], ""),
        k("bandwidth", "Internet data transfer out", "Networking", false, false, false, vec![
            req(p("gb", "GB out per month", "number", "0", "")),
            sel("routing", "Routing preference", "microsoft", &["microsoft", "internet"], "Microsoft global network is the default"),
        ], "First 100 GB a month are free. Tiered."),
        k("load-balancer", "Load balancer", "Networking", true, true, false, vec![
            sel("tier", "Tier", "standard", &["standard", "global"], "Global = cross-region load balancer"),
            p("rules", "Load-balancing and outbound rules", "number", "5", "First 5 are in the base price"),
            p("gbProcessed", "GB processed per month", "number", "0", ""),
        ], "Priced in the Global price region."),
        k("nat-gateway", "NAT gateway", "Networking", true, true, false, vec![
            sel("sku", "SKU", "standardv2", &["standard", "standardv2"], ""),
            p("gbProcessed", "GB processed per month", "number", "0", ""),
            sel("flowLogs", "StandardV2 flow logs", "no", &["no", "yes"], "$4 a month when enabled"),
        ], "StandardV2 costs the same as Standard (Learn: NAT Gateway FAQ)."),
        k("vpn-gateway", "VPN gateway", "Networking", true, true, false, vec![
            req(sel("sku", "SKU", "VpnGw1AZ", &["Basic", "VpnGw1", "VpnGw2", "VpnGw3", "VpnGw4", "VpnGw5", "VpnGw1AZ", "VpnGw2AZ", "VpnGw3AZ", "VpnGw4AZ", "VpnGw5AZ"], "AZ SKUs are zone-redundant")),
            p("s2sTunnels", "Site-to-site tunnels", "number", "0", "First 10 included"),
            p("p2sConnections", "Point-to-site connections", "number", "0", "First 128 included"),
        ], "Included tunnel and connection counts are from the Azure VPN Gateway pricing page."),
        k("bastion", "Azure Bastion", "Networking", true, true, false, vec![
            sel("sku", "SKU", "Standard", &["Basic", "Standard", "Premium"], "Developer SKU is free"),
            p("instances", "Instances (scale units)", "number", "2", "Minimum 2; Standard and Premium can scale"),
            p("gbOut", "GB out per month", "number", "0", "First 5 GB free"),
        ], ""),
        k("firewall", "Azure Firewall", "Networking", true, true, false, vec![
            sel("tier", "Tier", "Premium", &["Basic", "Standard", "Premium"], ""),
            p("gbProcessed", "GB processed per month", "number", "0", ""),
        ], "Deployment hours plus data processed. Prescaling capacity units are not included."),
        k("front-door", "Azure Front Door", "Networking", true, false, false, vec![
            sel("tier", "Tier", "Premium", &["Standard", "Premium"], "Premium includes WAF managed rules"),
            p("gbOut", "GB to clients per month", "number", "0", "North America and Europe zone"),
            p("gbToOrigin", "GB from the edge to origins per month", "number", "0", "Request and upload traffic sent on to your origins"),
            p("requests", "Requests per month", "number", "0", ""),
        ], "Priced in billing zone 1 (North America, Europe)."),
        k("private-endpoint", "Private endpoint", "Networking", true, true, false, vec![
            p("gbIn", "GB in per month", "number", "0", ""),
            p("gbOut", "GB out per month", "number", "0", ""),
        ], "Priced in the Global price region."),
        k("vnet-peering", "VNet peering traffic", "Networking", false, false, false, vec![
            sel("scope", "Scope", "intra-region", &["intra-region", "global"], ""),
            req(p("gb", "GB each way per month", "number", "0", "Charged on both egress and ingress")),
        ], ""),
        k("dns-zone", "DNS zones", "Networking", true, false, false, vec![
            sel("type", "Zone type", "public", &["public", "private"], ""),
            p("queriesMillions", "Queries per month (millions)", "number", "0", ""),
        ], "Quantity is the zone count. First 25 zones at the higher rate."),
        k("private-dns-resolver", "Private DNS Resolver", "Networking", false, false, false, vec![
            p("inbound", "Inbound endpoints", "number", "1", ""),
            p("outbound", "Outbound endpoints", "number", "1", ""),
            p("rulesets", "Forwarding rulesets", "number", "0", ""),
        ], ""),
        k("ddos-ip-protection", "DDoS IP Protection", "Security", true, true, false, vec![], "Quantity is the number of protected public IPs."),
        k("ddos-network-protection", "DDoS Network Protection", "Security", false, true, false, vec![], "One plan covers up to 100 public IPs."),
        k("sql-database", "Azure SQL Database (General Purpose)", "Data", true, true, false, vec![
            req(p("vcores", "vCores", "number", "2", "Gen5 provisioned compute")),
            sel("zoneRedundant", "Zone redundant", "no", &["no", "yes"], ""),
            p("storageGb", "Data storage (GB)", "number", "32", "Max data size; 30% more is billed for the log"),
            sel("license", "SQL license", "included", &["included", "hybrid-benefit"], "hybrid-benefit: Azure Hybrid Benefit, no license charge"),
            sel("backupRedundancy", "Backup storage redundancy", "RA-GRS", &["LRS", "ZRS", "RA-GRS", "RA-GZRS"], "RA-GRS (geo) is the default for new databases"),
            p("pitrBackupGb", "Point-in-time backup storage (GB)", "number", "0", "Total; an amount equal to the data size is free"),
            p("ltrBackupGb", "Long-term retention backups (GB)", "number", "0", ""),
        ], "Backup storage beyond the free amount is billed per GB."),
        k("storage-blob", "Blob storage", "Storage", true, false, false, vec![
            sel("accessTier", "Access tier", "Hot", &["Hot", "Cool"], ""),
            sel("redundancy", "Redundancy", "LRS", &["LRS", "ZRS", "GRS", "RA-GRS", "GZRS", "RA-GZRS"], ""),
            req(p("gb", "Data stored (GB)", "number", "0", "")),
            p("writeOps", "Write operations per month", "number", "0", ""),
            p("listOps", "List and create container operations per month", "number", "0", ""),
            p("readOps", "Read operations per month", "number", "0", ""),
            p("otherOps", "Other operations per month", "number", "0", ""),
            p("geoGb", "GB geo-replicated per month", "number", "0", "GRS, RA-GRS, GZRS and RA-GZRS: data written is copied to the paired region"),
        ], "Data stored is tiered. Data retrieval, index tags and early deletion are not included."),
        k("key-vault", "Key Vault", "Security", true, false, false, vec![
            sel("tier", "Tier", "Standard", &["Standard", "Premium"], ""),
            p("operations", "Operations per month", "number", "0", ""),
            p("hsmKeys", "HSM-protected RSA 2048 keys", "number", "0", "Premium only"),
        ], ""),
        k("log-analytics", "Log Analytics", "Monitoring", false, false, false, vec![
            req(p("gbPerMonth", "GB ingested per month", "number", "0", "First 5 GB free on pay-as-you-go")),
            sel("pricingTier", "Pricing tier", "Cheapest", &LA_TIERS, "Cheapest prices pay-as-you-go and every commitment tier and keeps the lowest, like the official calculator"),
            p("retentionDays", "Analytics retention (days)", "number", "31", "4 to 730; the first 31 days are included in ingestion"),
            sel("freeRetentionDays", "Free analytics retention (days)", "31", &["31", "90"], "90 on a Microsoft Sentinel workspace (Sentinel's own charges are not priced here)"),
            p("totalRetentionDays", "Total retention (days)", "number", "0", "Up to 4,383 (12 years); the days after analytics retention are long-term retention. 0 = same as analytics"),
            p("basicGbPerMonth", "Basic logs ingested per month (GB)", "number", "0", "Tables on the Basic plan"),
            p("auxiliaryGbPerMonth", "Auxiliary logs ingested per month (GB)", "number", "0", "Tables on the Auxiliary plan"),
            p("queryGbScanned", "Basic and Auxiliary data scanned by queries (GB a month)", "number", "0", "Queries on Basic and Auxiliary tables are billed per GB scanned"),
        ], "Analytics logs. Commitment tiers are GB per day; ingestion above the tier is billed at the tier's own per-GB rate. Retention is priced at steady state, once the retention period has filled."),
        k("defender-servers", "Microsoft Defender for Servers", "Security", true, true, false, vec![
            sel("plan", "Plan", "P2", &["P1", "P2"], ""),
        ], "Quantity is the number of protected servers (VMs, scale set instances, Arc machines)."),
        k("defender-plan", "Microsoft Defender for Cloud plan", "Security", true, true, false, vec![
            sel("plan", "Plan", "Storage", &DEFENDER_PLANS, ""),
            p("malwareGb", "Malware scanning per account (GB a month)", "number", "0", "Storage only: GB uploaded and scanned"),
            p("extraTransactionsM", "Transactions above the included amount (millions a month)", "number", "0", "Storage only: very busy accounts pay per million beyond the included amount"),
        ], "Quantity is what the plan bills: storage accounts, key vaults, subscriptions (Resource Manager), App Service instances, SQL or database servers, Cosmos DB 100 RU/s units, or container vCores. Azure portal billing; the Defender portal's workload-unit model (preview) is not priced."),
        k("backup-vm", "Azure Backup for VMs", "Storage", true, false, false, vec![
            req(p("sizeGb", "Protected size per VM (GB)", "number", "0", "Data on the VM's disks, not the disk size")),
            sel("redundancy", "Vault redundancy", "GRS", &["LRS", "ZRS", "GRS", "RA-GRS"], ""),
            req(p("storedGb", "Backup storage per VM (GB)", "number", "0", "Sum of the recovery points kept")),
        ], "Quantity is the VM count. Up to 50 GB is half a protected instance; then one per started 500 GB."),
        k("app-configuration", "App Configuration", "Integration", true, true, false, vec![
            sel("tier", "Tier", "Standard", &["Free", "Developer", "Standard", "Premium"], ""),
            p("replicas", "Extra replicas", "number", "0", "Premium includes one replica"),
            p("requestsPerDay", "Requests per day per store", "number", "0", "Developer includes 3,000, Standard 200,000, Premium 800,000"),
        ], "Quantity is the store count. Billed per day: hours / 24 days a month (the official calculator defaults to 30 days)."),
        k("email", "Email (Communication Services)", "Integration", false, false, false, vec![
            req(p("emails", "Emails sent per month", "number", "0", "")),
            p("mb", "MB transferred per month", "number", "0", "Message size times recipients"),
        ], "Priced in the Global price region."),
        k("trusted-signing", "Artifact Signing (Trusted Signing)", "Security", true, false, false, vec![
            sel("tier", "Tier", "Basic", &["Basic", "Premium"], ""),
            p("signatures", "Signatures per month per account", "number", "0", "Basic includes 5,000, Premium 100,000"),
        ], "Quantity is the account count. Priced in the Global price region."),
        k("custom", "Custom meter", "Other", true, false, false, vec![
            req(p("serviceName", "serviceName", "text", "", "Exact, case-sensitive")),
            p("priceRegion", "Price region (blank = resource region)", "text", "", "For example Global or Zone 1"),
            p("productName", "productName", "text", "", ""),
            p("skuName", "skuName", "text", "", ""),
            req(p("meterName", "meterName", "text", "", "")),
            req(p("usage", "Units per month", "number", "0", "In the meter's unit (hours, GB, count)")),
        ], "Any meter in the Retail Prices API, for services without a rule yet."),
        KindDef { id: "vnet", label: "Virtual network", category: "Structure", uses_quantity: false, uses_hours: false, uses_commitment: false, is_network: true, params: vec![
            p("addressSpace", "Address space", "text", "", "For the diagram only"),
        ], notes: "No charge of its own; peering traffic is priced separately." },
        k("note", "Note (no cost)", "Other", false, false, false, vec![], "A design item with no Azure charge, or one priced outside Azure."),
    ]
}

pub fn kind_def(id: &str) -> Option<KindDef> {
    catalog().into_iter().find(|k| k.id == id)
}

// ---------------------------------------------------------------------------------------------
// Expansion
// ---------------------------------------------------------------------------------------------

/// One cost line before pricing.
#[derive(Debug, Clone, PartialEq)]
pub struct LineSpec {
    pub label: String,
    pub meter: MeterSpec,
    /// Base units for one instance for the month (hours, GB, count).
    pub usage: Decimal,
    /// Units that cost nothing before the meter's own tiers (included rules, tunnels...).
    pub free_units: Decimal,
    /// Instances.
    pub multiplier: Decimal,
    pub commitment: Commitment,
    /// License delta: price(meter) minus price(minus), both pay-as-you-go.
    pub minus: Option<MeterSpec>,
    /// The unit the rule expects, checked against the row ("Hour", "GB", "Month", ...).
    pub expect_unit: Option<&'static str>,
    pub note: Option<String>,
    pub reference: Option<String>,
}

impl LineSpec {
    fn new(label: impl Into<String>, meter: MeterSpec, usage: Decimal, multiplier: Decimal) -> Self {
        LineSpec {
            label: label.into(),
            meter,
            usage,
            free_units: Decimal::ZERO,
            multiplier,
            commitment: Commitment::Payg,
            minus: None,
            expect_unit: None,
            note: None,
            reference: None,
        }
    }
    fn unit(mut self, u: &'static str) -> Self {
        self.expect_unit = Some(u);
        self
    }
    fn free(mut self, units: Decimal) -> Self {
        self.free_units = units;
        self
    }
    fn note(mut self, n: impl Into<String>) -> Self {
        self.note = Some(n.into());
        self
    }
    fn reference(mut self, url: &str) -> Self {
        self.reference = Some(url.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RuleError {
    Missing(String),
    Invalid(String),
    UnknownKind(String),
}

impl std::fmt::Display for RuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RuleError::Missing(k) => write!(f, "Needs input: {k}"),
            RuleError::Invalid(k) => write!(f, "Invalid value: {k}"),
            RuleError::UnknownKind(k) => write!(f, "No pricing rule for kind '{k}'"),
        }
    }
}

struct Params<'a> {
    r: &'a Resource,
    def: KindDef,
}

impl Params<'_> {
    fn raw(&self, key: &str) -> Option<String> {
        let v = self.r.params.get(key).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        v.or_else(|| {
            self.def.params.iter().find(|p| p.key == key).map(|p| p.default.to_string()).filter(|s| !s.is_empty())
        })
    }
    fn text(&self, key: &str) -> Result<String, RuleError> {
        self.raw(key).ok_or_else(|| RuleError::Missing(self.label(key)))
    }
    fn opt(&self, key: &str) -> Option<String> {
        self.raw(key)
    }
    fn num(&self, key: &str) -> Result<Decimal, RuleError> {
        let s = self.raw(key).unwrap_or_else(|| "0".into());
        let n = Decimal::from_str(s.replace(',', "").as_str()).map_err(|_| RuleError::Invalid(format!("{} = {s}", self.label(key))))?;
        if n < Decimal::ZERO {
            return Err(RuleError::Invalid(format!("{} is negative", self.label(key))));
        }
        Ok(n)
    }
    /// A required number that the user (or importer) must actually give.
    fn num_required(&self, key: &str) -> Result<Decimal, RuleError> {
        if self.r.params.get(key).map(|s| s.trim().is_empty()).unwrap_or(true) {
            return Err(RuleError::Missing(self.label(key)));
        }
        self.num(key)
    }
    fn yes(&self, key: &str) -> bool {
        matches!(self.raw(key).as_deref(), Some("yes" | "true" | "1"))
    }
    fn label(&self, key: &str) -> String {
        self.def.params.iter().find(|p| p.key == key).map(|p| p.label.to_string()).unwrap_or_else(|| key.to_string())
    }
}

fn dec(n: u32) -> Decimal {
    Decimal::from(n)
}

const GLOBAL: &str = "Global";
const ZONE1: &str = "Zone 1";
const LEARN_NAT_FAQ: &str =
    "https://learn.microsoft.com/azure/nat-gateway/faq#are-there-any-pricing-differences-between-standard-and-standardv2-nat-gateway";
const LEARN_BASTION_SCALE: &str = "https://learn.microsoft.com/azure/reliability/reliability-bastion";
const LEARN_VPN_SKUS: &str = "https://learn.microsoft.com/azure/vpn-gateway/about-gateway-skus";
const LEARN_SQL_BACKUP: &str = "https://learn.microsoft.com/azure/azure-sql/database/service-tiers-sql-database-vcore#backup-storage";
const LEARN_BACKUP_VM: &str = "https://learn.microsoft.com/azure/backup/backup-azure-vms-introduction#backup-costs";
const LEARN_APPCONFIG: &str = "https://learn.microsoft.com/azure/azure-app-configuration/faq#which-app-configuration-tier-should-i-use";
const LEARN_SIGNING: &str = "https://learn.microsoft.com/azure/artifact-signing/how-to-change-sku";
const LEARN_LA_COMMITMENT: &str = "https://learn.microsoft.com/azure/azure-monitor/logs/cost-logs#commitment-tiers";
const LEARN_LA_PLANS: &str = "https://learn.microsoft.com/azure/azure-monitor/logs/cost-logs#table-plans";
const LEARN_LA_RETENTION: &str = "https://learn.microsoft.com/azure/azure-monitor/logs/cost-logs#log-data-retention";
/// Log Analytics pricing tiers: commitment tiers are GB per day.
pub const DEFENDER_PLANS: [&str; 9] = ["Storage", "Key Vault", "Resource Manager", "App Service", "Azure SQL", "PostgreSQL", "MySQL", "Cosmos DB", "Containers"];
const LEARN_DEFENDER_BILLING: &str = "https://learn.microsoft.com/azure/defender-for-cloud/defender-portal/plan-management-changes-defender-portal#security-plan-changes";
const LEARN_DEFENDER_STORAGE: &str = "https://learn.microsoft.com/azure/defender-for-cloud/defender-for-storage-introduction#pricing-and-cost-controls";
pub const LA_TIERS: [&str; 13] = ["Cheapest", "Pay-as-you-go", "100", "200", "300", "400", "500", "1000", "2000", "5000", "10000", "25000", "50000"];
const LEARN_FIREWALL_PRESCALE: &str = "https://learn.microsoft.com/azure/firewall/prescaling";

/// Expand a resource into the meters it bills.
pub fn expand(r: &Resource) -> Result<Vec<LineSpec>, RuleError> {
    let def = kind_def(&r.kind).ok_or_else(|| RuleError::UnknownKind(r.kind.clone()))?;
    let p = Params { r, def };
    let qty = dec(r.quantity);
    let hours = r.hours;
    let region = r.region.as_str();
    if region.is_empty() && !matches!(r.kind.as_str(), "note" | "vnet" | "front-door" | "dns-zone" | "private-dns-resolver" | "email" | "trusted-signing" | "custom") {
        return Err(RuleError::Missing("Region".into()));
    }

    let lines = match r.kind.as_str() {
        "note" | "vnet" => vec![],
        "vm" | "vmss" => vm_lines(&p, region, qty, hours)?,
        "managed-disk" => {
            let (tier, red) = (p.text("tier")?, p.text("redundancy")?);
            let mut v = vec![disk_line(&tier, &red, region, qty)?];
            let tx = p.num("transactions")?;
            if tx > Decimal::ZERO {
                if tier.starts_with('P') {
                    return Err(RuleError::Invalid("Premium SSD disks are not billed per transaction: leave transactions at 0".into()));
                }
                let sku = format!("{tier} {red}");
                let product = if tier.starts_with('E') { "Standard SSD Managed Disks" } else { "Standard HDD Managed Disks" };
                v.push(LineSpec::new("Disk transactions", MeterSpec::new("Storage", region).product(product).sku(&sku).meter(&format!("{sku} Disk Operations")), tx, qty));
            }
            v
        }
        "public-ip" => {
            let meter = if p.text("sku")? == "global" { "Global IPv4 Static Public IP" } else { "Standard IPv4 Static Public IP" };
            vec![LineSpec::new(
                "Public IP address",
                MeterSpec::new("Virtual Network", region).product("IP Addresses").meter(meter),
                hours,
                qty,
            )
            .unit("Hour")]
        }
        "bandwidth" => {
            let product = if p.text("routing")? == "internet" { "Bandwidth - Routing Preference: Internet" } else { "Rtn Preference: MGN" };
            vec![LineSpec::new(
                "Data transfer out to the internet",
                MeterSpec::new("Bandwidth", region).product(product).meter("Standard Data Transfer Out"),
                p.num_required("gb")?,
                Decimal::ONE,
            )
            .unit("GB")
            .note("Tiered; the first 100 GB a month are free.")]
        }
        "load-balancer" => {
            let t = if p.text("tier")? == "global" { "Global" } else { "Standard" };
            let lb = |m: String| MeterSpec::new("Load Balancer", GLOBAL).product("Load Balancer").sku(t).meter(&m);
            let rules = p.num("rules")?;
            let extra = (rules - dec(5)).max(Decimal::ZERO);
            let mut v = vec![LineSpec::new(format!("{t} load balancer (first 5 rules)"), lb(format!("{t} Included LB Rules and Outbound Rules")), hours, qty).unit("Hour")];
            if extra > Decimal::ZERO {
                v.push(LineSpec::new(format!("{extra} additional rules"), lb(format!("{t} Overage LB Rules and Outbound Rules")), extra * hours, qty).unit("Hour"));
            }
            let gb = p.num("gbProcessed")?;
            if gb > Decimal::ZERO {
                v.push(LineSpec::new("Data processed", lb(format!("{t} Data Processed")), gb, qty).unit("GB"));
            }
            v
        }
        "nat-gateway" => {
            let nat = |m: &str| MeterSpec::new("NAT Gateway", GLOBAL).product("NAT Gateway").sku("Standard").meter(m);
            let mut v = vec![LineSpec::new("NAT gateway", nat("Standard Gateway"), hours, qty)
                .unit("Hour")
                .note("StandardV2 costs the same as Standard.")
                .reference(LEARN_NAT_FAQ)];
            let gb = p.num("gbProcessed")?;
            if gb > Decimal::ZERO {
                v.push(LineSpec::new("Data processed", nat("Standard Data Processed"), gb, qty).unit("GB"));
            }
            if p.text("sku")? == "standardv2" && p.yes("flowLogs") {
                v.push(LineSpec::new(
                    "Flow logs",
                    MeterSpec::new("NAT Gateway", GLOBAL).product("NAT Gateway").sku("StandardV2").meter("StandardV2 Log Enabled"),
                    Decimal::ONE,
                    qty,
                ));
            }
            v
        }
        "vpn-gateway" => {
            let sku = p.text("sku")?;
            let vpn = |m: &str| MeterSpec::new("VPN Gateway", region).product("VPN Gateway").sku(&sku).meter(m);
            let mut v = vec![LineSpec::new(format!("VPN gateway {sku}"), vpn(&sku.replace("Basic", "Basic Gateway")), hours, qty).unit("Hour").reference(LEARN_VPN_SKUS)];
            let s2s = p.num("s2sTunnels")?;
            if s2s > dec(10) {
                v.push(
                    LineSpec::new("Site-to-site tunnels beyond 10", vpn("S2S Connection"), s2s * hours, qty)
                        .free(dec(10) * hours)
                        .unit("Hour")
                        .note("10 tunnels included (Azure VPN Gateway pricing page)."),
                );
            }
            let p2s = p.num("p2sConnections")?;
            if p2s > dec(128) {
                v.push(
                    LineSpec::new("Point-to-site connections beyond 128", vpn("P2S Connection"), p2s * hours, qty)
                        .free(dec(128) * hours)
                        .unit("Hour")
                        .note("128 connections included (Azure VPN Gateway pricing page)."),
                );
            }
            v
        }
        "bastion" => {
            let sku = p.text("sku")?;
            let b = |m: String| MeterSpec::new("Azure Bastion", region).product("Azure Bastion").sku(&sku).meter(&m);
            let mut v = vec![LineSpec::new(format!("Bastion {sku} (2 instances)"), b(format!("{sku} Gateway")), hours, qty)
                .unit("Hour")
                .reference(LEARN_BASTION_SCALE)];
            let instances = p.num("instances")?;
            if sku != "Basic" && instances > dec(2) {
                v.push(LineSpec::new(format!("{} additional instances", instances - dec(2)), b(format!("{sku} Additional Gateway")), (instances - dec(2)) * hours, qty).unit("Hour"));
            }
            let gb = p.num("gbOut")?;
            if gb > Decimal::ZERO {
                v.push(LineSpec::new("Data transfer out", b(format!("{sku} Data Transfer Out")), gb, qty).unit("GB").note("First 5 GB free."));
            }
            v
        }
        "firewall" => {
            let t = p.text("tier")?;
            let fw = |m: String| MeterSpec::new("Azure Firewall", region).product("Azure Firewall").sku(&t).meter(&m);
            let mut v = vec![LineSpec::new(format!("Firewall {t} deployment"), fw(format!("{t} Deployment")), hours, qty)
                .unit("Hour")
                .reference(LEARN_FIREWALL_PRESCALE)];
            let gb = p.num("gbProcessed")?;
            if gb > Decimal::ZERO {
                v.push(LineSpec::new("Data processed", fw(format!("{t} Data Processed")), gb, qty).unit("GB"));
            }
            v
        }
        "front-door" => {
            let t = p.text("tier")?;
            let fd = |m: String| MeterSpec::new("Azure Front Door Service", ZONE1).product("Azure Front Door").sku(&t).meter(&m);
            let mut v = vec![LineSpec::new(format!("Front Door {t} base fee"), fd(format!("{t} Base Fees")), Decimal::ONE, qty).unit("Month")];
            let gb = p.num("gbOut")?;
            if gb > Decimal::ZERO {
                v.push(LineSpec::new("Data transfer to clients", fd(format!("{t} Data Transfer Out")), gb, Decimal::ONE).unit("GB"));
            }
            let to_origin = p.num("gbToOrigin")?;
            if to_origin > Decimal::ZERO {
                v.push(LineSpec::new("Data transfer to origins", fd(format!("{t} Data Transfer In")), to_origin, Decimal::ONE).unit("GB"));
            }
            let req = p.num("requests")?;
            if req > Decimal::ZERO {
                v.push(LineSpec::new("Requests", fd(format!("{t} Requests")), req, Decimal::ONE));
            }
            v
        }
        "private-endpoint" => {
            let pl = |m: &str| MeterSpec::new("Virtual Network", GLOBAL).product("Virtual Network Private Link").sku("Standard").meter(m);
            let mut v = vec![LineSpec::new("Private endpoint", pl("Standard Private Endpoint"), hours, qty).unit("Hour")];
            let gi = p.num("gbIn")?;
            if gi > Decimal::ZERO {
                v.push(LineSpec::new("Data processed in", pl("Standard Data Processed - Ingress"), gi * qty, Decimal::ONE).unit("GB"));
            }
            let go = p.num("gbOut")?;
            if go > Decimal::ZERO {
                v.push(LineSpec::new("Data processed out", pl("Standard Data Processed - Egress"), go * qty, Decimal::ONE).unit("GB"));
            }
            v
        }
        "vnet-peering" => {
            let gb = p.num_required("gb")?;
            if p.text("scope")? == "global" {
                let g = |m: &str| MeterSpec::new("Virtual Network", region).product("Global Virtual Network Peering").sku("Inter-Region").meter(m);
                vec![
                    LineSpec::new("Global peering egress", g("Inter-Region Egress"), gb, Decimal::ONE).unit("GB"),
                    LineSpec::new("Global peering ingress", g("Inter-Region Ingress"), gb, Decimal::ONE).unit("GB"),
                ]
            } else {
                let g = |m: &str| MeterSpec::new("Virtual Network", GLOBAL).product("Virtual Network Peering").sku("Intra-Region").meter(m);
                vec![
                    LineSpec::new("Peering egress", g("Intra-Region Egress"), gb, Decimal::ONE).unit("GB"),
                    LineSpec::new("Peering ingress", g("Intra-Region Ingress"), gb, Decimal::ONE).unit("GB"),
                ]
            }
        }
        "dns-zone" => {
            let (product_sku, label) = if p.text("type")? == "private" { ("Private", "Private") } else { ("Public", "Public") };
            let d = |m: String| MeterSpec::new("Azure DNS", ZONE1).product("Azure DNS").sku(product_sku).meter(&m);
            let mut v = vec![LineSpec::new(format!("{label} DNS zones"), d(format!("{label} Zone")), qty, Decimal::ONE)];
            let q = p.num("queriesMillions")?;
            if q > Decimal::ZERO {
                v.push(LineSpec::new("DNS queries", d(format!("{label} Queries")), q * dec(1_000_000), Decimal::ONE));
            }
            v
        }
        "private-dns-resolver" => {
            let d = |m: &str| MeterSpec::new("Azure DNS", ZONE1).product("Azure DNS").sku("Private Resolver").meter(m);
            let mut v = vec![];
            for (key, meter, label) in [
                ("inbound", "Private Resolver Inbound Endpoint", "Inbound endpoints"),
                ("outbound", "Private Resolver Outbound Endpoint", "Outbound endpoints"),
                ("rulesets", "Private Resolver DNS Forwarding Ruleset", "Forwarding rulesets"),
            ] {
                let n = p.num(key)?;
                if n > Decimal::ZERO {
                    v.push(LineSpec::new(label, d(meter), n, Decimal::ONE));
                }
            }
            v
        }
        "ddos-ip-protection" => vec![LineSpec::new(
            "DDoS IP Protection",
            MeterSpec::new("Azure DDOS Protection", region).product("Azure DDOS Protection").sku("Azure DDoS Protection IP Protection").meter("IP Protection Resource"),
            hours,
            qty,
        )
        .unit("Hour")],
        "ddos-network-protection" => vec![LineSpec::new(
            "DDoS Network Protection plan",
            MeterSpec::new("Azure DDOS Protection", region).product("Azure DDOS Protection").sku("Network Protection").meter("Network Protection Plan"),
            hours,
            Decimal::ONE,
        )
        .unit("Hour")],
        "sql-database" => {
            let vcores = p.num_required("vcores")?;
            let n = vcores.normalize().to_string();
            let compute = "SQL Database Single/Elastic Pool General Purpose - Compute Gen5";
            let storage = "SQL Database Single/Elastic Pool General Purpose - Storage";
            let zr = p.yes("zoneRedundant");
            let mut v = vec![LineSpec::new(
                format!("General Purpose compute, {n} vCores"),
                MeterSpec::new("SQL Database", region).product(compute).sku(&format!("{n} vCore")).meter("vCore"),
                hours,
                qty,
            )
            .unit("Hour")];
            if zr {
                v.push(LineSpec::new(
                    "Zone redundancy",
                    MeterSpec::new("SQL Database", region).product(compute).sku(&format!("{n} vCore Zone Redundancy")).meter("Zone Redundancy vCore"),
                    hours,
                    qty,
                )
                .unit("Hour"));
            }
            let gb = p.num("storageGb")?;
            if gb > Decimal::ZERO {
                let (sku, meter) = if zr {
                    ("General Purpose Zone Redundancy", "General Purpose Zone Redundancy Data Stored")
                } else {
                    ("General Purpose", "General Purpose Data Stored")
                };
                let meter_spec = MeterSpec::new("SQL Database", region).product(storage).sku(sku).meter(meter);
                v.push(LineSpec::new(format!("Data storage, {gb} GB"), meter_spec.clone(), gb, qty).unit("GB/Month"));
                // Learn: an extra 30% of the configured max data size is billed for the log file.
                let log = (gb * Decimal::new(3, 1)).normalize();
                v.push(
                    LineSpec::new(format!("Log storage, {log} GB (30% of data)"), meter_spec, log, qty)
                        .unit("GB/Month")
                        .reference("https://learn.microsoft.com/azure/azure-sql/database/service-tiers-sql-database-vcore#data-and-log-storage"),
                );
            }
            if p.raw("license").as_deref() != Some("hybrid-benefit") {
                // The license is priced once for all regions, under armRegionName "Global", per vCore.
                v.push(
                    LineSpec::new(
                        format!("SQL license, {n} vCores"),
                        MeterSpec::new("SQL Database", "Global").product("SQL Database Single/Elastic Pool General Purpose - SQL License").sku("vCore").meter("vCore"),
                        hours,
                        qty * vcores,
                    )
                    .unit("Hour")
                    .note("Use Azure Hybrid Benefit to remove this line if licenses are brought."),
                );
            }
            let red = p.text("backupRedundancy")?;
            if !matches!(red.as_str(), "LRS" | "ZRS" | "RA-GRS" | "RA-GZRS") {
                return Err(RuleError::Invalid(format!("backup storage redundancy {red}")));
            }
            // Learn: a backup amount equal to the maximum data size is free; only the excess is billed.
            let pitr = (p.num("pitrBackupGb")? - gb).max(Decimal::ZERO);
            if pitr > Decimal::ZERO {
                v.push(
                    LineSpec::new(
                        format!("Point-in-time backup storage beyond the free {gb} GB ({red})"),
                        MeterSpec::new("SQL Database", region).product("SQL Database Single/Elastic Pool PITR Backup Storage").sku(&format!("Backup {red}")).meter(&format!("{red} Data Stored")),
                        pitr,
                        qty,
                    )
                    .unit("GB/Month")
                    .reference(LEARN_SQL_BACKUP),
                );
            }
            let ltr = p.num("ltrBackupGb")?;
            if ltr > Decimal::ZERO {
                v.push(
                    LineSpec::new(
                        format!("Long-term retention backups ({red})"),
                        MeterSpec::new("SQL Database", region).product("SQL Database - LTR Backup Storage").sku(&format!("Backup {red}")).meter(&format!("Backup {red} Data Stored")),
                        ltr,
                        qty,
                    )
                    .unit("GB/Month"),
                );
            }
            v
        }
        "storage-blob" => {
            let tier = p.text("accessTier")?;
            let red = p.text("redundancy")?;
            let sku = format!("{tier} {red}");
            let b = |m: String| MeterSpec::new("Storage", region).product("General Block Blob v2").sku(&sku).meter(&m);
            let gb = p.num_required("gb")?;
            let mut v = vec![LineSpec::new(format!("{sku} data stored"), b(format!("{sku} Data Stored")), gb, qty).unit("GB/Month").note("Tiered by volume.")];
            // Operation meter names differ by tier and redundancy ("Hot Read Operations", "Hot ZRS Read
            // Operations", "GZRS List and Create Container Operations"), so match within the SKU.
            let ops = |m: &str| MeterSpec::new("Storage", region).product("General Block Blob v2").sku(&sku).meter_contains(m);
            for (key, label, m) in [
                ("writeOps", "Write operations", "Write Operations"),
                ("listOps", "List and create container operations", "List and Create Container Operations"),
                ("readOps", "Read operations", "Read Operations"),
                ("otherOps", "Other operations", "Other Operations"),
            ] {
                let n = p.num(key)?;
                if n > Decimal::ZERO {
                    v.push(LineSpec::new(label, ops(m), n, qty));
                }
            }
            let geo = p.num("geoGb")?;
            if geo > Decimal::ZERO {
                if !red.contains("GRS") && !red.contains("GZRS") {
                    return Err(RuleError::Invalid(format!("{red} does not replicate to another region: leave geo-replicated GB at 0")));
                }
                let g = MeterSpec::new("Storage", region).product("Storage - Bandwidth").sku("Geo-Replication v2").meter("Geo-Replication v2 Data Transfer");
                v.push(LineSpec::new("Geo-replication data transfer", g, geo, qty).unit("GB"));
            }
            v
        }
        "key-vault" => {
            let t = p.text("tier")?;
            let kv = |m: &str| MeterSpec::new("Key Vault", region).product("Key Vault").sku(&t).meter(m);
            let mut v = vec![];
            let ops = p.num("operations")?;
            if ops > Decimal::ZERO {
                v.push(LineSpec::new("Operations", kv("Operations"), ops, qty));
            }
            let keys = p.num("hsmKeys")?;
            if keys > Decimal::ZERO {
                if t != "Premium" {
                    return Err(RuleError::Invalid("HSM-protected keys need the Premium tier".into()));
                }
                v.push(LineSpec::new("HSM-protected RSA 2048 keys", kv("Premium HSM-protected RSA 2048-bit key"), keys, qty));
            }
            if v.is_empty() {
                v.push(LineSpec::new("Operations (none entered)", kv("Operations"), Decimal::ZERO, qty));
            }
            v
        }
        "log-analytics" => {
            let gb = p.num_required("gbPerMonth")?;
            let mut v = match p.text("pricingTier")?.as_str() {
                "Cheapest" | "Pay-as-you-go" | "" => vec![la_payg(region, gb)],
                t => vec![la_commitment(region, gb, t)?],
            };
            v.extend(la_retention(&p, region, gb)?);
            v.extend(la_other_plans(&p, region)?);
            v
        }
        "defender-servers" => {
            let plan = p.text("plan")?;
            if !matches!(plan.as_str(), "P1" | "P2") {
                return Err(RuleError::Invalid(format!("Defender for Servers plan {plan}")));
            }
            vec![LineSpec::new(
                format!("Defender for Servers Plan {plan}"),
                MeterSpec::new("Microsoft Defender for Cloud", region).product("Microsoft Defender for Servers").sku(&format!("Standard {plan}")).meter(&format!("Standard {plan} Node")),
                hours,
                qty,
            )
            .unit("Hour")]
        }
        "defender-plan" => {
            let plan = p.text("plan")?;
            let df = |product: &str, sku: &str, meter: &str| MeterSpec::new("Microsoft Defender for Cloud", region).product(&format!("Microsoft Defender for {product}")).sku(sku).meter(meter);
            let hourly = |label: &str, m: MeterSpec, unit: &str| LineSpec::new(label.to_string(), m, hours, qty).unit("Hour").note(format!("Per {unit}.")).reference(LEARN_DEFENDER_BILLING);
            let monthly = |label: &str, m: MeterSpec, unit: &str| LineSpec::new(label.to_string(), m, Decimal::ONE, qty).unit("Month").note(format!("Per {unit} a month.")).reference(LEARN_DEFENDER_BILLING);
            let storage_only = p.num("malwareGb")? > Decimal::ZERO || p.num("extraTransactionsM")? > Decimal::ZERO;
            if storage_only && plan != "Storage" {
                return Err(RuleError::Invalid(format!("malware scanning and transactions apply to Defender for Storage, not {plan}")));
            }
            match plan.as_str() {
                "Storage" => {
                    let mut v = vec![hourly("Defender for Storage", df("Storage", "Standard", "Standard Node"), "storage account").reference(LEARN_DEFENDER_STORAGE)];
                    let gb = p.num("malwareGb")?;
                    if gb > Decimal::ZERO {
                        v.push(LineSpec::new("Malware scanning", df("Storage", "Malware Scanning", "Malware Scanning Data Ingested"), gb, qty).unit("GB").note("Per GB scanned, per account (default cap 10,000 GB a month).").reference(LEARN_DEFENDER_STORAGE));
                    }
                    let tx = p.num("extraTransactionsM")?;
                    if tx > Decimal::ZERO {
                        v.push(LineSpec::new("Transactions above the included amount", df("Storage", "Standard", "Standard Transactions"), tx * dec(1_000_000), qty).reference(LEARN_DEFENDER_STORAGE));
                    }
                    v
                }
                "Key Vault" => vec![hourly("Defender for Key Vault", df("Key Vault", "Per node Std", "Per node Std Node"), "key vault")],
                "Resource Manager" => vec![hourly("Defender for Resource Manager", df("Resource Manager", "Per node Std", "Per node Std Node"), "subscription")],
                "App Service" => vec![hourly("Defender for App Service", df("App Service", "Standard", "Standard Node"), "App Service instance")],
                "Azure SQL" => vec![monthly("Defender for Azure SQL", df("SQL", "Standard", "Standard Node"), "logical server")],
                "PostgreSQL" | "MySQL" => vec![monthly(&format!("Defender for {plan}"), df(&plan, "Standard", "Standard Node"), "server")],
                "Cosmos DB" => vec![hourly("Defender for Azure Cosmos DB", df("Azure Cosmos DB", "Standard", "Standard 100 RU/s"), "100 RU/s provisioned")],
                "Containers" => vec![hourly("Defender for Containers", df("Containers", "Standard vCore", "Standard vCore vCore Pack"), "vCore of the protected clusters")],
                other => return Err(RuleError::Invalid(format!("Defender plan {other}"))),
            }
        }
        "backup-vm" => {
            let size = p.num_required("sizeGb")?;
            let red = p.text("redundancy")?;
            if !matches!(red.as_str(), "LRS" | "ZRS" | "GRS" | "RA-GRS") {
                return Err(RuleError::Invalid(format!("backup redundancy {red}")));
            }
            // Official calculator, 2026-12-04: up to 50 GB is half an instance ($5), then one
            // instance per started 500 GB (600 GB = 2 instances).
            let units = if size <= dec(50) { Decimal::new(5, 1) } else { (size / dec(500)).ceil() };
            let bk = |sku: &str, m: String| MeterSpec::new("Backup", region).product("Backup").sku(sku).meter(&m);
            vec![
                LineSpec::new(format!("Protected instances ({units} per VM)"), bk("Azure VM", "Azure VM Protected Instance".into()), units, qty)
                    .unit("Month")
                    .note("Up to 50 GB is half an instance; then one per started 500 GB of protected data.")
                    .reference(LEARN_BACKUP_VM),
                LineSpec::new(format!("Backup storage ({red})"), bk("Standard", format!("Standard {red} Data Stored")), p.num_required("storedGb")?, qty).unit("GB/Month"),
            ]
        }
        "app-configuration" => {
            let t = p.text("tier")?;
            let included = match t.as_str() {
                "Free" => return Ok(vec![]),
                "Developer" => dec(3_000),
                "Standard" => dec(200_000),
                "Premium" => dec(800_000),
                other => return Err(RuleError::Invalid(format!("App Configuration tier {other}"))),
            };
            let days = hours / dec(24);
            let ac = |m: String| MeterSpec::new("App Configuration", region).product("App Configuration").sku(&t).meter(&m);
            let mut v = vec![LineSpec::new(format!("{t} store"), ac(format!("{t} Instance")), days, qty).unit("Day").reference(LEARN_APPCONFIG)];
            let replicas = p.num("replicas")?;
            if replicas > Decimal::ZERO {
                v.push(LineSpec::new(format!("{replicas} extra replica(s)"), ac(format!("{t} Replica Instance")), days * replicas, qty).unit("Day"));
            }
            let extra = (p.num("requestsPerDay")? - included).max(Decimal::ZERO);
            if extra > Decimal::ZERO {
                v.push(LineSpec::new(format!("Requests beyond {included} a day"), ac(format!("{t} Overage Operations")), extra * days, qty).reference(LEARN_APPCONFIG));
            }
            v
        }
        "email" => {
            let em = |m: &str| MeterSpec::new("Email", GLOBAL).product("Email").sku("Basic").meter(m);
            let mut v = vec![LineSpec::new("Emails sent", em("Basic Sent Email"), p.num_required("emails")?, Decimal::ONE)];
            let mb = p.num("mb")?;
            if mb > Decimal::ZERO {
                v.push(LineSpec::new("Data transferred", em("Basic Data Transferred"), mb, Decimal::ONE).unit("MB"));
            }
            v
        }
        "trusted-signing" => {
            let t = p.text("tier")?;
            let included = match t.as_str() {
                "Basic" => dec(5_000),
                "Premium" => dec(100_000),
                other => return Err(RuleError::Invalid(format!("Artifact Signing tier {other}"))),
            };
            let ts = |sku: &str, m: String| MeterSpec::new("Trusted Signing", GLOBAL).product("Trusted Signing").sku(sku).meter(&m);
            let mut v = vec![LineSpec::new(format!("{t} account ({included} signatures included)"), ts(&t, format!("{t} Account")), Decimal::ONE, qty).unit("Month").reference(LEARN_SIGNING)];
            let extra = (p.num("signatures")? - included).max(Decimal::ZERO);
            if extra > Decimal::ZERO {
                v.push(LineSpec::new(format!("Signatures beyond {included}"), ts("Signature Overage", "Signature Overage".into()), extra, qty).reference(LEARN_SIGNING));
            }
            v
        }
        "custom" => {
            let svc = p.text("serviceName")?;
            let preg = p.opt("priceRegion").unwrap_or_else(|| region.to_string());
            let mut m = MeterSpec::new(&svc, &preg).meter(&p.text("meterName")?);
            if let Some(v) = p.opt("productName") {
                m = m.product(&v);
            }
            if let Some(v) = p.opt("skuName") {
                m = m.sku(&v);
            }
            vec![LineSpec::new(r.name.clone(), m, p.num_required("usage")?, qty)]
        }
        other => return Err(RuleError::UnknownKind(other.to_string())),
    };
    Ok(lines)
}

fn vm_lines(p: &Params, region: &str, qty: Decimal, hours: Decimal) -> Result<Vec<LineSpec>, RuleError> {
    let sku = p.text("sku")?;
    let lower_sku = sku.to_ascii_lowercase();
    if !lower_sku.starts_with("standard_") && !lower_sku.starts_with("basic_") {
        return Err(RuleError::Invalid(format!("VM size should look like Standard_D2s_v5, got {sku}")));
    }
    let windows = p.text("os")?.eq_ignore_ascii_case("windows");
    let c = Commitment::parse(&p.r.commitment);
    let base = MeterSpec::new("Virtual Machines", region).arm_sku(&sku);
    let os = if windows { "Windows" } else { "Linux" };
    let mut v = vec![];
    if c.is_reservation() {
        let term = c.term().unwrap_or("1 Year");
        let mut l = LineSpec::new(format!("{sku} compute, reserved {term}"), base.clone().reservation(term), hours, qty);
        l.commitment = c;
        v.push(l.note("Reservation price is for the whole term; shown per month."));
    } else {
        let mut l = LineSpec::new(
            format!("{sku} {os} compute"),
            base.clone().windows(windows && !c.is_savings_plan()),
            hours,
            qty,
        )
        .unit("Hour");
        l.commitment = c;
        v.push(l);
    }
    if windows && c != Commitment::Payg {
        // Reservations and savings plans cover compute only; the Windows license stays pay-as-you-go.
        let mut l = LineSpec::new("Windows license", base.clone().windows(true), hours, qty)
            .unit("Hour")
            .note("Windows price minus Linux price, pay-as-you-go.");
        l.minus = Some(base.windows(false));
        v.push(l);
    }
    if let Some(tier) = p.opt("osDisk") {
        let red = p.text("osDiskRedundancy")?;
        let mut d = disk_line(&tier, &red, region, qty)?;
        d.label = format!("OS disk {tier} {red}");
        v.push(d);
    }
    Ok(v)
}

fn la_payg(region: &str, gb: Decimal) -> LineSpec {
    LineSpec::new(
        "Analytics logs ingestion (pay-as-you-go)",
        MeterSpec::new("Log Analytics", region).product("Log Analytics").sku("Analytics Logs").meter("Analytics Logs Data Ingestion"),
        gb,
        Decimal::ONE,
    )
    .unit("GB")
    .note("First 5 GB a month free per billing account.")
}

/// Basic and Auxiliary table plans: ingestion per GB, and queries per GB scanned (Learn: cost-logs#table-plans).
/// They stay the same whichever Analytics pricing tier is cheapest. Their retention beyond the included
/// period is not priced here.
fn la_other_plans(p: &Params, region: &str) -> Result<Vec<LineSpec>, RuleError> {
    let am = |sku: &str, meter: &str| MeterSpec::new("Azure Monitor", region).product("Azure Monitor").sku(sku).meter(meter);
    let mut v = vec![];
    for (key, label, sku) in [("basicGbPerMonth", "Basic logs ingestion", "Basic Logs"), ("auxiliaryGbPerMonth", "Auxiliary logs ingestion", "Auxiliary Logs")] {
        let gb = p.num(key)?;
        if gb > Decimal::ZERO {
            v.push(LineSpec::new(label, am(sku, &format!("{sku} Data Ingestion")), gb, Decimal::ONE).unit("GB").reference(LEARN_LA_PLANS));
        }
    }
    let scanned = p.num("queryGbScanned")?;
    if scanned > Decimal::ZERO {
        v.push(LineSpec::new("Basic and Auxiliary queries (GB scanned)", am("Search Queries", "Search Queries Scanned"), scanned, Decimal::ONE).unit("GB").reference(LEARN_LA_PLANS));
    }
    Ok(v)
}

/// Retention charges at steady state (Learn: cost-logs#log-data-retention). Data arrives evenly at
/// `gb` a month; analytics retention beyond the free days (31, or 90 with Sentinel) is billed per GB
/// stored a month, and so is long-term retention (total minus analytics days) at its lower rate.
/// The first months cost less while the retention fills; the estimate shows the full month.
fn la_retention(p: &Params, region: &str, gb: Decimal) -> Result<Vec<LineSpec>, RuleError> {
    let analytics = match p.num("retentionDays")? {
        d if d.is_zero() => dec(31),
        d => d,
    };
    if analytics < dec(4) || analytics > dec(730) || !analytics.fract().is_zero() {
        return Err(RuleError::Invalid(format!("analytics retention of {analytics} days (4 to 730)")));
    }
    let free = match p.text("freeRetentionDays")?.as_str() {
        "31" | "" => dec(31),
        "90" => dec(90),
        other => return Err(RuleError::Invalid(format!("free retention of {other} days (31 or 90)"))),
    };
    let total = match p.num("totalRetentionDays")? {
        d if d.is_zero() => analytics,
        d => d,
    };
    if total < analytics || total > dec(4383) || !total.fract().is_zero() {
        return Err(RuleError::Invalid(format!("total retention of {total} days ({analytics} to 4,383)")));
    }
    let daily = gb * dec(24) / dec(crate::HOURS_PER_MONTH);
    let steady = "Steady state: the first months cost less while the retention fills.";
    let mut v = vec![];
    let extra = (analytics - free).max(Decimal::ZERO);
    if extra > Decimal::ZERO {
        v.push(
            LineSpec::new(
                format!("Analytics retention: {extra} days beyond the free {free}"),
                MeterSpec::new("Log Analytics", region).product("Log Analytics").sku("Analytics Logs").meter("Analytics Logs Data Retention"),
                daily * extra,
                Decimal::ONE,
            )
            .unit("GB/Month")
            .note(format!("{} GB a day kept {extra} more days. {steady}", daily.round_dp(2)))
            .reference(LEARN_LA_RETENTION),
        );
    }
    let long = total - analytics;
    if long > Decimal::ZERO {
        v.push(
            LineSpec::new(
                format!("Long-term retention: {long} days"),
                MeterSpec::new("Azure Monitor", region).product("Azure Monitor").sku("Data Archive").meter("Data Archive"),
                daily * long,
                Decimal::ONE,
            )
            .unit("GB/Month")
            .note(format!("{} GB a day kept {long} days after analytics retention. {steady}", daily.round_dp(2)))
            .reference(LEARN_LA_RETENTION),
        );
    }
    Ok(v)
}

/// A commitment tier of `tier` GB per day, billed daily; a day above the tier is billed as extra
/// units of the same meter (300 GB on the 200 GB tier = 1.5 units). Assumes the month's GB arrive
/// evenly: units = max(days, GB / tier).
fn la_commitment(region: &str, gb: Decimal, tier: &str) -> Result<LineSpec, RuleError> {
    let n = Decimal::from_str_exact(tier).map_err(|_| RuleError::Invalid(format!("Log Analytics pricing tier {tier}")))?;
    if !LA_TIERS[2..].contains(&tier) {
        return Err(RuleError::Invalid(format!("Log Analytics pricing tier {tier}")));
    }
    let days = dec(crate::HOURS_PER_MONTH) / dec(24);
    let units = days.max(gb / n);
    let sku = format!("{tier} GB Commitment Tier");
    Ok(LineSpec::new(
        format!("Analytics logs, {tier} GB/day commitment tier"),
        MeterSpec::new("Azure Monitor", region).product("Azure Monitor").sku(&sku).meter(&format!("{sku} Capacity Reservation")),
        units,
        Decimal::ONE,
    )
    .unit("Day")
    .note(format!("{} days, plus ingestion above {tier} GB a day at the tier's per-GB rate.", days.round_dp(2)))
    .reference(LEARN_LA_COMMITMENT))
}

/// Pricing options the engine compares, keeping the cheapest that prices without errors
/// (the official calculator does this for Log Analytics). None: the resource has one way to price.
pub fn alternatives(r: &Resource) -> Result<Option<Vec<Vec<LineSpec>>>, RuleError> {
    if r.kind != "log-analytics" {
        return Ok(None);
    }
    if r.region.trim().is_empty() {
        return Err(RuleError::Missing("Region".into()));
    }
    let def = kind_def(&r.kind).ok_or_else(|| RuleError::UnknownKind(r.kind.clone()))?;
    let p = Params { r, def };
    if !matches!(p.text("pricingTier")?.as_str(), "Cheapest" | "") {
        return Ok(None);
    }
    let gb = p.num_required("gbPerMonth")?;
    let mut retention = la_retention(&p, &r.region, gb)?;
    retention.extend(la_other_plans(&p, &r.region)?);
    let mut v = vec![vec![la_payg(&r.region, gb)]];
    for t in &LA_TIERS[2..] {
        v.push(vec![la_commitment(&r.region, gb, t)?]);
    }
    for option in &mut v {
        option.extend(retention.iter().cloned());
    }
    Ok(Some(v))
}

fn disk_line(tier: &str, red: &str, region: &str, qty: Decimal) -> Result<LineSpec, RuleError> {
    let product = match tier.chars().next() {
        Some('P') => "Premium SSD Managed Disks",
        Some('E') => "Standard SSD Managed Disks",
        Some('S') => "Standard HDD Managed Disks",
        _ => return Err(RuleError::Invalid(format!("disk tier {tier}"))),
    };
    let sku = format!("{tier} {red}");
    Ok(LineSpec::new(
        format!("Managed disk {sku}"),
        MeterSpec::new("Storage", region).product(product).sku(&sku).meter(&format!("{sku} Disk")),
        Decimal::ONE,
        qty,
    )
    .unit("Month"))
}
