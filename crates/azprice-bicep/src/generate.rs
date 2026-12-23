//! Writes `main.bicep`, `main.bicepparam` and a README from an estimate and its deploy values.
//!
//! Deterministic: the same inputs give the same bytes. Templates use Azure Verified Modules whose
//! versions are pinned in [`AVM_MODULES`]; parameter names were read from each module's published
//! `main.json` (2026-12-03) and every generated file is compiled by the Bicep CLI in the tests.

use crate::fwrules::{starter_rules, StarterRules};
use crate::routes::{firewall_tier, is_hub_firewall, plan_routes, RoutePlan, LEARN_ROUTING, NO_ROUTE_TABLE};
use crate::net::Cidr;
use crate::values::{p2s_connections, required_subnet, vnet_of, DeployValues};
use azprice_core::model::{Estimate, Resource};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Kind of module -> registry path and pinned version (latest on mcr.microsoft.com, 2026-12-03).
pub const AVM_MODULES: &[(&str, &str)] = &[
    ("resource-group", "avm/res/resources/resource-group:0.4.4"),
    ("virtual-network", "avm/res/network/virtual-network:0.10.2"),
    ("bastion-host", "avm/res/network/bastion-host:0.8.2"),
    ("azure-firewall", "avm/res/network/azure-firewall:0.11.1"),
    ("firewall-policy", "avm/res/network/firewall-policy:0.4.0"),
    ("virtual-network-gateway", "avm/res/network/virtual-network-gateway:0.12.0"),
    ("public-ip-address", "avm/res/network/public-ip-address:0.13.0"),
    ("nat-gateway", "avm/res/network/nat-gateway:2.1.1"),
    ("route-table", "avm/res/network/route-table:0.5.0"),
    ("local-network-gateway", "avm/res/network/local-network-gateway:0.4.0"),
    ("connection", "avm/res/network/connection:0.1.7"),
    ("virtual-machine", "avm/res/compute/virtual-machine:0.23.0"),
    ("virtual-machine-scale-set", "avm/res/compute/virtual-machine-scale-set:0.12.0"),
    ("sql-server", "avm/res/sql/server:0.23.2"),
    ("key-vault", "avm/res/key-vault/vault:0.15.0"),
    ("log-analytics", "avm/res/operational-insights/workspace:0.16.2"),
    ("private-dns-zone", "avm/res/network/private-dns-zone:0.8.1"),
    ("dns-zone", "avm/res/network/dns-zone:0.6.2"),
    ("dns-resolver", "avm/res/network/dns-resolver:0.5.8"),
    ("storage-account", "avm/res/storage/storage-account:0.33.3"),
    ("disk", "avm/res/compute/disk:0.6.1"),
    ("load-balancer", "avm/res/network/load-balancer:0.8.0"),
    ("cdn-profile", "avm/res/cdn/profile:0.20.0"),
    ("front-door-waf", "avm/res/network/front-door-web-application-firewall-policy:0.3.3"),
    ("ddos-protection-plan", "avm/res/network/ddos-protection-plan:0.3.2"),
    ("app-configuration", "avm/res/app-configuration/configuration-store:0.9.3"),
];

/// Estimate kinds this phase turns into resources. Everything else becomes a comment.
pub const PHASE1_KINDS: &[&str] = &["vnet", "vpn-gateway", "bastion", "firewall", "public-ip", "nat-gateway", "vm", "vmss", "sql-database", "key-vault", "log-analytics", "private-endpoint", "storage-blob", "managed-disk", "dns-zone", "private-dns-resolver", "load-balancer", "front-door", "ddos-ip-protection", "ddos-network-protection", "app-configuration"];

/// Default images, marked for review in the file. Linux: the image the AVM scale-set example uses.
/// Windows: the image in the Learn Bicep quickstart (learn.microsoft.com/azure/virtual-machines/windows/quick-create-bicep).
const IMAGE_LINUX: (&str, &str, &str) = ("Canonical", "0001-com-ubuntu-server-jammy", "22_04-lts-gen2");
const IMAGE_WINDOWS: (&str, &str, &str) = ("MicrosoftWindowsServer", "WindowsServer", "2022-datacenter-azure-edition");

const LEARN_NAT_V2_IP: &str = "https://learn.microsoft.com/azure/nat-gateway/nat-sku#standardv2-sku-features";

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BicepFiles {
    pub main_bicep: String,
    pub main_bicepparam: String,
    pub readme: String,
}

fn avm(key: &str) -> String {
    let path = AVM_MODULES.iter().find(|(k, _)| *k == key).map(|(_, p)| *p).expect("module in AVM_MODULES");
    format!("'br/public:{path}'")
}

/// A Bicep string literal. `$` is escaped so text can never start an interpolation.
pub fn lit(s: &str) -> String {
    let mut o = String::from("'");
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '\'' => o.push_str("\\'"),
            '$' => o.push_str("\\$"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if c.is_control() || c == '\u{2028}' || c == '\u{2029}' => o.push(' '),
            c => o.push(c),
        }
    }
    o.push('\'');
    o
}

/// An object key: bare when it is a valid identifier (linter rule prefer-unquoted-property-names).
fn key(k: &str) -> String {
    let mut chars = k.chars();
    let ident = chars.next().map(|c| c.is_ascii_alphabetic() || c == '_').unwrap_or(false) && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if ident {
        k.to_string()
    } else {
        lit(k)
    }
}

/// Text for a `//` comment: nothing that could end the line.
fn com(s: &str) -> String {
    s.chars().map(|c| if c.is_control() || c == '\u{2028}' || c == '\u{2029}' { ' ' } else { c }).collect::<String>().trim().to_string()
}

fn slug(s: &str, max: usize) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_matches('-').chars().take(max).collect::<String>().trim_matches('-').to_string()
}

/// Unique Bicep symbol names (letters, digits, underscores).
struct Symbols(HashSet<String>);

impl Symbols {
    fn make(&mut self, prefix: &str, id: &str) -> String {
        let body: String = id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let base = format!("{prefix}_{body}");
        let mut s = base.clone();
        let mut n = 2;
        while !self.0.insert(s.clone()) {
            s = format!("{base}_{n}");
            n += 1;
        }
        s
    }
}

struct Ctx<'a> {
    est: &'a Estimate,
    v: &'a DeployValues,
    syms: Symbols,
    rg_sym: BTreeMap<(String, String), (String, String)>,
    vnet_sym: BTreeMap<String, String>,
    nat_for_subnet: BTreeMap<(String, String), String>,
    defaults: HashSet<String>,
    routes: RoutePlan,
    /// VNet id -> route table symbol for its ordinary subnets (spokes).
    spoke_rt: BTreeMap<String, String>,
    /// Hub VNet id -> route table symbol for its GatewaySubnet.
    gateway_rt: BTreeMap<String, String>,
    /// Log Analytics resource id -> symbol (made up front so the firewall can send its logs there).
    law_sym: BTreeMap<String, String>,
    /// Target resource id -> private endpoints its module creates (task 016).
    pe_for: BTreeMap<String, Vec<Endpoint>>,
    /// Private endpoint resource id -> the comment written in its place.
    pe_note: BTreeMap<String, String>,
    /// Environment -> (DDoS plan resource id, symbol); the environment's VNets join it (task 017).
    ddos_plan: BTreeMap<String, (String, String)>,
    /// Public IP resource ids that get DDoS IP Protection.
    ddos_ip: BTreeSet<String>,
    /// DDoS IP Protection resource id -> the comment written in its place.
    ddos_note: BTreeMap<String, String>,
    /// VPN gateway resource id -> symbol, made up front so spoke VNets can wait for it.
    vpn_sym: BTreeMap<String, String>,
    /// (spoke VNet id, hub VNet id) -> the hub gateway's symbol: the peering uses gateway transit.
    transit: BTreeMap<(String, String), String>,
    /// Spoke VNet id -> why it gets no gateway transit (peered with several gateway VNets).
    no_transit: BTreeMap<String, String>,
}

impl Ctx<'_> {
    fn rg(&self, r: &Resource) -> Option<&(String, String)> {
        self.rg_sym.get(&(r.environment.clone(), r.region.clone()))
    }
    /// `<abbr>-<prefix>-<env>-<region>-<name>`. A name cut to fit ends with a short hash of the
    /// resource id, so two resources whose names start the same never get the same Azure name.
    /// The Azure name of a resource. Names are the same as before task 012 unless two resources of
    /// one kind would get the same name (after the cuts to 24 characters and to `max`); then
    /// each of those ends in 4 hex characters of its id's hash, kept inside `max`.
    fn name(&self, abbr: &str, r: &Resource, max: usize) -> String {
        let plain = |x: &Resource| slug(&format!("{abbr}-{}-{}-{}-{}", self.v.prefix, slug(&x.environment, 12), x.region, slug(&x.name, 24)), max);
        let s = plain(r);
        if !self.est.resources.iter().any(|x| x.id != r.id && x.kind == r.kind && plain(x) == s) {
            return s;
        }
        use sha2::{Digest, Sha256};
        let h = Sha256::digest(r.id.as_bytes());
        let tail = format!("-{:02x}{:02x}", h[0], h[1]);
        let full = slug(&format!("{abbr}-{}-{}-{}-{}", self.v.prefix, slug(&r.environment, 12), r.region, slug(&r.name, 200)), max.saturating_sub(tail.len()));
        format!("{full}{tail}")
    }
    /// `<vnet symbol>.outputs.subnetResourceIds[i]` for the subnet a resource sits in.
    fn subnet_ref(&self, r: &Resource) -> Option<String> {
        let vnet = vnet_of(self.est, r)?;
        let sym = self.vnet_sym.get(&vnet.id)?;
        let plan = self.v.vnets.iter().find(|p| p.resource_id == vnet.id)?;
        let want = required_subnet(&r.kind).map(|(n, _)| n.to_string()).unwrap_or_else(|| r.subnet.trim().to_string());
        let i = plan.subnets.iter().position(|s| s.name == want)?;
        Some(format!("{sym}.outputs.subnetResourceIds[{i}]"))
    }
    fn vnet_ref(&self, r: &Resource) -> Option<String> {
        let vnet = vnet_of(self.est, r)?;
        self.vnet_sym.get(&vnet.id).map(|s| format!("{s}.outputs.resourceId"))
    }
}

fn param<'a>(r: &'a Resource, key: &str) -> &'a str {
    r.params.get(key).map(|s| s.trim()).unwrap_or("")
}

fn header_block(r: &Resource) -> String {
    format!("\n// --- {} ({}, {} / {}) [{}]\n", com(&r.name), com(&r.kind), com(&r.environment), com(&r.region), com(&r.id))
}

fn todo(r: &Resource, why: &str) -> String {
    format!("{}// TODO: not generated. {}\n", header_block(r), com(why))
}

/// A deployment name of at most 50 characters. A longer name keeps its start and ends with a short
/// hash of the whole name, so two long names that share their first 50 characters still differ.
fn deployment_name(name: &str) -> String {
    if name.chars().count() <= 50 {
        return name.to_string();
    }
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(name.as_bytes());
    let head: String = name.chars().take(43).collect();
    format!("{}-{:02x}{:02x}{:02x}", head.trim_end_matches('-'), h[0], h[1], h[2])
}

fn module_head(sym: &str, key: &str, deploy_name: &str, rg: &(String, String)) -> String {
    format!(
        "module {sym} {} = {{\n  name: {}\n  scope: resourceGroup({})\n  dependsOn: [\n    {}\n  ]\n  params: {{\n",
        avm(key),
        lit(&format!("{}-deploy", deployment_name(deploy_name))),
        lit(&rg.1),
        rg.0
    )
}

