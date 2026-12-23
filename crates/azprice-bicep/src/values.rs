//! Deploy-time values for a build: what the estimate does not say but a deployment needs.
//!
//! `values_for(est, answers)` fills every value. A wizard answer wins; anything not answered gets
//! a default, and the default is named in `defaults_used` so the file can mark it for review.

use crate::net::{allocate, Cidr};
use azprice_core::model::{Estimate, Resource};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubnetPlan {
    pub name: String,
    /// Empty when no block could be allocated; `check_rules` reports it.
    pub prefix: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VnetPlan {
    pub resource_id: String,
    pub name: String,
    pub environment: String,
    pub region: String,
    pub address_space: String,
    pub subnets: Vec<SubnetPlan>,
    /// Resource ids of the VNets this one is peered with (from `connectsTo`).
    pub peers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceGroupPlan {
    pub environment: String,
    pub region: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeployValues {
    pub prefix: String,
    pub tags: BTreeMap<String, String>,
    pub resource_groups: Vec<ResourceGroupPlan>,
    pub vnets: Vec<VnetPlan>,
    /// VM admin user name. Passwords are never stored: they are `@secure()` deploy parameters.
    pub admin_user: String,
    /// Optional; empty means password sign-in for Linux VMs.
    pub ssh_public_key: String,
    pub sql_admin_login: String,
    pub onprem_ranges: Vec<String>,
    /// Public IPv4 address of the on-premises VPN device; empty leaves out the site-to-site connection.
    #[serde(default)]
    pub onprem_gateway_ip: String,
    /// DNS zone resource id -> zone names (wizard answer `dns:<id>:zones`).
    #[serde(default)]
    pub dns_zones: BTreeMap<String, Vec<String>>,
    /// VPN gateway resource id -> point-to-site client address pool (gateways with P2S connections).
    #[serde(default)]
    pub p2s_pools: BTreeMap<String, String>,
    /// Log Analytics resource id -> the commitment tier (GB a day) its price uses. Filled from the
    /// priced estimate by `with_law_tiers`; a workspace not in the map deploys pay-as-you-go.
    #[serde(default)]
    pub law_tiers: BTreeMap<String, u32>,
    /// Plain-language names of every value that is a default, not an answer.
    pub defaults_used: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WizardQuestion {
    pub id: String,
    pub label: String,
    pub help: String,
    pub default: String,
    pub required: bool,
}

/// Subnet name and default size a kind must live in, from Microsoft Learn (see `rules.rs`).
pub(crate) fn required_subnet(kind: &str) -> Option<(&'static str, u8)> {
    match kind {
        "vpn-gateway" => Some(("GatewaySubnet", 27)),
        "firewall" => Some(("AzureFirewallSubnet", 26)),
        "bastion" => Some(("AzureBastionSubnet", 26)),
        _ => None,
    }
}

const RESERVED_ORDER: [&str; 4] = ["GatewaySubnet", "AzureFirewallSubnet", "AzureFirewallManagementSubnet", "AzureBastionSubnet"];

/// Firewall Basic always uses a management NIC in AzureFirewallManagementSubnet (/26).
/// https://learn.microsoft.com/azure/firewall/management-nic
pub(crate) const LEARN_FIREWALL_MANAGEMENT: &str = "https://learn.microsoft.com/azure/firewall/management-nic";
const DEFAULT_SUBNET_LEN: u8 = 24;
const DEFAULT_VNET_LEN: u8 = 16;
const DEFAULT_POOL: &str = "10.0.0.0/8";

/// The VNet resource a resource sits in: same environment and region, VNet name or id matches.
pub(crate) fn vnet_of<'a>(est: &'a Estimate, r: &Resource) -> Option<&'a Resource> {
    let want = r.vnet.trim();
    if want.is_empty() {
        return None;
    }
    est.resources.iter().find(|v| {
        v.kind == "vnet" && v.environment == r.environment && v.region == r.region && (v.name.eq_ignore_ascii_case(want) || v.id == want)
    })
}

fn slug(s: &str, max: usize) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).take(max).collect()
}

fn answer<'a>(answers: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    answers.get(key).map(|s| s.trim()).filter(|s| !s.is_empty())
}

fn has_kind(est: &Estimate, kinds: &[&str]) -> bool {
    est.resources.iter().any(|r| kinds.contains(&r.kind.as_str()))
}

