//! Starter rules for a hub firewall (task 013).
//!
//! Spoke traffic is routed through the firewall (task 012), and a policy with no rules denies all
//! of it. These rules allow what the design itself needs and nothing else; the firewall's
//! built-in default denies the rest, and its logs show what was denied. Every rule is marked
//! `DEFAULT: review` in the file.

use crate::routes::RoutePlan;
use crate::values::{vnet_of, DeployValues};
use azprice_core::model::{Estimate, Resource};

/// Azure KMS (Windows activation), Azure Global cloud, TCP 1688.
/// https://learn.microsoft.com/troubleshoot/azure/virtual-machines/windows/custom-routes-enable-kms-activation#solution
pub const KMS_IPS: [&str; 2] = ["20.118.99.224", "40.83.235.53"];
/// Microsoft-managed FQDN tags for Windows servers. https://learn.microsoft.com/azure/firewall/fqdn-tags
pub const WINDOWS_FQDN_TAGS: [&str; 3] = ["WindowsUpdate", "WindowsDiagnostics", "MicrosoftActiveProtectionService"];
/// Package mirrors for the default Ubuntu image: https://learn.microsoft.com/azure/aks/outbound-rules-control-egress#optional-recommended-fqdn---application-rules-for-aks-clusters
/// (security.ubuntu.com, azure.archive.ubuntu.com) and
/// https://learn.microsoft.com/azure/machine-learning/how-to-access-azureml-behind-firewall#scenario-use-kubernetes-compute (archive.ubuntu.com).
pub const UBUNTU_FQDNS: [&str; 3] = ["archive.ubuntu.com", "security.ubuntu.com", "azure.archive.ubuntu.com"];