/// Disk tier ("P10", "E10", "S10") -> (storage account type, size in GB).
fn disk(tier: &str, zrs: bool) -> Option<(String, u32)> {
    let mut chars = tier.chars();
    let family = chars.next()?;
    let n: u32 = chars.as_str().parse().ok()?;
    let size = match n {
        1 => 4,
        2 => 8,
        3 => 16,
        4 => 32,
        6 => 64,
        10 => 128,
        15 => 256,
        20 => 512,
        30 => 1024,
        40 => 2048,
        50 => 4096,
        60 => 8192,
        70 => 16384,
        80 => 32767,
        _ => return None,
    };
    let red = if zrs && family != 'S' { "ZRS" } else { "LRS" };
    let ty = match family {
        'P' => format!("Premium_{red}"),
        'E' => format!("StandardSSD_{red}"),
        'S' => "Standard_LRS".to_string(),
        _ => return None,
    };
    Some((ty, size))
}

fn image(windows: bool) -> String {
    let (p, o, s) = if windows { IMAGE_WINDOWS } else { IMAGE_LINUX };
    format!("    imageReference: {{ // DEFAULT: review\n      publisher: {}\n      offer: {}\n      sku: {}\n      version: 'latest'\n    }}\n", lit(p), lit(o), lit(s))
}

fn uses_vm(est: &Estimate) -> bool {
    est.resources.iter().any(|r| matches!(r.kind.as_str(), "vm" | "vmss"))
}

fn uses_sql(est: &Estimate) -> bool {
    est.resources.iter().any(|r| r.kind == "sql-database")
}

pub fn generate(est: &Estimate, v: &DeployValues, cost_header: &str) -> BicepFiles {
    let mut cx = Ctx {
        est,
        v,
        syms: Symbols(HashSet::new()),
        rg_sym: BTreeMap::new(),
        vnet_sym: BTreeMap::new(),
        nat_for_subnet: BTreeMap::new(),
        defaults: v.defaults_used.iter().cloned().collect(),
        routes: plan_routes(est, v),
        spoke_rt: BTreeMap::new(),
        gateway_rt: BTreeMap::new(),
        law_sym: BTreeMap::new(),
        pe_for: BTreeMap::new(),
        pe_note: BTreeMap::new(),
        ddos_plan: BTreeMap::new(),
        ddos_ip: BTreeSet::new(),
        ddos_note: BTreeMap::new(),
        vpn_sym: BTreeMap::new(),
        transit: BTreeMap::new(),
        no_transit: BTreeMap::new(),
    };
    let mut b = String::new();
    b.push_str(cost_header);
    b.push_str(&format!("// Generated by Cost Estimator for Azure {} from estimate {}.\n", env!("CARGO_PKG_VERSION"), com(&est.id)));
    b.push_str("// Deploy with the commands in README.md (what-if first). Nothing here holds a secret.\n");
    if !v.defaults_used.is_empty() {
        b.push_str("//\n// DEFAULT: review - these values were not answered in the wizard:\n");
        for d in &v.defaults_used {
            b.push_str(&format!("//   - {}\n", com(d)));
        }
    }
    b.push_str("\ntargetScope = 'subscription'\n");

    // Parameters: only what differs per deployment, and secrets.
    if uses_vm(est) {
        b.push_str("\n@description('Admin user name for virtual machines and scale sets.')\nparam adminUsername string\n");
        b.push_str("\n@description('Admin password for virtual machines and scale sets. Never stored: set AZPRICE_VM_ADMIN_PASSWORD before deploying.')\n@secure()\n@minLength(12)\nparam adminPassword string\n");
        if !v.ssh_public_key.is_empty() {
            b.push_str("\n@description('SSH public key for Linux virtual machines.')\nparam sshPublicKey string\n");
        }
    }
    if uses_sql(est) {
        b.push_str("\n@description('SQL server admin login.')\nparam sqlAdminLogin string\n");
        b.push_str("\n@description('SQL server admin password. Never stored: set AZPRICE_SQL_ADMIN_PASSWORD before deploying.')\n@secure()\n@minLength(12)\nparam sqlAdminPassword string\n");
    }
    if uses_s2s(est, v) {
        b.push_str("\n@description('Site-to-site VPN shared key; the on-premises device uses the same one. Never stored: set AZPRICE_VPN_SHARED_KEY before deploying.')\n@secure()\n@minLength(1)\n@maxLength(128)\nparam vpnSharedKey string\n");
    }
    b.push_str("\nvar tags = {\n");
    for (k, val) in &v.tags {
        b.push_str(&format!("  {}: {}\n", key(k), lit(val)));
    }
    b.push_str("}\n");

    // Resource groups.
    b.push_str("\n// ===== Resource groups (one per environment and region)\n");
    for g in &v.resource_groups {
        let sym = cx.syms.make("rg", &format!("{}_{}", g.environment, g.region));
        b.push_str(&format!(
            "\nmodule {sym} {} = {{\n  name: {}\n  params: {{\n    name: {}\n    location: {}\n    tags: tags\n  }}\n}}\n",
            avm("resource-group"),
            lit(&format!("{}-deploy", g.name)),
            lit(&g.name),
            lit(&g.region)
        ));
        cx.rg_sym.insert((g.environment.clone(), g.region.clone()), (sym, g.name.clone()));
    }

    // Symbols for VNets and NAT gateways first: VNets refer to NAT gateways, peerings to VNets.
    for r in est.resources.iter().filter(|r| r.kind == "vnet") {
        let s = cx.syms.make("vnet", &r.id);
        cx.vnet_sym.insert(r.id.clone(), s);
    }
    for r in est.resources.iter().filter(|r| r.kind == "log-analytics") {
        let s = cx.syms.make("law", &r.id);
        cx.law_sym.insert(r.id.clone(), s);
    }
    let mut nat_syms = BTreeMap::new();
    for r in est.resources.iter().filter(|r| r.kind == "nat-gateway") {
        let s = cx.syms.make("nat", &r.id);
        if let Some(vn) = vnet_of(est, r) {
            if !r.subnet.trim().is_empty() {
                cx.nat_for_subnet.insert((vn.id.clone(), r.subnet.trim().to_string()), s.clone());
            }
        }
        nat_syms.insert(r.id.clone(), s);
    }

    // Gateway transit: the hub side allows it, the spoke side uses the hub's gateway, so spokes
    // reach on-premises and point-to-site users reach the spokes. Not on Basic gateways; a VNet can
    // use one remote gateway only. See LEARN_GATEWAY_TRANSIT.
    let mut gw_vnet: BTreeMap<String, String> = BTreeMap::new();
    let gateways: Vec<&Resource> = est.resources.iter().filter(|r| r.kind == "vpn-gateway" && cx.rg(r).is_some() && !param(r, "sku").eq_ignore_ascii_case("basic")).collect();
    for g in gateways {
        let Some(vn) = vnet_of(est, g) else { continue };
        if cx.vnet_sym.contains_key(&vn.id) && !gw_vnet.contains_key(&vn.id) {
            let s = cx.syms.make("vpngw", &g.id);
            cx.vpn_sym.insert(g.id.clone(), s.clone());
            gw_vnet.insert(vn.id.clone(), s);
        }
    }
    let peers_of = |id: &str| -> Vec<String> {
        let mut out: Vec<String> = v.vnets.iter().filter(|p| p.resource_id == id).flat_map(|p| p.peers.clone()).collect();
        out.extend(v.vnets.iter().filter(|p| p.peers.iter().any(|q| q == id)).map(|p| p.resource_id.clone()));
        out.sort();
        out.dedup();
        out
    };
    for p in &v.vnets {
        if gw_vnet.contains_key(&p.resource_id) {
            continue;
        }
        let hubs: Vec<String> = peers_of(&p.resource_id).into_iter().filter(|q| gw_vnet.contains_key(q)).collect();
        match hubs.as_slice() {
            [] => {}
            [h] => {
                cx.transit.insert((p.resource_id.clone(), h.clone()), gw_vnet[h].clone());
            }
            many => {
                cx.no_transit.insert(p.resource_id.clone(), format!("TODO: this VNet is peered with several VNets that have a VPN gateway ({}) and can use only one remote gateway, so no peering uses gateway transit. Pick one and set useRemoteGateways on that peering. {LEARN_GATEWAY_TRANSIT}", many.join(", ")));
            }
        }
    }

    // Peerings: each pair once. Gateway-transit peerings always live on the spoke (so it can wait
    // for the hub's gateway); non-transit peerings are assigned deterministically to the
    // lexicographically larger VNet ID so 3+ VNet cycles never create a BCP079 circular dependency.
    let mut peer_done: HashSet<(String, String)> = HashSet::new();
    let mut peerings: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in &v.vnets {
        for q in &p.peers {
            let key = if p.resource_id < *q { (p.resource_id.clone(), q.clone()) } else { (q.clone(), p.resource_id.clone()) };
            if peer_done.insert(key.clone()) {
                let owner = if cx.transit.contains_key(&(q.clone(), p.resource_id.clone())) {
                    q.clone()
                } else if cx.transit.contains_key(&(p.resource_id.clone(), q.clone())) {
                    p.resource_id.clone()
                } else {
                    key.1.clone()
                };
                let other = if owner == p.resource_id { q.clone() } else { p.resource_id.clone() };
                peerings.entry(owner).or_default().push(other);
            }
        }
    }

    b.push_str("\n// ===== Network\n");
    b.push_str(&route_tables(&mut cx));
    b.push_str(&plan_private_endpoints(&mut cx));
    plan_ddos(&mut cx);
    let mut body = String::new();
    for r in &est.resources {
        let kind = r.kind.as_str();
        if !PHASE1_KINDS.contains(&kind) {
            let why = match kind {
                "bandwidth" => "Data transfer is a usage charge, not a resource.",
                "vnet-peering" => "Peering traffic is a usage charge; the peerings themselves are created on the VNets above.",
                "note" => "A note with no Azure resource.",
                "custom" => "A custom meter: add the resource by hand.",
                _ => "The Bicep builder has no template for this kind yet: add it by hand.",
            };
            body.push_str(&todo(r, why));
            continue;
        }
        let Some(rg) = cx.rg(r).cloned() else {
            body.push_str(&todo(r, "The resource has no environment or region, so it has no resource group."));
            continue;
        };
        let out = match kind {
            "vnet" => vnet_module(&cx, r, &rg, peerings.get(&r.id).map(|v| v.as_slice()).unwrap_or(&[])),
            "nat-gateway" => Ok(nat_module(&cx, r, &rg, &nat_syms[&r.id])),
            "bastion" => bastion_module(&mut cx, r, &rg),
            "firewall" => firewall_module(&mut cx, r, &rg),
            "vpn-gateway" => vpn_module(&mut cx, r, &rg),
            "public-ip" => Ok(pip_module(&mut cx, r, &rg)),
            "vm" => vm_module(&mut cx, r, &rg),
            "vmss" => vmss_module(&mut cx, r, &rg),
            "sql-database" => Ok(sql_module(&mut cx, r, &rg)),
            "key-vault" => Ok(kv_module(&mut cx, r, &rg)),
            "log-analytics" => Ok(law_module(&mut cx, r, &rg)),
            "private-endpoint" => Ok(pe_comment(&cx, r)),
            "storage-blob" => storage_module(&mut cx, r, &rg),
            "managed-disk" => disk_module(&mut cx, r, &rg),
            "dns-zone" => dns_zone_module(&mut cx, r, &rg),
            "private-dns-resolver" => resolver_module(&mut cx, r, &rg),
            "load-balancer" => lb_module(&mut cx, r, &rg),
            "front-door" => front_door_module(&mut cx, r, &rg),
            "ddos-ip-protection" => Ok(ddos_ip_comment(&cx, r)),
            "ddos-network-protection" => ddos_module(&mut cx, r, &rg),
            "app-configuration" => app_config_module(&mut cx, r, &rg),
            _ => unreachable!("every PHASE1 kind is matched"),
        };
        match out {
            Ok(text) => {
                // Network kinds first in the file, then everything else.
                if matches!(kind, "vnet" | "nat-gateway") {
                    b.push_str(&text);
                } else {
                    body.push_str(&text);
                }
            }
            Err(why) => body.push_str(&todo(r, &why)),
        }
    }
    b.push_str("\n// ===== Everything else\n");
    b.push_str(&body);

    BicepFiles { main_bicep: b, main_bicepparam: bicepparam(est, v), readme: readme(est, v) }
}

