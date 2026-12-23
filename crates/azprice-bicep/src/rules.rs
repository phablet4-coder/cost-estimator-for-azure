//! Design rules checked before any Bicep is written. Each rule cites the Microsoft Learn page it
//! comes from (checked 2026-12-03 with the Learn MCP). Steps run in the order in task 005.

use crate::net::Cidr;
use crate::values::{required_subnet, vnet_of, DeployValues};
use azprice_core::model::Estimate;
use serde::{Deserialize, Serialize};

pub const LEARN_BASTION_SUBNET: &str = "https://learn.microsoft.com/troubleshoot/azure/bastion/troubleshoot-host-deployment-failures#resolution-a";
pub const LEARN_GATEWAY_SUBNET: &str = "https://learn.microsoft.com/azure/vpn-gateway/vpn-gateway-howto-vnet-vnet-cli#connect-vnets-that-are-in-the-same-subscription";
pub const LEARN_FIREWALL_SUBNET: &str = "https://learn.microsoft.com/azure/networking/design-guide/azure-firewall#hub-placement-and-udr-routing-pattern";
pub const LEARN_P2S_POOL: &str = "https://learn.microsoft.com/azure/vpn-gateway/point-to-site-entra-gateway#add-the-vpn-client-address-pool";
pub const LEARN_VNET_ADDRESSES: &str = "https://learn.microsoft.com/azure/networking/design-guide/vnets-subnets#how-to-choose";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub severity: Severity,
    pub resource_id: String,
    pub message: String,
    pub learn_url: String,
}

fn f(severity: Severity, resource_id: &str, message: String, learn_url: &str) -> Finding {
    Finding { severity, resource_id: resource_id.into(), message, learn_url: learn_url.into() }
}

fn learn_for(subnet: &str) -> &'static str {
    match subnet {
        "AzureBastionSubnet" => LEARN_BASTION_SUBNET,
        "GatewaySubnet" => LEARN_GATEWAY_SUBNET,
        "AzureFirewallSubnet" => LEARN_FIREWALL_SUBNET,
        _ => LEARN_VNET_ADDRESSES,
    }
}