#[derive(Debug, Clone, PartialEq)]
pub struct NetworkRule {
    pub name: String,
    pub why: String,
    pub protocols: Vec<String>,
    pub sources: Vec<String>,
    /// IP ranges or service tags.
    pub destinations: Vec<String>,
    pub ports: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApplicationRule {
    pub name: String,
    pub why: String,
    pub sources: Vec<String>,
    pub fqdn_tags: Vec<String>,
    pub fqdns: Vec<String>,
    /// (protocol type, port), for example ("Https", 443).
    pub protocols: Vec<(String, u16)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct StarterRules {
    pub network: Vec<NetworkRule>,
    pub application: Vec<ApplicationRule>,
}

impl StarterRules {
    pub fn is_empty(&self) -> bool {
        self.network.is_empty() && self.application.is_empty()
    }
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// The rules for the firewall `firewall_id`, from the spokes routed through it and the
/// workloads in those spokes.
pub fn starter_rules(est: &Estimate, v: &DeployValues, plan: &RoutePlan, firewall_id: &str) -> StarterRules {
    let mut out = StarterRules::default();
    let spokes: Vec<&String> = plan.spokes.values().filter(|s| s.hub.firewall_id == firewall_id).map(|s| &s.spoke_vnet_id).collect();
    if spokes.is_empty() {
        return out;
    }
    let ranges: Vec<String> = spokes.iter().filter_map(|id| v.vnets.iter().find(|p| &&p.resource_id == id)).map(|p| p.address_space.clone()).collect();
    let in_spokes: Vec<&Resource> = est.resources.iter().filter(|r| vnet_of(est, r).is_some_and(|vn| spokes.contains(&&vn.id))).collect();
    // The environments the routed spokes belong to: a shared hub can serve Prod and Dev spokes.
    let envs: Vec<&str> = est.resources.iter().filter(|r| spokes.contains(&&r.id)).map(|r| r.environment.as_str()).chain(in_spokes.iter().map(|r| r.environment.as_str())).collect();
    let servers: Vec<&&Resource> = in_spokes.iter().filter(|r| matches!(r.kind.as_str(), "vm" | "vmss")).collect();
    let windows = servers.iter().any(|r| r.params.get("os").is_some_and(|s| s.trim().eq_ignore_ascii_case("windows")));
    let linux = servers.iter().any(|r| !r.params.get("os").is_some_and(|s| s.trim().eq_ignore_ascii_case("windows")));
    let has = |kind: &str| est.resources.iter().any(|r| r.kind == kind && envs.contains(&r.environment.as_str()));
    // Service tags name the region of the service itself, not the hub's.
    let tags = |kind: &str, tag: &str| -> Vec<String> {
        let mut t: Vec<String> = est.resources.iter().filter(|r| r.kind == kind && envs.contains(&r.environment.as_str()) && !r.region.is_empty()).map(|r| format!("{tag}.{}", r.region)).collect();
        t.sort();
        t.dedup();
        t
    };

    // East-west between spokes, scoped per environment so Dev/Nonprod spokes do not get
    // unrestricted access to Prod spokes on a shared hub.
    let mut by_env: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
    for id in &spokes {
        let env = est.resources.iter().find(|r| &r.id == *id).map(|r| r.environment.trim().to_string()).unwrap_or_default();
        if let Some(plan_vnet) = v.vnets.iter().find(|p| &&p.resource_id == id) {
            by_env.entry(env).or_default().push(plan_vnet.address_space.clone());
        }
    }
    let multi_env = by_env.len() > 1;
    for (env, env_ranges) in &by_env {
        if env_ranges.len() > 1 {
            let suffix = if multi_env && !env.is_empty() {
                format!("-{}", env.to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>())
            } else {
                String::new()
            };
            out.network.push(NetworkRule {
                name: format!("spoke-to-spoke{suffix}"),
                why: if multi_env && !env.is_empty() {
                    format!("{env} spokes behind this firewall reach each other (isolated from other environments).")
                } else {
                    "Spokes behind this firewall reach each other.".into()
                },
                protocols: strings(&["Any"]),
                sources: env_ranges.clone(),
                destinations: env_ranges.clone(),
                ports: strings(&["*"]),
            });
        }
    }
    // On-premises, both ways, when the hub has a VPN gateway and the ranges are known.
    let gateway = plan.gateways.values().any(|g| g.hub.firewall_id == firewall_id);
    if gateway && !v.onprem_ranges.is_empty() {
        out.network.push(NetworkRule {
            name: "spokes-to-onprem".into(),
            why: "Spokes reach the on-premises ranges over the VPN.".into(),
            protocols: strings(&["Any"]),
            sources: ranges.clone(),
            destinations: v.onprem_ranges.clone(),
            ports: strings(&["*"]),
        });
        out.network.push(NetworkRule {
            name: "onprem-to-spokes".into(),
            why: "On-premises ranges reach the spokes over the VPN.".into(),
            protocols: strings(&["Any"]),
            sources: v.onprem_ranges.clone(),
            destinations: ranges.clone(),
            ports: strings(&["*"]),
        });
    }
    // Point-to-site VPN clients of this hub's gateways reach the spokes.
    let pools: Vec<String> = est
        .resources
        .iter()
        .filter(|g| g.kind == "vpn-gateway" && plan.gateways.values().any(|gw| gw.hub.firewall_id == firewall_id && vnet_of(est, g).is_some_and(|vn| vn.id == gw.hub.vnet_id)))
        .filter_map(|g| v.p2s_pools.get(&g.id))
        .filter(|p| crate::net::Cidr::parse(p).is_some())
        .cloned()
        .collect();
    if !pools.is_empty() {
        out.network.push(NetworkRule {
            name: "vpn-clients-to-spokes".into(),
            why: "Point-to-site VPN users reach the spokes.".into(),
            protocols: strings(&["Any"]),
            sources: pools,
            destinations: ranges.clone(),
            ports: strings(&["*"]),
        });
    }
    // Azure services the design uses, by service tag (public endpoints; private endpoints are phase 2).
    let sql = tags("sql-database", "Sql");
    if !sql.is_empty() {
        out.network.push(NetworkRule {
            name: "azure-sql".into(),
            why: "Azure SQL Database in the regions of the spokes' databases (TDS).".into(),
            protocols: strings(&["TCP"]),
            sources: ranges.clone(),
            destinations: sql,
            ports: strings(&["1433"]),
        });
    }
    let kv = tags("key-vault", "AzureKeyVault");
    if !kv.is_empty() {
        out.network.push(NetworkRule {
            name: "azure-key-vault".into(),
            why: "Azure Key Vault in the regions of the spokes' vaults.".into(),
            protocols: strings(&["TCP"]),
            sources: ranges.clone(),
            destinations: kv,
            ports: strings(&["443"]),
        });
    }
    // Service tag AzureMonitor (https://learn.microsoft.com/azure/azure-monitor/fundamentals/azure-monitor-network-access);
    // the agent talks to it on TCP 443 (https://learn.microsoft.com/azure/azure-monitor/agents/azure-monitor-agent-network-configuration#firewall-endpoints).
    if has("log-analytics") && !servers.is_empty() {
        out.network.push(NetworkRule {
            name: "azure-monitor".into(),
            why: "Monitoring agents send data to Azure Monitor.".into(),
            protocols: strings(&["TCP"]),
            sources: ranges.clone(),
            destinations: strings(&["AzureMonitor"]),
            ports: strings(&["443"]),
        });
    }
    if windows {
        out.network.push(NetworkRule {
            name: "windows-activation".into(),
            why: "Windows activation against Azure KMS.".into(),
            protocols: strings(&["TCP"]),
            sources: ranges.clone(),
            destinations: strings(&KMS_IPS),
            ports: strings(&["1688"]),
        });
        out.application.push(ApplicationRule {
            name: "windows-platform".into(),
            why: "Windows Update, diagnostics and Defender (Microsoft-managed FQDN tags).".into(),
            sources: ranges.clone(),
            fqdn_tags: strings(&WINDOWS_FQDN_TAGS),
            fqdns: vec![],
            protocols: vec![("Https".into(), 443)],
        });
    }
    if linux {
        out.application.push(ApplicationRule {
            name: "ubuntu-updates".into(),
            why: "Package updates for the default Ubuntu image.".into(),
            sources: ranges.clone(),
            fqdn_tags: vec![],
            fqdns: strings(&UBUNTU_FQDNS),
            protocols: vec![("Http".into(), 80), ("Https".into(), 443)],
        });
    }
    out
}