/// Route tables for spokes and hub GatewaySubnets (task 012). They hold literal IPs only, so they
/// depend on nothing but their resource group and the VNets can refer to them without a cycle.
fn route_tables(cx: &mut Ctx) -> String {
    let mut s = String::new();
    let vnet = |id: &str| cx.est.resources.iter().find(|r| r.id == id).cloned();
    let spokes: Vec<_> = cx.routes.spokes.values().cloned().collect();
    let gateways: Vec<_> = cx.routes.gateways.iter().map(|(k, g)| (k.clone(), g.clone())).collect();
    if spokes.is_empty() && gateways.is_empty() {
        return s;
    }
    s.push_str(&format!("\n// Route tables: spoke traffic goes through the hub firewall. {LEARN_ROUTING}\n"));
    for sp in spokes {
        let Some(r) = vnet(&sp.spoke_vnet_id) else { continue };
        let Some(rg) = cx.rg(&r).cloned() else { continue };
        let sym = cx.syms.make("rt", &r.id);
        let name = cx.name("rt", &r, 80);
        s.push_str(&header_block(&r));
        if !sp.note.is_empty() {
            s.push_str(&format!("// NOTE: {}\n", com(&sp.note)));
        }
        s.push_str(&format!("// All traffic leaving this spoke goes to firewall {} ({}). Routes learned from on-premises are not propagated, so they cannot bypass it.\n", com(&sp.hub.firewall_id), sp.hub.firewall_ip));
        s.push_str(&module_head(&sym, "route-table", &name, &rg));
        s.push_str(&format!(
            "    name: {}\n    location: {}\n    tags: tags\n    disableBgpRoutePropagation: true\n    routes: [\n      {{\n        name: 'default-to-firewall'\n        properties: {{\n          addressPrefix: '0.0.0.0/0'\n          nextHopType: 'VirtualAppliance'\n          nextHopIpAddress: {}\n        }}\n      }}\n    ]\n  }}\n}}\n",
            lit(&name),
            lit(&r.region),
            lit(&sp.hub.firewall_ip)
        ));
        cx.spoke_rt.insert(r.id.clone(), sym);
    }
    for (hub_id, g) in gateways {
        let Some(r) = vnet(&hub_id) else { continue };
        let Some(rg) = cx.rg(&r).cloned() else { continue };
        let sym = cx.syms.make("rtgw", &r.id);
        let name = slug(&format!("{}-gateway", cx.name("rt", &r, 70)), 80);
        s.push_str(&header_block(&r));
        s.push_str("// GatewaySubnet: traffic from on-premises to each spoke goes through the firewall too.\n");
        s.push_str(&module_head(&sym, "route-table", &name, &rg));
        s.push_str(&format!("    name: {}\n    location: {}\n    tags: tags\n    disableBgpRoutePropagation: false\n    routes: [\n", lit(&name), lit(&r.region)));
        for (i, p) in g.prefixes.iter().enumerate() {
            s.push_str(&format!(
                "      {{\n        name: {}\n        properties: {{\n          addressPrefix: {}\n          nextHopType: 'VirtualAppliance'\n          nextHopIpAddress: {}\n        }}\n      }}\n",
                lit(&format!("spoke-{}-to-firewall", i + 1)),
                lit(p),
                lit(&g.hub.firewall_ip)
            ));
        }
        s.push_str("    ]\n  }\n}\n");
        cx.gateway_rt.insert(hub_id, sym);
    }
    s
}

/// The Log Analytics workspace for a firewall's logs: same environment, same region first.
fn log_workspace(cx: &Ctx, r: &Resource) -> Option<String> {
    let mut laws: Vec<&Resource> = cx.est.resources.iter().filter(|x| x.kind == "log-analytics" && x.environment == r.environment && !x.region.is_empty()).collect();
    laws.sort_by_key(|x| (x.region != r.region, x.id.clone()));
    laws.first().and_then(|x| cx.law_sym.get(&x.id).cloned())
}

fn str_list(items: &[String]) -> String {
    items.iter().map(|x| lit(x)).collect::<Vec<_>>().join(", ")
}

/// The starter rules as one rule collection group (task 013).
fn rule_groups(rules: &StarterRules) -> String {
    if rules.is_empty() {
        return String::new();
    }
    let mut s = String::from("    // DEFAULT: review - starter rules: only what this design needs. Everything else is denied and logged.\n");
    s.push_str("    ruleCollectionGroups: [\n      {\n        name: 'starter-rules'\n        priority: 200\n        ruleCollections: [\n");
    if !rules.network.is_empty() {
        s.push_str("          {\n            ruleCollectionType: 'FirewallPolicyFilterRuleCollection'\n            name: 'allow-network'\n            priority: 200\n            action: {\n              type: 'Allow'\n            }\n            rules: [\n");
        for n in &rules.network {
            s.push_str(&format!(
                "              {{\n                ruleType: 'NetworkRule'\n                name: {}\n                description: {}\n                ipProtocols: [{}]\n                sourceAddresses: [{}]\n                destinationAddresses: [{}]\n                destinationPorts: [{}]\n              }}\n",
                lit(&n.name),
                lit(&n.why),
                str_list(&n.protocols),
                str_list(&n.sources),
                str_list(&n.destinations),
                str_list(&n.ports)
            ));
        }
        s.push_str("            ]\n          }\n");
    }
    if !rules.application.is_empty() {
        s.push_str("          {\n            ruleCollectionType: 'FirewallPolicyFilterRuleCollection'\n            name: 'allow-web'\n            priority: 300\n            action: {\n              type: 'Allow'\n            }\n            rules: [\n");
        for a in &rules.application {
            s.push_str(&format!("              {{\n                ruleType: 'ApplicationRule'\n                name: {}\n                description: {}\n                sourceAddresses: [{}]\n", lit(&a.name), lit(&a.why), str_list(&a.sources)));
            if !a.fqdn_tags.is_empty() {
                s.push_str(&format!("                fqdnTags: [{}]\n", str_list(&a.fqdn_tags)));
            }
            if !a.fqdns.is_empty() {
                s.push_str(&format!("                targetFqdns: [{}]\n", str_list(&a.fqdns)));
            }
            s.push_str("                protocols: [\n");
            for (t, p) in &a.protocols {
                s.push_str(&format!("                  {{\n                    protocolType: {}\n                    port: {p}\n                  }}\n", lit(t)));
            }
            s.push_str("                ]\n              }\n");
        }
        s.push_str("            ]\n          }\n");
    }
    s.push_str("        ]\n      }\n    ]\n");
    s
}