pub fn check_rules(est: &Estimate, v: &DeployValues) -> Vec<Finding> {
    use Severity::*;
    let mut out = Vec::new();
    let plan = |id: &str| v.vnets.iter().find(|p| p.resource_id == id);

    // 1. Required subnets exist with the exact (case-sensitive) names.
    for r in &est.resources {
        let vnet = vnet_of(est, r);
        if !r.vnet.trim().is_empty() && vnet.is_none() {
            out.push(f(Warning, &r.id, format!("VNet '{}' is not in the estimate for {} / {}; the resource is deployed without a VNet.", r.vnet, r.environment, r.region), LEARN_VNET_ADDRESSES));
        }
        let Some((name, _)) = required_subnet(&r.kind) else { continue };
        let url = learn_for(name);
        let Some(vnet) = vnet else {
            out.push(f(Error, &r.id, format!("{} must be placed in a VNet with a subnet named {name}.", r.name), url));
            continue;
        };
        if !r.subnet.trim().is_empty() && r.subnet.trim() != name {
            out.push(f(Error, &r.id, format!("Subnet '{}' must be named exactly {name} (case-sensitive).", r.subnet.trim()), url));
        }
        if !plan(&vnet.id).map(|p| p.subnets.iter().any(|s| s.name == name)).unwrap_or(false) {
            out.push(f(Error, &r.id, format!("VNet {} has no subnet named {name}.", vnet.name), url));
        }
    }
    for p in &v.vnets {
        for s in &p.subnets {
            for reserved in ["AzureBastionSubnet", "GatewaySubnet", "AzureFirewallSubnet"] {
                if s.name != reserved && s.name.eq_ignore_ascii_case(reserved) {
                    out.push(f(Error, &p.resource_id, format!("Subnet '{}' must be named exactly {reserved} (case-sensitive).", s.name), learn_for(reserved)));
                }
            }
        }
    }

    // 2. Sizes of the reserved subnets.
    for p in &v.vnets {
        for s in &p.subnets {
            let Some(c) = Cidr::parse(&s.prefix) else { continue };
            match s.name.as_str() {
                "AzureBastionSubnet" if c.len > 26 => out.push(f(Error, &p.resource_id, format!("AzureBastionSubnet is /{}; Azure Bastion needs /26 or larger.", c.len), LEARN_BASTION_SUBNET)),
                "AzureFirewallSubnet" if c.len > 26 => out.push(f(Error, &p.resource_id, format!("AzureFirewallSubnet is /{}; Azure Firewall needs /26.", c.len), LEARN_FIREWALL_SUBNET)),
                "AzureFirewallManagementSubnet" if c.len > 26 => out.push(f(Error, &p.resource_id, format!("AzureFirewallManagementSubnet is /{}; the management NIC needs /26 or larger.", c.len), crate::values::LEARN_FIREWALL_MANAGEMENT)),
                "GatewaySubnet" if c.len > 29 => out.push(f(Error, &p.resource_id, format!("GatewaySubnet is /{}; the smallest allowed is /29.", c.len), LEARN_GATEWAY_SUBNET)),
                "GatewaySubnet" if c.len > 27 => out.push(f(Warning, &p.resource_id, format!("GatewaySubnet is /{}; Microsoft recommends /28 or /27 to leave room for more configurations.", c.len), LEARN_GATEWAY_SUBNET)),
                _ => {}
            }
        }
    }

    // 3. Address spaces are valid, subnets sit inside their VNet and don't overlap.
    for p in &v.vnets {
        let Some(space) = Cidr::parse(&p.address_space) else {
            out.push(f(Error, &p.resource_id, format!("VNet {} address space '{}' is not a valid CIDR block.", p.name, p.address_space), LEARN_VNET_ADDRESSES));
            continue;
        };
        let mut seen: Vec<(&str, Cidr)> = Vec::new();
        for s in &p.subnets {
            let Some(c) = Cidr::parse(&s.prefix) else {
                let msg = if s.prefix.trim().is_empty() {
                    format!("Subnet {} in VNet {} has no address range (the VNet is full).", s.name, p.name)
                } else {
                    format!("Subnet {} range '{}' is not a valid CIDR block.", s.name, s.prefix)
                };
                out.push(f(Error, &p.resource_id, msg, learn_for(&s.name)));
                continue;
            };
            if !space.contains(&c) {
                out.push(f(Error, &p.resource_id, format!("Subnet {} ({c}) is outside VNet {} ({space}).", s.name, p.name), LEARN_VNET_ADDRESSES));
            }
            if let Some((other, _)) = seen.iter().find(|(_, o)| o.overlaps(&c)) {
                out.push(f(Error, &p.resource_id, format!("Subnets {other} and {} overlap in VNet {}.", s.name, p.name), LEARN_VNET_ADDRESSES));
            }
            seen.push((&s.name, c));
        }
    }

    // 4. Peered VNets, and on-premises ranges, don't overlap.
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    for p in &v.vnets {
        for q in &p.peers {
            let (a, b) = if p.resource_id.as_str() < q.as_str() { (p.resource_id.as_str(), q.as_str()) } else { (q.as_str(), p.resource_id.as_str()) };
            if !pairs.contains(&(a, b)) {
                pairs.push((a, b));
            }
        }
    }
    for (a, b) in pairs {
        let (Some(pa), Some(pb)) = (plan(a), plan(b)) else { continue };
        if let (Some(ca), Some(cb)) = (Cidr::parse(&pa.address_space), Cidr::parse(&pb.address_space)) {
            if ca.overlaps(&cb) {
                out.push(f(Error, a, format!("Peered VNets {} ({ca}) and {} ({cb}) overlap.", pa.name, pb.name), LEARN_VNET_ADDRESSES));
            }
        }
    }
    for range in &v.onprem_ranges {
        let Some(c) = Cidr::parse(range) else {
            out.push(f(Error, "", format!("On-premises range '{range}' is not a valid CIDR block."), LEARN_VNET_ADDRESSES));
            continue;
        };
        for p in &v.vnets {
            if Cidr::parse(&p.address_space).map(|s| s.overlaps(&c)).unwrap_or(false) {
                out.push(f(Error, &p.resource_id, format!("On-premises range {c} overlaps VNet {} ({}).", p.name, p.address_space), LEARN_VNET_ADDRESSES));
            }
        }
    }
    // 5. Point-to-site client pools: valid, /28 or larger (active-active needs /28), and clear of
    // every VNet, on-premises range and other pool.
    let pools: Vec<(&String, Option<Cidr>)> = v.p2s_pools.iter().map(|(id, p)| (id, Cidr::parse(p))).collect();
    for (i, (id, c)) in pools.iter().enumerate() {
        let Some(c) = c else {
            out.push(f(Error, id, format!("Point-to-site client pool '{}' is not a valid CIDR block.", v.p2s_pools[*id]), LEARN_P2S_POOL));
            continue;
        };
        if c.len > 28 {
            out.push(f(Error, id, format!("Point-to-site client pool {c} is too small: use /28 or larger."), LEARN_P2S_POOL));
        }
        for p in &v.vnets {
            if Cidr::parse(&p.address_space).is_some_and(|s| s.overlaps(c)) {
                out.push(f(Error, id, format!("Point-to-site client pool {c} overlaps VNet {} ({}).", p.name, p.address_space), LEARN_P2S_POOL));
            }
        }
        for range in v.onprem_ranges.iter().filter_map(|r| Cidr::parse(r)) {
            if range.overlaps(c) {
                out.push(f(Error, id, format!("Point-to-site client pool {c} overlaps on-premises range {range}."), LEARN_P2S_POOL));
            }
        }
        for (other, oc) in pools.iter().skip(i + 1) {
            if oc.as_ref().is_some_and(|o| o.overlaps(c)) {
                out.push(f(Error, id, format!("Point-to-site client pools of {id} and {other} overlap."), LEARN_P2S_POOL));
            }
        }
    }
    out
}
