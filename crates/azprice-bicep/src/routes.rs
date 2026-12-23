//! Route tables that send spoke traffic through the hub firewall (task 012).
//!
//! Microsoft's hub-and-spoke guidance: spoke subnets get `0.0.0.0/0` to the firewall with gateway
//! route propagation off; the hub's GatewaySubnet gets one route per spoke prefix to the firewall.
//! https://learn.microsoft.com/troubleshoot/azure/firewall/troubleshoot-common-issues#traffic-bypasses-the-firewall-or-routing-is-asymmetric

use crate::net::Cidr;
use crate::values::{vnet_of, DeployValues, VnetPlan};
use azprice_core::model::{Estimate, Resource};
use std::collections::BTreeMap;
use std::net::Ipv4Addr;

pub const LEARN_ROUTING: &str = "https://learn.microsoft.com/troubleshoot/azure/firewall/troubleshoot-common-issues#traffic-bypasses-the-firewall-or-routing-is-asymmetric";

/// Subnets that get no spoke route table (0.0.0.0/0 to the firewall): GatewaySubnet does not support
/// a 0.0.0.0/0 user route (https://learn.microsoft.com/azure/vpn-gateway/vpn-gateway-about-vpn-gateway-settings#gateway-subnet;
/// it gets its own table, see `GatewayRoute`), Bastion needs a direct internet path
/// (https://learn.microsoft.com/troubleshoot/azure/bastion/troubleshoot-connection-fails-routing-forced-tunneling#resolution-a),
/// the firewall subnets are the next hop themselves, and Route Server must keep its BGP path
/// (https://learn.microsoft.com/azure/route-server/troubleshoot-route-server).
pub const NO_ROUTE_TABLE: [&str; 5] = ["AzureBastionSubnet", "GatewaySubnet", "AzureFirewallSubnet", "AzureFirewallManagementSubnet", "RouteServerSubnet"];

#[derive(Debug, Clone, PartialEq)]
pub struct Hub {
    pub vnet_id: String,
    pub firewall_id: String,
    /// The firewall's private IP: the first usable address (.4) of AzureFirewallSubnet.
    pub firewall_ip: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpokeRoute {
    pub spoke_vnet_id: String,
    pub hub: Hub,
    /// Set when the spoke is peered with more than one hub.
    pub note: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GatewayRoute {
    pub hub: Hub,
    /// Address spaces of the hub's spokes, each routed to the firewall.
    pub prefixes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RoutePlan {
    /// Firewall resource id -> hub.
    pub hubs: BTreeMap<String, Hub>,
    /// Spoke VNet id -> its route.
    pub spokes: BTreeMap<String, SpokeRoute>,
    /// Hub VNet id -> its GatewaySubnet routes.
    pub gateways: BTreeMap<String, GatewayRoute>,
}

/// The first usable address of a subnet: Azure reserves the first four (.0 to .3), so it is .4.
pub fn first_usable_address(prefix: &str) -> Option<String> {
    let c = Cidr::parse(prefix)?;
    (c.len <= 29).then(|| Ipv4Addr::from(c.addr + 4).to_string())
}

fn plan_of<'a>(v: &'a DeployValues, id: &str) -> Option<&'a VnetPlan> {
    v.vnets.iter().find(|p| p.resource_id == id)
}

/// The firewall tier as the AVM module spells it: empty means Premium (the calculator's default),
/// case is ignored, and anything else is `None`.
pub fn firewall_tier(fw: &Resource) -> Option<&'static str> {
    let t = fw.params.get("tier").map(|s| s.trim()).unwrap_or("");
    ["Basic", "Standard", "Premium"].into_iter().find(|x| x.eq_ignore_ascii_case(t)).or(if t.is_empty() { Some("Premium") } else { None })
}

/// True when the generator emits this firewall as a hub: any tier (Basic since task 015), with a resource group,
/// in a VNet that has one too. Spokes are only ever routed to a firewall that is deployed.
pub fn is_hub_firewall(est: &Estimate, v: &DeployValues, fw: &Resource) -> bool {
    let has_rg = |r: &Resource| v.resource_groups.iter().any(|g| g.environment == r.environment && g.region == r.region);
    firewall_tier(fw).is_some() && has_rg(fw) && vnet_of(est, fw).is_some_and(|vn| has_rg(vn))
}

fn peered(v: &DeployValues, a: &str, b: &str) -> bool {
    let lists = |x: &str, y: &str| plan_of(v, x).is_some_and(|p| p.peers.iter().any(|q| q == y));
    lists(a, b) || lists(b, a)
}

pub fn plan_routes(est: &Estimate, v: &DeployValues) -> RoutePlan {
    let mut plan = RoutePlan::default();
    // Hubs: VNets holding a generated firewall of any tier.
    let mut by_vnet: BTreeMap<String, Hub> = BTreeMap::new();
    for fw in est.resources.iter().filter(|r| r.kind == "firewall") {
        if !is_hub_firewall(est, v, fw) {
            continue;
        }
        let Some(vnet) = vnet_of(est, fw) else { continue };
        let Some(p) = plan_of(v, &vnet.id) else { continue };
        if by_vnet.contains_key(&vnet.id) {
            continue; // one firewall per AzureFirewallSubnet; the generator reports the others
        }
        let Some(ip) = p.subnets.iter().find(|s| s.name == "AzureFirewallSubnet").and_then(|s| first_usable_address(&s.prefix)) else { continue };
        let hub = Hub { vnet_id: vnet.id.clone(), firewall_id: fw.id.clone(), firewall_ip: ip };
        plan.hubs.insert(fw.id.clone(), hub.clone());
        by_vnet.insert(vnet.id.clone(), hub);
    }
    // Spokes: peered VNets that hold no firewall of any tier (a VNet with its own firewall is
    // never routed through someone else's).
    let has_firewall = |id: &str| est.resources.iter().any(|r| r.kind == "firewall" && vnet_of(est, r).is_some_and(|vn| vn.id == id));
    for p in v.vnets.iter().filter(|p| !has_firewall(&p.resource_id)) {
        let mut hubs: Vec<&Hub> = by_vnet.values().filter(|h| peered(v, &p.resource_id, &h.vnet_id)).collect();
        if hubs.is_empty() {
            continue;
        }
        hubs.sort_by_key(|h| (plan_of(v, &h.vnet_id).map(|hp| hp.region != p.region).unwrap_or(true), h.vnet_id.clone()));
        let note = if hubs.len() > 1 {
            format!("peered with {} hubs; routed through the firewall in {} (same region first)", hubs.len(), hubs[0].vnet_id)
        } else {
            String::new()
        };
        plan.spokes.insert(p.resource_id.clone(), SpokeRoute { spoke_vnet_id: p.resource_id.clone(), hub: hubs[0].clone(), note });
    }
    // GatewaySubnet: one route per spoke address space.
    for hub in by_vnet.values() {
        let Some(hp) = plan_of(v, &hub.vnet_id) else { continue };
        if !hp.subnets.iter().any(|s| s.name == "GatewaySubnet") {
            continue;
        }
        let prefixes: Vec<String> = plan
            .spokes
            .values()
            .filter(|s| s.hub.vnet_id == hub.vnet_id)
            .filter_map(|s| plan_of(v, &s.spoke_vnet_id).map(|sp| sp.address_space.clone()))
            .collect();
        if !prefixes.is_empty() {
            plan.gateways.insert(hub.vnet_id.clone(), GatewayRoute { hub: hub.clone(), prefixes });
        }
    }
    plan
}