fn vnet_module(cx: &Ctx, r: &Resource, rg: &(String, String), peers: &[String]) -> Result<String, String> {
    let plan = cx.v.vnets.iter().find(|p| p.resource_id == r.id).ok_or("No address plan for this VNet.")?;
    let sym = &cx.vnet_sym[&r.id];
    let name = cx.name("vnet", r, 64);
    let mut s = header_block(r);
    if let Some(note) = cx.no_transit.get(&r.id) {
        s.push_str(&format!("// {}\n", com(note)));
    }
    let mut head = module_head(sym, "virtual-network", &name, rg);
    let gws: Vec<&String> = peers.iter().filter_map(|q| cx.transit.get(&(r.id.clone(), q.clone()))).collect();
    if !gws.is_empty() {
        s.push_str(&format!("// Uses the hub's VPN gateway (gateway transit), so it waits for the gateway to exist. {LEARN_GATEWAY_TRANSIT}\n"));
        let extra: String = gws.iter().map(|g| format!("    {g}\n")).collect();
        head = head.replacen("\n  ]\n  params: {", &format!("\n{extra}  ]\n  params: {{"), 1);
    }
    s.push_str(&head);
    let mark = if cx.defaults.contains(&format!("Address space of VNet {}", r.id)) { " // DEFAULT: review" } else { "" };
    s.push_str(&format!("    name: {}\n    location: {}\n    tags: tags\n    addressPrefixes: [{}\n      {}\n    ]\n", lit(&name), lit(&r.region), mark, lit(&plan.address_space)));
    if !plan.subnets.is_empty() {
        let mark = if cx.defaults.contains(&format!("Subnet ranges in VNet {}", r.id)) { " // DEFAULT: review" } else { "" };
        s.push_str(&format!("    subnets: [{mark}\n"));
        for sn in &plan.subnets {
            s.push_str(&format!("      {{\n        name: {}\n        addressPrefix: {}\n", lit(&sn.name), lit(&sn.prefix)));
            if let Some(nat) = cx.nat_for_subnet.get(&(r.id.clone(), sn.name.clone())) {
                s.push_str(&format!("        natGatewayResourceId: {nat}.outputs.resourceId\n"));
            }
            let resolver_subnet = is_resolver_subnet(cx.est, &r.id, &sn.name);
            if resolver_subnet {
                s.push_str("        delegation: 'Microsoft.Network/dnsResolvers'\n");
            }
            let rt = if sn.name == "GatewaySubnet" {
                cx.gateway_rt.get(&r.id)
            } else if NO_ROUTE_TABLE.contains(&sn.name.as_str()) || resolver_subnet {
                None
            } else {
                cx.spoke_rt.get(&r.id)
            };
            if let Some(rt) = rt {
                if cx.nat_for_subnet.contains_key(&(r.id.clone(), sn.name.clone())) {
                    s.push_str("        // WARNING: the 0.0.0.0/0 route to the hub firewall wins over this subnet's NAT gateway, so the priced NAT gateway carries no outbound traffic. Remove one of them.\n");
                }
                s.push_str(&format!("        routeTableResourceId: {rt}.outputs.resourceId\n"));
            }
            s.push_str("      }\n");
        }
        s.push_str("    ]\n");
    }
    if let Some((_, ddos)) = cx.ddos_plan.get(&r.environment) {
        s.push_str(&format!("    ddosProtectionPlanResourceId: {ddos}.outputs.resourceId
"));
    }
    if !peers.is_empty() {
        s.push_str("    peerings: [\n");
        for q in peers {
            if let Some(qs) = cx.vnet_sym.get(q) {
                let transit = if cx.transit.contains_key(&(r.id.clone(), q.clone())) { "        useRemoteGateways: true\n        remotePeeringAllowGatewayTransit: true\n" } else { "" };
                s.push_str(&format!(
                    "      {{\n        remoteVirtualNetworkResourceId: {qs}.outputs.resourceId\n        allowForwardedTraffic: true\n        allowVirtualNetworkAccess: true\n{transit}        remotePeeringEnabled: true\n        remotePeeringAllowForwardedTraffic: true\n        remotePeeringAllowVirtualNetworkAccess: true\n      }}\n"
                ));
            }
        }
        s.push_str("    ]\n");
    }
    s.push_str("  }\n}\n");
    Ok(s)
}

fn nat_module(cx: &Ctx, r: &Resource, rg: &(String, String), sym: &str) -> String {
    let v2 = !param(r, "sku").eq_ignore_ascii_case("standard");
    let sku = if v2 { "StandardV2" } else { "Standard" };
    let name = cx.name("ng", r, 80);
    let mut s = header_block(r);
    if v2 {
        s.push_str(&format!("// StandardV2 NAT gateways need StandardV2 public IPs: {LEARN_NAT_V2_IP}\n"));
    }
    s.push_str(&module_head(sym, "nat-gateway", &name, rg));
    s.push_str(&format!(
        "    name: {}\n    location: {}\n    tags: tags\n    availabilityZone: -1\n    natGatewaySku: {}\n    publicIPAddresses: [\n      {{\n        name: {}\n        skuName: {}\n      }}\n    ]\n  }}\n}}\n",
        lit(&name),
        lit(&r.region),
        lit(sku),
        lit(&format!("{name}-pip")),
        lit(sku)
    ));
    s
}

fn bastion_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> Result<String, String> {
    let vnet = cx.vnet_ref(r).ok_or("Azure Bastion is not placed in a VNet of this estimate.")?;
    let sku = match param(r, "sku") {
        "" => "Standard",
        s => s,
    };
    let sym = cx.syms.make("bastion", &r.id);
    let name = cx.name("bas", r, 80);
    let mut s = header_block(r);
    s.push_str(&module_head(&sym, "bastion-host", &name, rg));
    s.push_str(&format!("    name: {}\n    location: {}\n    tags: tags\n    virtualNetworkResourceId: {vnet}\n    skuName: {}\n", lit(&name), lit(&r.region), lit(sku)));
    if sku != "Basic" {
        let units: u32 = param(r, "instances").parse().unwrap_or(2).max(2);
        s.push_str(&format!("    scaleUnits: {units}\n"));
    }
    s.push_str("  }\n}\n");
    Ok(s)
}

fn firewall_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> Result<String, String> {
    let Some(tier) = firewall_tier(r) else {
        return Err(format!("Unknown Azure Firewall tier '{}' (Basic, Standard or Premium).", param(r, "tier")));
    };
    let vnet = cx.vnet_ref(r).ok_or("Azure Firewall is not placed in a VNet of this estimate.")?;
    let home = vnet_of(cx.est, r).map(|v| v.id.clone()).unwrap_or_default();
    if let Some(first) = cx.est.resources.iter().find(|x| x.kind == "firewall" && is_hub_firewall(cx.est, cx.v, x) && vnet_of(cx.est, x).is_some_and(|v| v.id == home)) {
        if first.id != r.id {
            return Err(format!("VNet {home} already has Azure Firewall {}; an AzureFirewallSubnet holds one firewall.", first.id));
        }
    }
    let psym = cx.syms.make("fwpolicy", &r.id);
    let sym = cx.syms.make("firewall", &r.id);
    let name = cx.name("afw", r, 80);
    let pname = cx.name("afwp", r, 80);
    let mut s = header_block(r);
    let routed = cx.routes.spokes.values().any(|sp| sp.hub.firewall_id == r.id);
    let ip = cx.routes.hubs.get(&r.id).filter(|_| routed).map(|h| h.firewall_ip.clone());
    if ip.is_some() {
        s.push_str("// Spoke route tables send traffic to this firewall's private IP (see the route tables above).\n");
    } else if !cx.routes.hubs.contains_key(&r.id) {
        s.push_str("// TODO: no route tables: the VNet's AzureFirewallSubnet has no usable address range in the plan. Fix the address plan and generate again.\n");
    } else {
        s.push_str("// No spoke VNet is peered with this firewall's VNet, so no route table sends traffic through it.\n");
    }
    let rules = starter_rules(cx.est, cx.v, &cx.routes, &r.id);
    if ip.is_some() && rules.is_empty() {
        s.push_str("// WARNING: no starter rules apply, so this firewall denies all spoke traffic routed through it. Add rules before deploying.\n");
    }
    s.push_str(&module_head(&psym, "firewall-policy", &pname, rg));
    s.push_str(&format!("    name: {}\n    location: {}\n    tags: tags\n    tier: {}\n", lit(&pname), lit(&r.region), lit(tier)));
    if tier == "Basic" {
        // The module's default is Deny; Basic only alerts. https://learn.microsoft.com/azure/firewall/features-by-sku#azure-firewall-basic-features
        s.push_str("    threatIntelMode: 'Alert'\n");
    }
    s.push_str(&rule_groups(&rules));
    s.push_str("  }\n}\n\n");
    if tier == "Basic" {
        s.push_str(&format!("// Firewall Basic: the module adds the management NIC in AzureFirewallManagementSubnet and creates its public IP. That IP is billed as a Standard public IP; add it to the estimate if it is missing. Throughput is limited to 250 Mbps. {}\n", crate::values::LEARN_FIREWALL_MANAGEMENT));
    }
    s.push_str(&module_head(&sym, "azure-firewall", &name, rg));
    s.push_str(&format!(
        "    name: {}\n    location: {}\n    tags: tags\n    azureSkuTier: {}\n    virtualNetworkResourceId: {vnet}\n    firewallPolicyId: {psym}.outputs.resourceId\n",
        lit(&name),
        lit(&r.region),
        lit(tier)
    ));
    if let Some(law) = log_workspace(cx, r) {
        s.push_str(&format!("    diagnosticSettings: [\n      {{\n        workspaceResourceId: {law}.outputs.resourceId // allowed and denied traffic, for review\n      }}\n    ]\n"));
    }
    if let Some(ip) = &ip {
        s.push_str(&format!("    firewallPrivateIpAddress: {} // DEFAULT: review - first usable address (.4) of AzureFirewallSubnet; the route tables use it\n", lit(ip)));
    }
    s.push_str("  }\n}\n");
    if let Some(ip) = &ip {
        s.push_str(&format!("\n@description('True when the firewall got the private IP the route tables point to.')\noutput {sym}_privateIpMatchesRoutes bool = {sym}.outputs.privateIp == {}\n", lit(ip)));
    }
    Ok(s)
}

fn vpn_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> Result<String, String> {
    let vnet = cx.vnet_ref(r).ok_or("The VPN gateway is not placed in a VNet of this estimate.")?;
    let priced = match param(r, "sku") {
        "" => "VpnGw1AZ",
        s => s,
    };
    // The module offers Basic and the AZ SKUs only; the non-AZ SKUs map to their AZ equivalent.
    let sku = if priced == "Basic" || priced.ends_with("AZ") { priced.to_string() } else { format!("{priced}AZ") };
    let sym = cx.vpn_sym.get(&r.id).cloned().unwrap_or_else(|| cx.syms.make("vpngw", &r.id));
    let name = cx.name("vpng", r, 80);
    let mut s = header_block(r);
    if sku != priced {
        s.push_str(&format!(
            "// WARNING: priced as {}, deployed as {} (the module offers zone-redundant SKUs only). Re-price with {}.\n",
            com(priced),
            com(&sku),
            com(&sku)
        ));
    }
    // Point-to-site: Microsoft Entra ID sign-in with the Azure VPN Client (OpenVPN only).
    let mut p2s = String::new();
    if p2s_connections(r) > 0 {
        let pool = cx.v.p2s_pools.get(&r.id).cloned().unwrap_or_default();
        if sku == "Basic" {
            s.push_str("// TODO: point-to-site with Microsoft Entra ID needs OpenVPN, which the Basic SKU does not offer. Use VpnGw1AZ or higher.\n");
        } else if Cidr::parse(&pool).is_none() {
            s.push_str(&format!("// TODO: point-to-site settings left out: the client address pool '{}' is not a CIDR block.\n", com(&pool)));
        } else {
            let mark = if cx.defaults.contains(&format!("Point-to-site client pool of VPN gateway {}", r.id)) { " // DEFAULT: review" } else { "" };
            s.push_str(&format!("// Point-to-site: Microsoft Entra ID sign-in through the Azure VPN Client, Microsoft-registered app. Audience and issuer are the Azure public cloud values. {LEARN_P2S_ENTRA}\n"));
            p2s = format!(
                "    vpnClientAddressPoolPrefix: {}{mark}\n    vpnClientAadConfiguration: {{\n      aadTenant: '${{environment().authentication.loginEndpoint}}${{tenant().tenantId}}'\n      aadAudience: '{P2S_AUDIENCE}'\n      aadIssuer: 'https://sts.windows.net/${{tenant().tenantId}}/'\n      vpnAuthenticationTypes: [\n        'AAD'\n      ]\n      vpnClientProtocols: [\n        'OpenVPN'\n      ]\n    }}\n",
                lit(&pool)
            );
        }
    }
    // Site-to-site: a local network gateway for the on-premises device and an IPsec connection.
    let s2s = match s2s_state(cx.v) {
        S2s::NoRanges => {
            s.push_str("// No on-premises ranges were given, so no site-to-site connection is generated.\n");
            false
        }
        S2s::NoDevice => {
            s.push_str(&format!("// TODO: site-to-site connection to {} needs the on-premises VPN device's public IP (wizard answer).\n", com(&cx.v.onprem_ranges.join(", "))));
            false
        }
        S2s::BadDevice => {
            s.push_str(&format!("// TODO: site-to-site connection left out: '{}' is not a public IPv4 address.\n", com(&cx.v.onprem_gateway_ip)));
            false
        }
        S2s::Ready => true,
    };
    s.push_str(&module_head(&sym, "virtual-network-gateway", &name, rg));
    s.push_str(&format!(
        "    name: {}\n    location: {}\n    tags: tags\n    gatewayType: 'Vpn'\n    vpnType: 'RouteBased'\n    skuName: {}\n    virtualNetworkResourceId: {vnet}\n    clusterSettings: {{\n      clusterMode: 'activePassiveNoBgp'\n    }}\n{p2s}  }}\n}}\n",
        lit(&name),
        lit(&r.region),
        lit(&sku)
    ));
    if s2s {
        let lsym = cx.syms.make("lgw", &r.id);
        let csym = cx.syms.make("conn", &r.id);
        let lname = cx.name("lgw", r, 80);
        let cname = cx.name("con", r, 80);
        s.push_str(&format!("\n// Site-to-site to the on-premises VPN device. {LEARN_S2S}\n"));
        s.push_str(&module_head(&lsym, "local-network-gateway", &lname, rg));
        s.push_str(&format!(
            "    name: {}\n    location: {}\n    tags: tags\n    localGatewayPublicIpAddress: {}\n    localNetworkAddressSpace: {{\n      addressPrefixes: [{}]\n    }}\n  }}\n}}\n\n",
            lit(&lname),
            lit(&r.region),
            lit(&cx.v.onprem_gateway_ip),
            str_list(&cx.v.onprem_ranges)
        ));
        s.push_str(&module_head(&csym, "connection", &cname, rg));
        s.push_str(&format!(
            "    name: {}\n    location: {}\n    tags: tags\n    connectionType: 'IPsec'\n    connectionProtocol: 'IKEv2'\n    virtualNetworkGateway1: {{\n      id: {sym}.outputs.resourceId\n    }}\n    localNetworkGateway2ResourceId: {lsym}.outputs.resourceId\n    vpnSharedKey: vpnSharedKey\n  }}\n}}\n",
            lit(&cname),
            lit(&r.region)
        ));
    }
    Ok(s)
}

const LEARN_P2S_ENTRA: &str = "https://learn.microsoft.com/azure/vpn-gateway/point-to-site-entra-gateway#configure-tunnel-type-and-authentication";
/// Audience of the Microsoft-registered Azure VPN Client app in Azure public cloud (from
/// LEARN_P2S_ENTRA). Government and China clouds were not checked; the issuer below is public-cloud too.
const P2S_AUDIENCE: &str = "c632b3df-fb67-4d84-bdcf-b95ad541b5c8";
const LEARN_S2S: &str = "https://learn.microsoft.com/azure/vpn-gateway/tutorial-site-to-site-portal";

enum S2s {
    NoRanges,
    NoDevice,
    BadDevice,
    Ready,
}

fn s2s_state(v: &DeployValues) -> S2s {
    if v.onprem_ranges.is_empty() {
        S2s::NoRanges
    } else if v.onprem_gateway_ip.trim().is_empty() {
        S2s::NoDevice
    } else {
        match v.onprem_gateway_ip.trim().parse::<std::net::Ipv4Addr>() {
            Ok(ip) if is_public_ipv4(ip) => S2s::Ready,
            _ => S2s::BadDevice,
        }
    }
}

/// A globally routable IPv4 address: not private, shared (carrier-grade NAT, 100.64.0.0/10),
/// loopback, link-local, documentation, benchmarking (198.18.0.0/15), reserved (240.0.0.0/4) or
/// multicast. IANA special-purpose registry: https://www.iana.org/assignments/iana-ipv4-special-registry
pub(crate) fn is_public_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let o = ip.octets();
    let special = ip.is_private()
        || ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || o[0] == 0
        || (o[0] == 100 && (64..128).contains(&o[1]))
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
        || o[0] >= 240;
    !special
}

/// True when the file gets a site-to-site connection, so it needs the shared key parameter: a
/// gateway that is generated (in a VNet of the estimate, with a resource group) and a ready device.
fn uses_s2s(est: &Estimate, v: &DeployValues) -> bool {
    est.resources.iter().any(|r| r.kind == "vpn-gateway" && vnet_of(est, r).is_some() && !r.environment.trim().is_empty() && !r.region.trim().is_empty()) && matches!(s2s_state(v), S2s::Ready)
}

fn pip_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> String {
    let sym = cx.syms.make("pip", &r.id);
    let name = cx.name("pip", r, 76);
    let tier = if param(r, "sku") == "global" { "Global" } else { "Regional" };
    let qty = r.quantity.max(1);
    let mut s = header_block(r);
    s.push_str(&format!(
        "module {sym} {} = [for i in range(0, {qty}): {{\n  name: '{}-${{i}}-deploy'\n  scope: resourceGroup({})\n  dependsOn: [\n    {}\n  ]\n  params: {{\n    name: '{}-${{i}}'\n    location: {}\n    tags: tags\n    skuName: 'Standard'\n    skuTier: {}\n{}  }}\n}}]\n",
        avm("public-ip-address"),
        deployment_name(&name),
        lit(&rg.1),
        rg.0,
        name,
        lit(&r.region),
        lit(tier),
        if cx.ddos_ip.contains(&r.id) { "    ddosSettings: {
      protectionMode: 'Enabled'
    }
" } else { "" }
    ));
    s
}

fn os_disk(r: &Resource, vmss: bool) -> (String, bool) {
    let zrs = param(r, "osDiskRedundancy") == "ZRS";
    let create = if vmss { "fromImage" } else { "FromImage" };
    match disk(param(r, "osDisk"), zrs) {
        Some((ty, size)) => (format!("    osDisk: {{\n      createOption: '{create}'\n      caching: 'ReadWrite'\n      diskSizeGB: {size}\n      managedDisk: {{\n        storageAccountType: {}\n      }}\n    }}\n", lit(&ty)), false),
        None => (
            format!("    osDisk: {{ // DEFAULT: review (no OS disk tier in the estimate)\n      createOption: '{create}'\n      caching: 'ReadWrite'\n      managedDisk: {{\n        storageAccountType: 'Premium_LRS'\n      }}\n    }}\n"),
            true,
        ),
    }
}

fn credentials(cx: &Ctx, windows: bool) -> String {
    let mut s = String::from("    adminUsername: adminUsername\n    adminPassword: adminPassword\n");
    if !windows && !cx.v.ssh_public_key.is_empty() {
        s.push_str("    disablePasswordAuthentication: false\n    publicKeys: [\n      {\n        path: '/home/${adminUsername}/.ssh/authorized_keys'\n        keyData: sshPublicKey\n      }\n    ]\n");
    }
    s
}

fn vm_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> Result<String, String> {
    let subnet = cx.subnet_ref(r).ok_or("The VM is not placed in a subnet of a VNet in this estimate.")?;
    let windows = param(r, "os").eq_ignore_ascii_case("windows");
    let size = match param(r, "sku") {
        "" => return Err("The VM has no size.".into()),
        s => s.to_string(),
    };
    let sym = cx.syms.make("vm", &r.id);
    // Windows computer names are at most 15 characters.
    let name = cx.name("vm", r, if windows { 15 } else { 60 });
    let qty = r.quantity.max(1);
    let (disk_text, _) = os_disk(r, false);
    let mut s = header_block(r);
    s.push_str(&format!(
        "module {sym} {} = [for i in range(0, {qty}): {{\n  name: '{}-${{i}}-deploy'\n  scope: resourceGroup({})\n  dependsOn: [\n    {}\n  ]\n  params: {{\n",
        avm("virtual-machine"),
        cx.name("vm", r, 50),
        lit(&rg.1),
        rg.0
    ));
    // `name` is a slug (letters, digits, hyphens), so it is safe inside a quoted interpolation.
    let vm_name = if qty > 1 { format!("'{}${{i}}'", name.chars().take(if windows { 13 } else { 58 }).collect::<String>()) } else { lit(&name) };
    s.push_str(&format!("    name: {vm_name}\n    location: {}\n    tags: tags\n    vmSize: {}\n    osType: {}\n", lit(&r.region), lit(&size), lit(if windows { "Windows" } else { "Linux" })));
    s.push_str(&image(windows));
    s.push_str(&disk_text);
    s.push_str(&credentials(cx, windows));
    s.push_str(&format!(
        "    availabilityZone: -1\n    nicConfigurations: [\n      {{\n        nicSuffix: '-nic01'\n        ipConfigurations: [\n          {{\n            name: 'ipconfig01'\n            subnetResourceId: {subnet}\n          }}\n        ]\n      }}\n    ]\n  }}\n}}]\n"
    ));
    Ok(s)
}

fn vmss_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> Result<String, String> {
    let subnet = cx.subnet_ref(r).ok_or("The scale set is not placed in a subnet of a VNet in this estimate.")?;
    let windows = param(r, "os").eq_ignore_ascii_case("windows");
    let size = match param(r, "sku") {
        "" => return Err("The scale set has no size.".into()),
        s => s.to_string(),
    };
    let sym = cx.syms.make("vmss", &r.id);
    let name = cx.name("vmss", r, 64);
    let (disk_text, _) = os_disk(r, true);
    let mut s = header_block(r);
    s.push_str(&module_head(&sym, "virtual-machine-scale-set", &name, rg));
    s.push_str(&format!(
        "    name: {}\n    location: {}\n    tags: tags\n    skuName: {}\n    skuCapacity: {}\n    osType: {}\n    vmNamePrefix: {}\n",
        lit(&name),
        lit(&r.region),
        lit(&size),
        r.quantity.max(1),
        lit(if windows { "Windows" } else { "Linux" }),
        lit(&slug(&r.name, 9).replace('-', ""))
    ));
    s.push_str(&image(windows));
    s.push_str(&disk_text);
    s.push_str(&credentials(cx, windows));
    s.push_str(&format!(
        "    nicConfigurations: [\n      {{\n        nicSuffix: '-nic01'\n        ipConfigurations: [\n          {{\n            name: 'ipconfig01'\n            properties: {{\n              subnet: {{\n                id: {subnet}\n              }}\n            }}\n          }}\n        ]\n      }}\n    ]\n  }}\n}}\n"
    ));
    Ok(s)
}

fn sql_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> String {
    let sym = cx.syms.make("sql", &r.id);
    let base = cx.name("sql", r, 48);
    let vcores: u32 = param(r, "vcores").parse().unwrap_or(2);
    let zr = matches!(param(r, "zoneRedundant"), "yes" | "true" | "1");
    let gb: u64 = param(r, "storageGb").parse::<u64>().unwrap_or(32).max(1);
    let license = if param(r, "license") == "hybrid-benefit" { "BasePrice" } else { "LicenseIncluded" };
    let pe = pe_param(cx, &r.id);
    let pna = if pe.is_empty() { "" } else { "    publicNetworkAccess: 'Disabled'\n" };
    let mut s = header_block(r);
    s.push_str("// SQL server names are global: a short hash of the subscription keeps them unique.\n");
    s.push_str(&module_head(&sym, "sql-server", &base, rg));
    s.push_str(&format!(
        "    name: take('{base}-${{uniqueString(subscription().id, {})}}', 63)\n    location: {}\n    tags: tags\n    administratorLogin: sqlAdminLogin\n    administratorLoginPassword: sqlAdminPassword\n    minimalTlsVersion: '1.2'\n{pna}    databases: [\n      {{\n        name: {}\n        availabilityZone: -1\n        zoneRedundant: {zr}\n        licenseType: '{license}'\n        maxSizeBytes: {}\n        sku: {{\n          name: 'GP_Gen5'\n          tier: 'GeneralPurpose'\n          family: 'Gen5'\n          capacity: {vcores}\n        }}\n      }}\n    ]\n{pe}  }}\n}}\n",
        lit(&r.id),
        lit(&r.region),
        lit(&format!("sqldb-{}", slug(&r.name, 60))),
        gb.saturating_mul(1024 * 1024 * 1024)
    ));
    s
}

fn kv_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> String {
    let sym = cx.syms.make("kv", &r.id);
    let sku = if param(r, "tier").eq_ignore_ascii_case("premium") { "premium" } else { "standard" };
    let prefix: String = cx.v.prefix.chars().take(8).collect();
    let pe = pe_param(cx, &r.id);
    let pna = if pe.is_empty() { "" } else { "    publicNetworkAccess: 'Disabled'\n" };
    let mut s = header_block(r);
    s.push_str("// Key Vault names are global and at most 24 characters: prefix plus a short hash.\n");
    s.push_str(&module_head(&sym, "key-vault", &format!("kv-{}", cx.name("kv", r, 40)), rg));
    s.push_str(&format!(
        "    name: take('kv{prefix}${{uniqueString(subscription().id, {})}}', 24)\n    location: {}\n    tags: tags\n    sku: '{sku}'\n    enableRbacAuthorization: true\n{pna}{pe}  }}\n}}\n",
        lit(&r.id),
        lit(&r.region)
    ));
    s
}

/// App Configuration: one store per unit of quantity. Replicas are a TODO: the estimate gives a
/// count but not the regions, and the module needs a location for each.
fn app_config_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> Result<String, String> {
    let sku = match param(r, "tier").to_ascii_lowercase().as_str() {
        "free" => "Free",
        "developer" => "Developer",
        "" | "standard" => "Standard",
        "premium" => "Premium",
        x => return Err(format!("Unknown App Configuration tier '{x}'.")),
    };
    let sym = cx.syms.make("appcs", &r.id);
    let base = cx.name("appcs", r, 36);
    let qty = r.quantity.max(1);
    let mut s = header_block(r);
    s.push_str("// App Configuration store names are global (5-50 chars): a short hash keeps them unique.\n");
    let replicas = param(r, "replicas").trim();
    match replicas.parse::<u32>() {
        Ok(0) => {}
        Ok(n) if sku == "Free" || sku == "Developer" => s.push_str(&format!(
            "// TODO: the estimate prices {n} replica(s), but geo-replication is not available in the {sku} tier. Use Standard or Premium ({LEARN_APPCS_REPLICAS}).\n"
        )),
        Ok(n) => s.push_str(&format!(
            "// TODO: the estimate prices {n} extra replica(s) per store. Add replicaLocations: [ {{ replicaLocation: '<region>' }} ] with one entry per replica; the estimate does not say which regions ({LEARN_APPCS_REPLICAS}).\n"
        )),
        Err(_) if replicas.is_empty() => {}
        Err(_) => s.push_str("// TODO: the estimate's replica count is not a whole number; no replicas generated.\n"),
    }
    if sku == "Premium" {
        s.push_str(&format!("// Premium includes one replica in its price; it is still created through replicaLocations ({LEARN_APPCS_REPLICAS}).\n"));
    }
    let deploy = deployment_name(&format!("appcs-{base}"));
    let (head, name, tail) = if qty > 1 {
        (format!("module {sym} {} = [for i in range(0, {qty}): {{\n  name: '{deploy}-${{i}}'\n", avm("app-configuration")), format!("take('{base}-${{i}}-${{uniqueString(subscription().id, {})}}', 50)", lit(&r.id)), "}]\n")
    } else {
        (format!("module {sym} {} = {{\n  name: {}\n", avm("app-configuration"), lit(&deploy)), format!("take('{base}-${{uniqueString(subscription().id, {})}}', 50)", lit(&r.id)), "}\n")
    };
    s.push_str(&head);
    s.push_str(&format!("  scope: resourceGroup({})\n  dependsOn: [\n    {}\n  ]\n  params: {{\n", lit(&rg.1), rg.0));
    s.push_str(&format!("    name: {name}\n    location: {}\n    tags: tags\n    sku: '{sku}'\n    disableLocalAuth: true\n  }}\n", lit(&r.region)));
    s.push_str(tail);
    Ok(s)
}

fn law_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> String {
    let sym = cx.law_sym[&r.id].clone();
    let name = cx.name("log", r, 63);
    let mut s = header_block(r);
    s.push_str(&module_head(&sym, "log-analytics", &name, rg));
    let sku = match cx.v.law_tiers.get(&r.id) {
        Some(&n) if n <= LAW_MODULE_MAX_TIER => format!(
            "    skuName: 'CapacityReservation' // the estimate prices the {n} GB/day commitment tier: 31-day minimum ({LEARN_LAW_TIER})\n    skuCapacityReservationLevel: {n}\n"
        ),
        Some(&n) => format!(
            "    // TODO: the estimate prices the {n} GB/day commitment tier, but this module accepts at most {LAW_MODULE_MAX_TIER} GB/day. After deploying, set the tier in the portal (Usage and estimated costs) or on the workspace's sku ({LEARN_LAW_TIER}).\n    skuName: 'PerGB2018'\n"
        ),
        None => "    skuName: 'PerGB2018'\n".to_string(),
    };
    // Only parsed integers reach the file: page input never becomes Bicep text here.
    let days = |k: &str| r.params.get(k).and_then(|v| v.trim().parse::<u32>().ok());
    let analytics = days("retentionDays").filter(|d| (4..=730).contains(d));
    let retention = match (r.params.get("retentionDays").map(|v| v.trim()), analytics) {
        (None | Some("" | "0" | "31"), _) => "    dataRetention: 30 // 31 days are included in ingestion; longer retention costs extra\n".to_string(),
        (_, Some(d)) => format!("    dataRetention: {d} // the estimate prices {d} days of analytics retention ({LEARN_LAW_RETENTION})\n"),
        (Some(_), None) => "    // TODO: the estimate's analytics retention is not 4 to 730 days; set dataRetention.\n    dataRetention: 30\n".to_string(),
    };
    let long = match days("totalRetentionDays").filter(|&t| t > analytics.unwrap_or(31) && t <= 4383) {
        Some(t) => format!(
            "    // TODO: the estimate prices {t} days of total retention (long-term after analytics). Total retention is set per table: add each table you keep to `tables` with totalRetentionInDays: {t} ({LEARN_LAW_RETENTION}).\n"
        ),
        None => String::new(),
    };
    s.push_str(&format!("    name: {}\n    location: {}\n    tags: tags\n{sku}{retention}{long}  }}\n}}\n", lit(&name), lit(&r.region)));
    s
}

const LEARN_APPCS_REPLICAS: &str = "https://learn.microsoft.com/azure/azure-app-configuration/concept-geo-replication";
const LEARN_LAW_RETENTION: &str = "https://learn.microsoft.com/azure/azure-monitor/logs/data-retention-configure";

/// AVM operational-insights/workspace 0.16.2 limits skuCapacityReservationLevel to 100-5000.
const LAW_MODULE_MAX_TIER: u32 = 5000;
const LEARN_LAW_TIER: &str = "https://learn.microsoft.com/azure/azure-monitor/logs/change-pricing-tier";

fn bicepparam(est: &Estimate, v: &DeployValues) -> String {
    let mut s = String::from("using './main.bicep'\n\n// Secrets come from environment variables at deploy time and are never written here.\n// Set them first (see README.md): building this file without them fails.\n");
    let mark = |what: &str| if v.defaults_used.iter().any(|d| d == what) { " // DEFAULT: review" } else { "" };
    if uses_vm(est) {
        s.push_str(&format!("param adminUsername = {}{}\n", lit(&v.admin_user), mark("VM admin user name")));
        s.push_str("param adminPassword = readEnvironmentVariable('AZPRICE_VM_ADMIN_PASSWORD')\n");
        if !v.ssh_public_key.is_empty() {
            s.push_str(&format!("param sshPublicKey = {}\n", lit(&v.ssh_public_key)));
        }
    }
    if uses_sql(est) {
        s.push_str(&format!("param sqlAdminLogin = {}{}\n", lit(&v.sql_admin_login), mark("SQL admin login")));
        s.push_str("param sqlAdminPassword = readEnvironmentVariable('AZPRICE_SQL_ADMIN_PASSWORD')\n");
    }
    if uses_s2s(est, v) {
        s.push_str("param vpnSharedKey = readEnvironmentVariable('AZPRICE_VPN_SHARED_KEY')\n");
    }
    s
}

/// The region goes into a command the user copies into a shell, and an imported design can set
/// it to any text. Only a plain region name is written.
fn shell_region(region: &str) -> &str {
    if !region.is_empty() && region.chars().all(|c| c.is_ascii_alphanumeric()) {
        region
    } else {
        "<region>"
    }
}

fn readme(est: &Estimate, v: &DeployValues) -> String {
    let loc = shell_region(v.resource_groups.first().map(|g| g.region.as_str()).unwrap_or("eastus2"));
    let mut s = format!("# Bicep build: {}\n\nGenerated by the Cost Estimator for Azure from estimate `{}`. The cost estimate is in the comment at the top of `main.bicep`.\n\n", com(&est.name), com(&est.id));
    s.push_str("## Before you deploy\n\n1. Read every line marked `DEFAULT: review` and every `TODO` in `main.bicep`.\n2. Sign in: `az login`, then `az account set --subscription <subscription id>`.\n");
    let mut n = 3;
    if uses_vm(est) {
        s.push_str(&format!("{n}. Set the VM admin password (12 or more characters) for this shell only: `$env:AZPRICE_VM_ADMIN_PASSWORD = Read-Host -AsSecureString | ConvertFrom-SecureString -AsPlainText` in PowerShell 7.\n"));
        n += 1;
    }
    if uses_sql(est) {
        s.push_str(&format!("{n}. Set the SQL admin password the same way in `AZPRICE_SQL_ADMIN_PASSWORD`.\n"));
        n += 1;
    }
    if uses_s2s(est, v) {
        s.push_str(&format!("{n}. Set the site-to-site VPN shared key (the one configured on the on-premises device) the same way in `AZPRICE_VPN_SHARED_KEY`.\n"));
    }
    s.push_str(&format!(
        "\n## Preview, then deploy\n\nRun from this folder:\n\n```\naz deployment sub what-if --location {loc} --template-file main.bicep --parameters main.bicepparam\naz deployment sub create  --location {loc} --template-file main.bicep --parameters main.bicepparam\n```\n\nDeploying creates billable resources in the selected subscription.\n"
    ));
    s
}

// ===== Task 016: private endpoints, storage, disks, DNS

/// Private link facts per target kind: (subresource / service, private DNS zone name as a Bicep
/// expression). Host suffixes come from `environment()` so the names suit every Azure cloud; in
/// Azure public they are privatelink.database.windows.net, privatelink.vaultcore.azure.net and
/// privatelink.blob.core.windows.net. https://learn.microsoft.com/azure/private-link/private-endpoint-dns#commercial
fn private_link(kind: &str) -> Option<(&'static str, &'static str)> {
    match kind {
        "sql-database" => Some(("sqlServer", "'privatelink${environment().suffixes.sqlServerHostname}'")),
        "key-vault" => Some(("vault", "'privatelink.vaultcore.azure.net'")),
        "storage-blob" => Some(("blob", "'privatelink.blob.${environment().suffixes.storage}'")),
        _ => None,
    }
}
const LEARN_PE_DNS: &str = "https://learn.microsoft.com/azure/private-link/private-endpoint-dns";

/// One private endpoint a target module creates through its `privateEndpoints` parameter.
#[derive(Clone)]
struct Endpoint {
    subnet: String,
    service: &'static str,
    zone_sym: String,
    /// The endpoint's own region (its VNet's); the target may be in another region.
    region: String,
}

/// Plans the private endpoints: which target each estimate endpoint serves, and one private DNS
/// zone per environment and service, linked to that environment's VNets. Returns the zone modules.
fn plan_private_endpoints(cx: &mut Ctx) -> String {
    let mut zones: BTreeMap<(String, &'static str), (String, (String, String))> = BTreeMap::new();
    let mut pes: Vec<&Resource> = cx.est.resources.iter().filter(|r| r.kind == "private-endpoint").collect();
    pes.sort_by(|a, b| a.id.cmp(&b.id));
    for pe in pes {
        let Some(subnet) = cx.subnet_ref(pe) else {
            cx.pe_note.insert(pe.id.clone(), "TODO: not generated. The private endpoint is not placed in a subnet of a VNet in this estimate.".into());
            continue;
        };
        let Some(rg) = cx.rg(pe).cloned() else {
            cx.pe_note.insert(pe.id.clone(), "TODO: not generated. The private endpoint has no environment or region, so it has no resource group.".into());
            continue;
        };
        let linked: Vec<&Resource> = pe.connects_to.iter().filter_map(|id| cx.est.resources.iter().find(|r| &r.id == id)).filter(|r| private_link(&r.kind).is_some()).collect();
        let inferred = linked.is_empty();
        let mut targets: Vec<&Resource> = if inferred {
            cx.est.resources.iter().filter(|r| private_link(&r.kind).is_some() && r.environment == pe.environment && r.region == pe.region).collect()
        } else {
            linked
        };
        targets.sort_by(|a, b| a.id.cmp(&b.id));
        if targets.is_empty() {
            cx.pe_note.insert(pe.id.clone(), "TODO: not generated. No SQL database, Key Vault or Blob storage in this environment and region to connect to; link the endpoint to its target (connectsTo).".into());
            continue;
        }
        for t in &targets {
            let (service, zone) = private_link(&t.kind).expect("filtered");
            let key = (pe.environment.clone(), zone);
            if !zones.contains_key(&key) {
                let sym = cx.syms.make("pdns", &format!("{}_{}", pe.environment, service));
                zones.insert(key.clone(), (sym, rg.clone()));
            }
            let zone_sym = zones[&key].0.clone();
            cx.pe_for.entry(t.id.clone()).or_default().push(Endpoint { subnet: subnet.clone(), service, zone_sym, region: pe.region.clone() });
        }
        let names = targets.iter().map(|t| t.id.as_str()).collect::<Vec<_>>().join(", ");
        let mut note = if inferred {
            format!("DEFAULT: review - the endpoint names no target, so it serves every SQL database, Key Vault and Blob storage in {} / {}: {}.", pe.environment, pe.region, names)
        } else {
            format!("Serves {names}.")
        };
        let qty = pe.quantity.max(1) as usize;
        if qty != targets.len() {
            note.push_str(&format!(" WARNING: the estimate prices {qty} endpoint(s); this file creates {}. Re-price or link the missing targets.", targets.len()));
        }
        note.push_str(" Each target module creates its endpoint and turns public network access off.");
        cx.pe_note.insert(pe.id.clone(), note);
    }

    let mut s = String::new();
    if !zones.is_empty() {
        s.push_str(&format!("\n// ----- Private DNS zones for private endpoints, one per environment and service. {LEARN_PE_DNS}\n"));
    }
    for ((env, zone), (sym, rg)) in &zones {
        s.push_str(&module_head(sym, "private-dns-zone", &deployment_name(&slug(&format!("pdns-{env}-{sym}"), 80)), rg));
        s.push_str(&format!("    name: {zone}\n    location: 'global'\n    tags: tags\n"));
        s.push_str(&vnet_links(cx, env));
        s.push_str("  }\n}\n");
    }
    s
}

/// `virtualNetworkLinks` to every generated VNet of an environment (no auto-registration).
fn vnet_links(cx: &Ctx, env: &str) -> String {
    let links: Vec<String> = cx
        .est
        .resources
        .iter()
        .filter(|r| r.kind == "vnet" && r.environment == env && cx.rg(r).is_some())
        .filter_map(|r| cx.vnet_sym.get(&r.id))
        .map(|sym| format!("      {{\n        virtualNetworkResourceId: {sym}.outputs.resourceId\n        registrationEnabled: false\n      }}\n"))
        .collect();
    if links.is_empty() {
        return String::new();
    }
    format!("    virtualNetworkLinks: [\n{}    ]\n", links.concat())
}

/// The `privateEndpoints` parameter of a target module, or nothing.
fn pe_param(cx: &Ctx, target: &str) -> String {
    let Some(list) = cx.pe_for.get(target) else { return String::new() };
    let mut s = String::from("    privateEndpoints: [\n");
    for e in list {
        s.push_str(&format!(
            "      {{\n        location: {}\n        subnetResourceId: {}\n        service: '{}'\n        privateDnsZoneGroup: {{\n          privateDnsZoneGroupConfigs: [\n            {{\n              privateDnsZoneResourceId: {}.outputs.resourceId\n            }}\n          ]\n        }}\n      }}\n",
            lit(&e.region),
            e.subnet,
            e.service,
            e.zone_sym
        ));
    }
    s.push_str("    ]\n");
    s
}

fn pe_comment(cx: &Ctx, r: &Resource) -> String {
    let note = cx.pe_note.get(&r.id).cloned().unwrap_or_else(|| "TODO: not generated.".into());
    format!("{}// {}\n", header_block(r), com(&note))
}

/// Blob storage: a StorageV2 account per unit of quantity.
fn storage_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> Result<String, String> {
    let red = match param(r, "redundancy") {
        "" | "LRS" => "Standard_LRS",
        "ZRS" => "Standard_ZRS",
        "GRS" => "Standard_GRS",
        "RA-GRS" => "Standard_RAGRS",
        "GZRS" => "Standard_GZRS",
        "RA-GZRS" => "Standard_RAGZRS",
        x => return Err(format!("Unknown storage redundancy '{x}'.")),
    };
    let tier = match param(r, "accessTier") {
        "" | "Hot" => "Hot",
        "Cool" => "Cool",
        x => return Err(format!("Unknown access tier '{x}'.")),
    };
    let sym = cx.syms.make("st", &r.id);
    let prefix: String = cx.v.prefix.chars().take(8).collect();
    let qty = r.quantity.max(1);
    let pe = pe_param(cx, &r.id);
    let mut s = header_block(r);
    s.push_str("// Storage account names are global, lowercase and at most 24 characters: prefix plus a short hash.\n");
    let deploy = deployment_name(&format!("st-{}", cx.name("st", r, 40)));
    let (head, name, tail) = if qty > 1 {
        (format!("module {sym} {} = [for i in range(0, {qty}): {{\n  name: '{deploy}-${{i}}'\n", avm("storage-account")), format!("take('st{prefix}${{i}}${{uniqueString(subscription().id, {})}}', 24)", lit(&r.id)), "}]\n")
    } else {
        (format!("module {sym} {} = {{\n  name: {}\n", avm("storage-account"), lit(&deploy)), format!("take('st{prefix}${{uniqueString(subscription().id, {})}}', 24)", lit(&r.id)), "}\n")
    };
    s.push_str(&head);
    s.push_str(&format!("  scope: resourceGroup({})\n  dependsOn: [\n    {}\n  ]\n  params: {{\n", lit(&rg.1), rg.0));
    s.push_str(&format!(
        "    name: {name}\n    location: {}\n    tags: tags\n    kind: 'StorageV2'\n    skuName: '{red}'\n    accessTier: '{tier}'\n    allowBlobPublicAccess: false\n    minimumTlsVersion: 'TLS1_2'\n",
        lit(&r.region)
    ));
    if !pe.is_empty() {
        s.push_str("    publicNetworkAccess: 'Disabled'\n");
        s.push_str(&pe);
    }
    s.push_str("  }\n");
    s.push_str(tail);
    Ok(s)
}

/// A managed data disk per unit of quantity, not attached (the estimate does not say to which VM).
fn disk_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> Result<String, String> {
    let zrs = param(r, "redundancy") == "ZRS";
    let (sku, gb) = disk(param(r, "tier"), zrs).ok_or_else(|| format!("Unknown disk tier '{}'.", param(r, "tier")))?;
    if sku == "StandardSSD_ZRS" {
        return Err("The AVM disk module does not offer Standard SSD ZRS; use LRS or a Premium SSD.".into());
    }
    let sym = cx.syms.make("disk", &r.id);
    let name = cx.name("disk", r, 76);
    let qty = r.quantity.max(1);
    let mut s = header_block(r);
    let vm = r.connects_to.iter().find(|id| cx.est.resources.iter().any(|x| &x.id == *id && matches!(x.kind.as_str(), "vm" | "vmss")));
    match vm {
        Some(vm) => s.push_str(&format!("// TODO: attach to {} (add it to that VM's dataDisks); the disk is created on its own.\n", com(vm))),
        None => s.push_str("// TODO: attach to a VM; the estimate does not say which, so the disk is created on its own.\n"),
    }
    s.push_str(&format!(
        "module {sym} {} = [for i in range(0, {qty}): {{\n  name: '{}-${{i}}-deploy'\n  scope: resourceGroup({})\n  dependsOn: [\n    {}\n  ]\n  params: {{\n    name: '{}-${{i}}'\n    location: {}\n    tags: tags\n    sku: '{sku}'\n    diskSizeGB: {gb}\n    availabilityZone: -1 // DEFAULT: review - no zone; pin one to match the VM's zone\n  }}\n}}]\n",
        avm("disk"),
        deployment_name(&name),
        lit(&rg.1),
        rg.0,
        name,
        lit(&r.region)
    ));
    Ok(s)
}

/// Public or private DNS zones; the names are a wizard answer.
fn dns_zone_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> Result<String, String> {
    let names = cx.v.dns_zones.get(&r.id).cloned().unwrap_or_default();
    if names.is_empty() {
        return Err("No zone names were given in the wizard, so no zone is created.".into());
    }
    let private = param(r, "type") == "private";
    let mut s = header_block(r);
    let qty = r.quantity.max(1) as usize;
    if qty != names.len() {
        s.push_str(&format!("// WARNING: the estimate prices {qty} zone(s); the wizard named {}. Re-price.\n", names.len()));
    }
    if private {
        s.push_str("// Private zones are linked to every VNet of this environment, with no auto-registration.\n");
    }
    for (i, n) in names.iter().enumerate() {
        let sym = cx.syms.make("dns", &format!("{}_{i}", r.id));
        let module = if private { "private-dns-zone" } else { "dns-zone" };
        s.push_str(&module_head(&sym, module, &deployment_name(&slug(&format!("dns-{}-{n}", r.id), 80)), rg));
        s.push_str(&format!("    name: {}\n    location: 'global'\n    tags: tags\n", lit(n)));
        if private {
            s.push_str(&vnet_links(cx, &r.environment));
        }
        s.push_str("  }\n}\n");
    }
    Ok(s)
}

/// Private DNS Resolver: endpoints in their own delegated subnets (planned in values.rs).
fn resolver_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> Result<String, String> {
    let vnet = cx.vnet_ref(r).ok_or("The Private DNS Resolver is not placed in a VNet of this estimate.")?;
    let home = vnet_of(cx.est, r).map(|v| v.id.clone()).unwrap_or_default();
    let plan = cx.v.vnets.iter().find(|p| p.resource_id == home).ok_or("The resolver's VNet has no address plan.")?;
    let vsym = cx.vnet_sym.get(&home).cloned().ok_or("The resolver's VNet is not generated.")?;
    let sym = cx.syms.make("dnsr", &r.id);
    let name = cx.name("dnspr", r, 80);
    let mut s = header_block(r);
    s.push_str(&format!("// Inbound and outbound endpoints each need their own subnet delegated to Microsoft.Network/dnsResolvers. {LEARN_RESOLVER}\n"));
    if count(r, "rulesets") > 0 {
        s.push_str("// TODO: DNS forwarding rulesets need the domains and target DNS servers; add them by hand.\n");
    }
    s.push_str(&module_head(&sym, "dns-resolver", &name, rg));
    s.push_str(&format!("    name: {}\n    location: {}\n    tags: tags\n    virtualNetworkResourceId: {vnet}\n", lit(&name), lit(&r.region)));
    for (kind, key) in [("inbound", "inboundEndpoints"), ("outbound", "outboundEndpoints")] {
        let subs: Vec<usize> = plan.subnets.iter().enumerate().filter(|(_, sn)| sn.name.starts_with(&format!("snet-dns-{kind}-")) && is_resolver_subnet(cx.est, &plan.resource_id, &sn.name)).map(|(i, _)| i).collect();
        if subs.is_empty() {
            continue;
        }
        s.push_str(&format!("    {key}: [\n"));
        for (n, i) in subs.iter().enumerate() {
            s.push_str(&format!("      {{\n        name: {}\n        subnetResourceId: {vsym}.outputs.subnetResourceIds[{i}]\n      }}\n", lit(&format!("{name}-{kind}-{}", n + 1))));
        }
        s.push_str("    ]\n");
    }
    s.push_str("  }\n}\n");
    Ok(s)
}
const LEARN_RESOLVER: &str = "https://learn.microsoft.com/azure/dns/dns-private-resolver-overview#subnet-restrictions";

fn count(r: &Resource, key: &str) -> u32 {
    crate::values::count_or(r, key, 0)
}

// ===== Task 017: load balancers, Front Door, DDoS

/// A subnet planned for a Private DNS Resolver endpoint (`snet-dns-inbound-N` or
/// `snet-dns-outbound-N`) in a VNet that holds a resolver. Other subnets that happen to start
/// with `snet-dns-` keep their routes and get no delegation.
fn is_resolver_subnet(est: &Estimate, vnet_id: &str, name: &str) -> bool {
    let planned = ["snet-dns-inbound-", "snet-dns-outbound-"].iter().any(|p| name.strip_prefix(p).is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())));
    planned && est.resources.iter().any(|r| r.kind == "private-dns-resolver" && vnet_of(est, r).is_some_and(|v| v.id == vnet_id))
}