fn has_linux_vm(est: &Estimate) -> bool {
    est.resources.iter().any(|r| matches!(r.kind.as_str(), "vm" | "vmss") && r.params.get("os").map(|o| o != "windows").unwrap_or(true))
}

/// Adds the Log Analytics commitment tier each workspace's price uses, read from its priced line
/// (sku "<N> GB Commitment Tier", no error), so the deployed workspace bills the way it was priced.
pub fn with_law_tiers(mut v: DeployValues, priced: &azprice_core::engine::EstimateResult) -> DeployValues {
    for l in priced.lines.iter().filter(|l| l.kind == "log-analytics" && l.error.is_none()) {
        if let Some(n) = l.sku_name.strip_suffix(" GB Commitment Tier").and_then(|n| n.trim().parse::<u32>().ok()) {
            v.law_tiers.insert(l.resource_id.clone(), n);
        }
    }
    v
}

/// Auto build: every value is a default.
pub fn defaults_for(est: &Estimate) -> DeployValues {
    values_for(est, &BTreeMap::new())
}

/// Values from wizard answers, with defaults for everything not answered.
///
/// Answer keys: `prefix`, `vnet:<resourceId>:addressSpace`, `adminUser`, `sshPublicKey`,
/// `sqlAdminLogin`, `onpremRanges` (comma-separated CIDRs), `onpremGatewayIp`,
/// `vpn:<resourceId>:clientPool`.
pub fn values_for(est: &Estimate, answers: &BTreeMap<String, String>) -> DeployValues {
    let mut defaults = Vec::new();

    let prefix = match answer(answers, "prefix") {
        Some(p) => {
            let s = slug(p, 10);
            if s.is_empty() { "app".into() } else { s }
        }
        None => {
            defaults.push("Naming prefix".to_string());
            let s = slug(&est.name, 8);
            if s.is_empty() {
                "app".into()
            } else {
                s
            }
        }
    };

    let mut tags = BTreeMap::new();
    tags.insert("createdBy".to_string(), "cost-estimator-for-azure".to_string());
    tags.insert("estimateId".to_string(), est.id.clone());

    let groups: BTreeSet<(String, String)> = est
        .resources
        .iter()
        .filter(|r| !r.environment.trim().is_empty() && !r.region.trim().is_empty())
        .map(|r| (r.environment.clone(), r.region.clone()))
        .collect();
    let resource_groups = groups
        .into_iter()
        .map(|(env, region)| ResourceGroupPlan { name: format!("rg-{prefix}-{}-{region}", slug(&env, 12)), environment: env, region })
        .collect();

    // Address spaces: the estimate's own, then an answer, then the next free /16 in 10.0.0.0/8.
    let pool = Cidr::parse(DEFAULT_POOL).expect("valid pool");
    let mut spaces: Vec<(String, String)> = Vec::new();
    let mut taken: Vec<Cidr> = Vec::new();
    for v in est.resources.iter().filter(|r| r.kind == "vnet") {
        let key = format!("vnet:{}:addressSpace", v.id);
        let given = answer(answers, &key).map(str::to_string).or_else(|| v.params.get("addressSpace").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()));
        if let Some(c) = given.as_deref().and_then(Cidr::parse) {
            taken.push(c);
        }
        spaces.push((v.id.clone(), given.unwrap_or_default()));
    }
    for (id, space) in spaces.iter_mut() {
        if space.is_empty() {
            if let Some(c) = allocate(&pool, &taken, DEFAULT_VNET_LEN) {
                taken.push(c);
                *space = c.to_string();
            }
            defaults.push(format!("Address space of VNet {id}"));
        }
    }

    let mut vnets = Vec::new();
    for (v, (_, space)) in est.resources.iter().filter(|r| r.kind == "vnet").zip(spaces) {
        // Subnet names in a fixed order: reserved ones first, then others as they first appear.
        let mut wanted: Vec<(String, u8)> = Vec::new();
        let mut others: Vec<(String, u8)> = Vec::new();
        for r in est.resources.iter().filter(|r| vnet_of(est, r).map(|x| x.id == v.id).unwrap_or(false)) {
            let mut needs: Vec<(String, u8)> = match required_subnet(&r.kind) {
                _ if r.kind == "private-dns-resolver" => vec![],
                Some((n, l)) => vec![(n.to_string(), l)],
                None if !r.subnet.trim().is_empty() => vec![(r.subnet.trim().to_string(), DEFAULT_SUBNET_LEN)],
                None => continue,
            };
            if r.kind == "firewall" && crate::routes::firewall_tier(r) == Some("Basic") {
                needs.push(("AzureFirewallManagementSubnet".into(), 26));
            }
            if r.kind == "private-dns-resolver" {
                // One delegated /28 per endpoint, at most 5 of each (the pricing default is 1 of each).
                // https://learn.microsoft.com/azure/dns/dns-private-resolver-overview#subnet-restrictions
                for (kind, key) in [("inbound", "inbound"), ("outbound", "outbound")] {
                    for n in 1..=count_or(r, key, 1).min(5) {
                        needs.push((format!("snet-dns-{kind}-{n}"), 28));
                    }
                }
            }
            for (name, len) in needs {
                let list = if RESERVED_ORDER.contains(&name.as_str()) { &mut wanted } else { &mut others };
                if !list.iter().any(|(n, _)| n == &name) {
                    list.push((name, len));
                }
            }
        }
        wanted.sort_by_key(|(n, _)| RESERVED_ORDER.iter().position(|x| x == n));
        wanted.extend(others);

        let mut subnets = Vec::new();
        if let Some(sp) = Cidr::parse(&space) {
            let mut used = Vec::new();
            for (name, len) in wanted {
                let prefix = match allocate(&sp, &used, len) {
                    Some(c) => {
                        used.push(c);
                        c.to_string()
                    }
                    None => String::new(),
                };
                subnets.push(SubnetPlan { name, prefix });
            }
        } else {
            subnets.extend(wanted.into_iter().map(|(name, _)| SubnetPlan { name, prefix: String::new() }));
        }
        if !subnets.is_empty() {
            defaults.push(format!("Subnet ranges in VNet {}", v.id));
        }

        let peers = v.connects_to.iter().filter(|id| est.resources.iter().any(|x| &x.id == *id && x.kind == "vnet")).cloned().collect();
        vnets.push(VnetPlan {
            resource_id: v.id.clone(),
            name: v.name.clone(),
            environment: v.environment.clone(),
            region: v.region.clone(),
            address_space: space,
            subnets,
            peers,
        });
    }

    let admin_user = if has_kind(est, &["vm", "vmss"]) {
        answer(answers, "adminUser").map(str::to_string).unwrap_or_else(|| {
            defaults.push("VM admin user name".into());
            "azureadmin".into()
        })
    } else {
        String::new()
    };
    let ssh_public_key = answer(answers, "sshPublicKey").unwrap_or("").to_string();
    let sql_admin_login = if has_kind(est, &["sql-database"]) {
        answer(answers, "sqlAdminLogin").map(str::to_string).unwrap_or_else(|| {
            defaults.push("SQL admin login".into());
            "sqladmin".into()
        })
    } else {
        String::new()
    };
    let onprem_ranges: Vec<String> = answer(answers, "onpremRanges").map(|s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()).unwrap_or_default();
    if onprem_ranges.is_empty() && has_kind(est, &["vpn-gateway"]) {
        defaults.push("On-premises address ranges (none: the site-to-site connection is left out)".into());
    }

    let onprem_gateway_ip = answer(answers, "onpremGatewayIp").unwrap_or("").to_string();

    // Point-to-site client pools: answered, or a free /24 in 172.16.0.0/12 that overlaps no VNet,
    // no on-premises range and no other pool.
    let mut p2s_pools = BTreeMap::new();
    let mut used: Vec<Cidr> = vnets.iter().filter_map(|p| Cidr::parse(&p.address_space)).chain(onprem_ranges.iter().filter_map(|r| Cidr::parse(r))).collect();
    for g in est.resources.iter().filter(|r| r.kind == "vpn-gateway" && p2s_connections(r) > 0) {
        let pool = match answer(answers, &format!("vpn:{}:clientPool", g.id)) {
            Some(a) => a.to_string(),
            None => {
                let space = Cidr::parse("172.16.0.0/12").expect("valid");
                match allocate(&space, &used, 24) {
                    Some(c) => {
                        defaults.push(format!("Point-to-site client pool of VPN gateway {}", g.id));
                        c.to_string()
                    }
                    None => String::new(),
                }
            }
        };
        if let Some(c) = Cidr::parse(&pool) {
            used.push(c);
        }
        p2s_pools.insert(g.id.clone(), pool);
    }

    let dns_zones = est
        .resources
        .iter()
        .filter(|r| r.kind == "dns-zone")
        .map(|r| (r.id.clone(), answer(answers, &format!("dns:{}:zones", r.id)).map(|s| s.split(',').map(|x| x.trim().trim_end_matches('.').to_lowercase()).filter(|x| !x.is_empty()).collect()).unwrap_or_default()))
        .collect();

    DeployValues { prefix, tags, resource_groups, vnets, admin_user, ssh_public_key, sql_admin_login, onprem_ranges, onprem_gateway_ip, dns_zones, p2s_pools, law_tiers: BTreeMap::new(), defaults_used: defaults }
}