const LEARN_GATEWAY_TRANSIT: &str = "https://learn.microsoft.com/azure/firewall/firewall-multi-hub-spoke#single-region-hub-and-spoke-architecture";
const LEARN_DDOS_PRICING: &str = "https://learn.microsoft.com/azure/ddos-protection/ddos-pricing-guide";
const LEARN_DDOS_IP: &str = "https://learn.microsoft.com/azure/ddos-protection/manage-ddos-protection-powershell-ip#enable-ddos-ip-protection-for-a-public-ip-address";
const LEARN_DDOS_PLAN: &str = "https://learn.microsoft.com/azure/ddos-protection/manage-ddos-protection-bicep";
const LEARN_FD_WAF: &str = "https://learn.microsoft.com/azure/web-application-firewall/afds/waf-front-door-custom-rules-powershell#add-a-managed-default-rule-set";
const LEARN_GLOBAL_LB: &str = "https://learn.microsoft.com/azure/load-balancer/cross-region-overview";

/// DDoS planning before any module is written: which environment's VNets join a Network
/// Protection plan, and which public IPs get IP Protection.
fn plan_ddos(cx: &mut Ctx) {
    let est = cx.est;
    let mut plans: Vec<&Resource> = est.resources.iter().filter(|r| r.kind == "ddos-network-protection" && cx.rg(r).is_some()).collect();
    plans.sort_by(|a, b| a.id.cmp(&b.id));
    for p in plans {
        if cx.ddos_plan.contains_key(&p.environment) {
            continue; // ddos_module reports the second plan
        }
        let sym = cx.syms.make("ddos", &p.id);
        cx.ddos_plan.insert(p.environment.clone(), (p.id.clone(), sym));
    }
    let ips: Vec<&Resource> = est.resources.iter().filter(|r| r.kind == "ddos-ip-protection").collect();
    for d in ips {
        let linked: Vec<&Resource> = d.connects_to.iter().filter_map(|id| est.resources.iter().find(|r| &r.id == id && r.kind == "public-ip")).collect();
        let qty = d.quantity.max(1);
        let note = if let Some((plan, _)) = cx.ddos_plan.get(&d.environment) {
            format!("WARNING: {} also has DDoS Network Protection plan {plan}, which covers the public IPs of resources in its VNets, so IP Protection is not turned on here. Azure bills one tier per IP, not both: remove one from the estimate and re-price. {LEARN_DDOS_PRICING}", d.environment)
        } else if !linked.is_empty() {
            let n: u32 = linked.iter().map(|r| r.quantity.max(1)).sum();
            let mut s = format!("IP Protection is turned on for {}.", linked.iter().map(|r| r.id.as_str()).collect::<Vec<_>>().join(", "));
            if n != qty {
                s.push_str(&format!(" WARNING: the estimate prices {qty} protected IP(s); those public IP resources hold {n}. Re-price."));
            }
            for r in &linked {
                cx.ddos_ip.insert(r.id.clone());
            }
            s
        } else {
            let same: Vec<&Resource> = est.resources.iter().filter(|r| r.kind == "public-ip" && r.environment == d.environment).collect();
            let n: u32 = same.iter().map(|r| r.quantity.max(1)).sum();
            if !same.is_empty() && n == qty {
                for r in &same {
                    cx.ddos_ip.insert(r.id.clone());
                }
                format!("DEFAULT: review - no public IP is linked, and the {} public IP(s) of {} match the priced count, so IP Protection is turned on for all of them: {}.", n, d.environment, same.iter().map(|r| r.id.as_str()).collect::<Vec<_>>().join(", "))
            } else {
                format!("TODO: the estimate prices {qty} protected IP(s) but links no public IP resource. Link them (connectsTo), or set ddosSettings protectionMode 'Enabled' on the right public IPs by hand (firewall, Bastion and gateway IPs are created by their modules).")
            }
        };
        cx.ddos_note.insert(d.id.clone(), note);
    }
}