/// A whole-number parameter, or `default` when it is missing or not a number.
pub(crate) fn count_or(r: &Resource, key: &str, default: u32) -> u32 {
    r.params.get(key).and_then(|s| s.trim().parse().ok()).unwrap_or(default)
}

/// Point-to-site connections priced on a VPN gateway.
pub fn p2s_connections(r: &Resource) -> u32 {
    r.params.get("p2sConnections").and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

/// Guided mode: only what the estimate does not already know, with the auto-build default.
pub fn questions_for(est: &Estimate) -> Vec<WizardQuestion> {
    let d = defaults_for(est);
    let q = |id: String, label: &str, help: &str, default: &str, required: bool| WizardQuestion { id, label: label.into(), help: help.into(), default: default.into(), required };
    let mut out = vec![q("prefix".into(), "Naming prefix", "Letters and digits, up to 10. Used in every resource and resource group name.", &d.prefix, true)];
    for v in est.resources.iter().filter(|r| r.kind == "vnet") {
        if v.params.get("addressSpace").map(|s| s.trim().is_empty()).unwrap_or(true) {
            let default = d.vnets.iter().find(|p| p.resource_id == v.id).map(|p| p.address_space.clone()).unwrap_or_default();
            let label = format!("Address space for VNet {} ({} / {})", v.name, v.environment, v.region);
            out.push(q(format!("vnet:{}:addressSpace", v.id), &label, "A CIDR block such as 10.20.0.0/16. Must not overlap peered VNets or on-premises.", &default, true));
        }
    }
    if has_kind(est, &["vm", "vmss"]) {
        out.push(q("adminUser".into(), "VM admin user name", "The password is asked at deploy time, never stored.", &d.admin_user, true));
    }
    if has_linux_vm(est) {
        out.push(q("sshPublicKey".into(), "SSH public key for Linux VMs", "Optional. Leave empty to use a password given at deploy time.", "", false));
    }
    if has_kind(est, &["sql-database"]) {
        out.push(q("sqlAdminLogin".into(), "SQL admin login", "The password is asked at deploy time, never stored.", &d.sql_admin_login, true));
    }
    if has_kind(est, &["vpn-gateway"]) {
        out.push(q("onpremRanges".into(), "On-premises address ranges", "Comma-separated CIDR blocks. Leave empty to leave out the site-to-site connection.", "", false));
        out.push(q("onpremGatewayIp".into(), "On-premises VPN device public IP", "The public IPv4 address of the on-premises VPN device. Leave empty to leave out the site-to-site connection. The shared key is asked at deploy time, never stored.", "", false));
    }
    for z in est.resources.iter().filter(|r| r.kind == "dns-zone") {
        let kind = if z.params.get("type").map(|t| t == "private").unwrap_or(false) { "private" } else { "public" };
        let label = format!("Names of the {kind} DNS zones for {} ({} / {})", z.name, z.environment, z.region);
        out.push(q(format!("dns:{}:zones", z.id), &label, "Comma-separated domain names, such as contoso.com. Leave empty to leave the zones out.", "", false));
    }
    for g in est.resources.iter().filter(|r| r.kind == "vpn-gateway" && p2s_connections(r) > 0) {
        let default = d.p2s_pools.get(&g.id).cloned().unwrap_or_default();
        let label = format!("Point-to-site client address pool for VPN gateway {} ({} / {})", g.name, g.environment, g.region);
        out.push(q(format!("vpn:{}:clientPool", g.id), &label, "A CIDR block for VPN clients, such as 172.16.201.0/24. Must not overlap any VNet or on-premises range.", &default, true));
    }
    out
}