fn ddos_ip_comment(cx: &Ctx, r: &Resource) -> String {
    let note = cx.ddos_note.get(&r.id).cloned().unwrap_or_default();
    format!("{}// {} {LEARN_DDOS_IP}\n", header_block(r), com(&note))
}

/// A DDoS Network Protection plan; the environment's VNets point to it.
fn ddos_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> Result<String, String> {
    let Some((owner, sym)) = cx.ddos_plan.get(&r.environment).cloned() else {
        return Err("No DDoS plan symbol (no resource group).".into());
    };
    if owner != r.id {
        return Err(format!("Environment {} already has DDoS plan {owner}; one plan covers every VNet (up to 100 public IPs).", r.environment));
    }
    let name = cx.name("ddos", r, 80);
    let mut s = header_block(r);
    s.push_str(&format!("// Every VNet of {} joins this plan. One plan can serve several subscriptions; Microsoft suggests one per tenant. {LEARN_DDOS_PLAN}\n", com(&r.environment)));
    s.push_str(&module_head(&sym, "ddos-protection-plan", &name, rg));
    s.push_str(&format!("    name: {}\n    location: {}\n    tags: tags\n  }}\n}}\n", lit(&name), lit(&r.region)));
    Ok(s)
}

/// Standard or global (cross-region) load balancer: frontend and backend pool. Rules, probes and
/// backend members are not in the estimate.
fn lb_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> Result<String, String> {
    let global = match param(r, "tier").to_ascii_lowercase().as_str() {
        "" | "standard" | "regional" => false,
        "global" => true,
        other => return Err(format!("Unknown load balancer tier '{other}' (standard or global).")),
    };
    let sym = cx.syms.make("lb", &r.id);
    let name = cx.name("lb", r, 80);
    let mut s = header_block(r);
    let rules = crate::values::count_or(r, "rules", 5);
    s.push_str(&format!("// TODO: add the load-balancing rules and health probes: the estimate prices {rules} rule(s) but not their ports.\n"));
    let members: Vec<&String> = r.connects_to.iter().collect();
    if !members.is_empty() {
        s.push_str(&format!("// TODO: add {} to the backend pool (from each VM or scale set's network interface{}).\n", com(&members.iter().map(|m| m.as_str()).collect::<Vec<_>>().join(", ")), if global { ", or the regional load balancers' frontends" } else { "" }));
    }
    let frontend = if global {
        s.push_str(&format!("// Cross-region load balancer: deploy it in a home region; its backends are regional load balancers. {LEARN_GLOBAL_LB}\n"));
        format!("      {{\n        name: 'frontend'\n        publicIPAddressConfiguration: {{\n          name: {}\n          skuTier: 'Global'\n          availabilityZones: []\n        }}\n      }}\n", lit(&format!("{name}-pip")))
    } else if let Some(sn) = cx.subnet_ref(r) {
        s.push_str("// DEFAULT: review - internal: the load balancer sits in a subnet. Remove the subnet in the estimate for a public frontend.\n");
        format!("      {{\n        name: 'frontend'\n        subnetResourceId: {sn}\n      }}\n")
    } else {
        format!("      {{\n        name: 'frontend'\n        publicIPAddressConfiguration: {{\n          name: {}\n        }}\n      }}\n", lit(&format!("{name}-pip")))
    };
    s.push_str(&module_head(&sym, "load-balancer", &name, rg));
    s.push_str(&format!(
        "    name: {}\n    location: {}\n    tags: tags\n    skuName: 'Standard'\n    skuTier: '{}'\n    frontendIPConfigurations: [\n{frontend}    ]\n    backendAddressPools: [\n      {{\n        name: 'backend'\n      }}\n    ]\n  }}\n}}\n",
        lit(&name),
        lit(&r.region),
        if global { "Global" } else { "Regional" }
    ));
    Ok(s)
}

/// Front Door Standard or Premium: profile, one endpoint and a WAF policy on it. Origins and
/// routes need host names the estimate does not have.
fn front_door_module(cx: &mut Ctx, r: &Resource, rg: &(String, String)) -> Result<String, String> {
    let premium = match param(r, "tier").to_ascii_lowercase().as_str() {
        "" | "premium" => true,
        "standard" => false,
        other => return Err(format!("Unknown Front Door tier '{other}' (Standard or Premium).")),
    };
    let sku = if premium { "Premium_AzureFrontDoor" } else { "Standard_AzureFrontDoor" };
    let sym = cx.syms.make("afd", &r.id);
    let wsym = cx.syms.make("afdwaf", &r.id);
    let name = cx.name("afd", r, 80);
    let endpoint = cx.name("fde", r, 46);
    // WAF policy names: letters and digits only, starting with a letter.
    let waf: String = format!("waf{}", name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>()).chars().take(128).collect();
    let mut s = header_block(r);
    let origins = if r.connects_to.is_empty() { "the origins".to_string() } else { com(&r.connects_to.join(", ")) };
    s.push_str(&format!("// TODO: add an origin group with {origins} (their public host names) and a route on the endpoint; until then the endpoint serves nothing.\n"));
    s.push_str(&format!(
        "// WAF: custom rules are empty (the module's default blocks every country); {} {LEARN_FD_WAF}\n",
        if premium { "Premium adds the Microsoft Default Rule Set 2.2 and Bot Manager." } else { "Standard has no managed rule sets." }
    ));
    s.push_str(&module_head(&wsym, "front-door-waf", &cx.name("fdfp", r, 80), rg));
    s.push_str(&format!("    name: {}\n    tags: tags\n    sku: '{sku}'\n    policySettings: {{\n      enabledState: 'Enabled'\n      mode: 'Prevention' // DEFAULT: review - Detection logs without blocking while you tune\n    }}\n    customRules: {{\n      rules: []\n    }}\n", lit(&waf)));
    if premium {
        s.push_str("    managedRules: {\n      managedRuleSets: [\n        {\n          ruleSetType: 'Microsoft_DefaultRuleSet'\n          ruleSetVersion: '2.2'\n          ruleSetAction: 'Block'\n        }\n        {\n          ruleSetType: 'Microsoft_BotManagerRuleSet'\n          ruleSetVersion: '1.0'\n        }\n      ]\n    }\n");
    } else {
        s.push_str("    managedRules: {\n      managedRuleSets: []\n    }\n");
    }
    s.push_str("  }\n}\n\n");
    s.push_str(&module_head(&sym, "cdn-profile", &name, rg));
    s.push_str(&format!(
        "    name: {}\n    location: 'global'\n    tags: tags\n    sku: '{sku}'\n    afdEndpoints: [\n      {{\n        name: {}\n      }}\n    ]\n    securityPolicies: [\n      {{\n        name: 'waf'\n        wafPolicyResourceId: {wsym}.outputs.resourceId\n        associations: [\n          {{\n            domains: [\n              {{\n                id: resourceId(subscription().subscriptionId, {}, 'Microsoft.Cdn/profiles/afdEndpoints', {}, {})\n              }}\n            ]\n            patternsToMatch: [\n              '/*'\n            ]\n          }}\n        ]\n      }}\n    ]\n  }}\n}}\n",
        lit(&name),
        lit(&endpoint),
        lit(&rg.1),
        lit(&name),
        lit(&endpoint)
    ));
    Ok(s)
}

#[cfg(test)]
mod region_tests {
    #[test]
    fn only_a_plain_region_reaches_the_readme_commands() {
        assert_eq!(super::shell_region("eastus2"), "eastus2");
        for bad in ["", "eastus2;echo(1)#", "a|b", "a`nb", "a\nb", "$(x)"] {
            assert_eq!(super::shell_region(bad), "<region>", "{bad}");
        }
    }
}
