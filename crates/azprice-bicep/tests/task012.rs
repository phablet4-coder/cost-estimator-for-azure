//! Acceptance tests for task 012: spoke traffic goes
//! through the hub firewall. The sample's generated file is compiled by the task 006 tests.

use azprice_bicep::{cost_header, fingerprint, first_usable_address, generate, plan_routes, values_for, BicepFiles};
use azprice_core::engine::EstimateResult;
use azprice_core::model::{Estimate, Resource};
use std::collections::BTreeMap;

fn sample() -> Estimate {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/examples/sample-hub-spoke.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn files(est: &Estimate) -> BicepFiles {
    let v = values_for(est, &BTreeMap::new());
    let r = EstimateResult { estimate_id: est.id.clone(), currency: "USD".into(), lines: vec![], totals: Default::default() };
    generate(est, &v, &cost_header(est, &r, &fingerprint(est), "2026-12-04"))
}

fn res(id: &str, kind: &str, vnet: &str, subnet: &str, connects: &[&str], params: &[(&str, &str)]) -> Resource {
    let mut r: Resource = serde_json::from_value(serde_json::json!({
        "id": id, "name": id, "kind": kind, "environment": "Prod", "region": "eastus2", "vnet": vnet, "subnet": subnet, "connectsTo": connects
    }))
    .unwrap();
    r.params = params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    r
}

fn estimate(resources: Vec<Resource>) -> Estimate {
    serde_json::from_value(serde_json::json!({"id": "t", "name": "test", "resources": resources})).unwrap()
}

/// The text of one module block, from `module <sym>` to the next top-level `}`.
fn module<'a>(bicep: &'a str, sym: &str) -> &'a str {
    let start = bicep.find(&format!("module {sym} ")).unwrap_or_else(|| panic!("no module {sym}:\n{bicep}"));
    let end = bicep[start..].find("\n}\n").unwrap() + start;
    &bicep[start..end]
}

#[test]
fn the_first_usable_address_is_the_firewall_ip() {
    assert_eq!(first_usable_address("10.0.1.64/26").as_deref(), Some("10.0.1.68"));
    assert_eq!(first_usable_address("10.2.1.0/26").as_deref(), Some("10.2.1.4"));
    assert_eq!(first_usable_address("10.0.0.0/30"), None);
    assert_eq!(first_usable_address("nonsense"), None);
}

#[test]
fn sample_spokes_route_through_their_own_hub_firewall() {
    let est = sample();
    let v = values_for(&est, &BTreeMap::new());
    let plan = plan_routes(&est, &v);
    let f = files(&est);
    let b = &f.main_bicep;

    for (env, region) in [("prod", "eastus2"), ("prod", "centralus"), ("nonprod", "eastus2")] {
        let hub = format!("{env}-{region}-hub");
        let spoke = format!("{env}-{region}-spoke");
        let fw = format!("{env}-{region}-fw");
        let route = &plan.spokes[&spoke];
        assert_eq!(route.hub.vnet_id, hub);
        assert_eq!(route.hub.firewall_id, fw);

        // 2. The IP is the first usable address (.4) of AzureFirewallSubnet, and the firewall is given the same one.
        let hub_plan = v.vnets.iter().find(|p| p.resource_id == hub).unwrap();
        let fw_subnet = hub_plan.subnets.iter().find(|s| s.name == "AzureFirewallSubnet").unwrap();
        assert_eq!(Some(route.hub.firewall_ip.clone()), first_usable_address(&fw_subnet.prefix));
        let ip = format!("'{}'", route.hub.firewall_ip);
        let fw_sym = format!("firewall_{}", fw.replace('-', "_"));
        assert!(module(b, &fw_sym).contains(&format!("firewallPrivateIpAddress: {ip}")), "{}", module(b, &fw_sym));
        assert!(b.contains(&format!("output {fw_sym}_privateIpMatchesRoutes bool = {fw_sym}.outputs.privateIp == {ip}")));

        // 1. Spoke: 0.0.0.0/0 to the firewall, propagation off, on every spoke subnet.
        let rt_sym = format!("rt_{}", spoke.replace('-', "_"));
        let rt = module(b, &rt_sym);
        assert!(rt.contains("avm/res/network/route-table:0.5.0"));
        assert!(rt.contains("disableBgpRoutePropagation: true"));
        assert!(rt.contains("addressPrefix: '0.0.0.0/0'") && rt.contains("nextHopType: 'VirtualAppliance'"));
        assert!(rt.contains(&format!("nextHopIpAddress: {ip}")));
        let spoke_vnet = module(b, &format!("vnet_{}", spoke.replace('-', "_")));
        let spoke_plan = v.vnets.iter().find(|p| p.resource_id == spoke).unwrap();
        assert!(!spoke_plan.subnets.is_empty());
        assert_eq!(spoke_vnet.matches(&format!("routeTableResourceId: {rt_sym}.outputs.resourceId")).count(), spoke_plan.subnets.len(), "{spoke_vnet}");

        // The hub's own subnets get no spoke route table.
        let hub_vnet = module(b, &format!("vnet_{}", hub.replace('-', "_")));
        assert!(!hub_vnet.contains(&format!("{rt_sym}.outputs")));
        assert!(!hub_vnet.contains("AzureFirewallSubnet'\n        routeTable"), "{hub_vnet}");
    }

    // 1. Hubs with a VPN gateway: GatewaySubnet routes each spoke range to the firewall.
    for env in ["prod", "nonprod"] {
        let hub = format!("{env}-eastus2-hub");
        let gw = &plan.gateways[&hub];
        let spoke_space = &v.vnets.iter().find(|p| p.resource_id == format!("{env}-eastus2-spoke")).unwrap().address_space;
        assert_eq!(&gw.prefixes, &vec![spoke_space.clone()]);
        let sym = format!("rtgw_{}", hub.replace('-', "_"));
        let rt = module(b, &sym);
        assert!(rt.contains("disableBgpRoutePropagation: false"));
        assert!(rt.contains(&format!("addressPrefix: '{spoke_space}'")));
        let hub_vnet = module(b, &format!("vnet_{}", hub.replace('-', "_")));
        let gw_block = &hub_vnet[hub_vnet.find("name: 'GatewaySubnet'").unwrap()..];
        assert!(gw_block[..gw_block.find('}').unwrap()].contains(&format!("routeTableResourceId: {sym}.outputs.resourceId")), "{hub_vnet}");
    }
    assert!(!plan.gateways.contains_key("prod-centralus-hub"), "no VPN gateway in Central US");

    // 6. The route TODO is gone (and task 013 replaced the policy-rules TODO).
    assert!(!b.contains("no route tables are generated"));
    assert!(!b.contains("TODO: the firewall policy has no rules yet"), "task 013 adds starter rules");
}

#[test]
fn no_firewall_peer_means_no_route_table() {
    // Two peered VNets, no firewall.
    let est = estimate(vec![
        res("a", "vnet", "", "", &["b"], &[("addressSpace", "10.1.0.0/16")]),
        res("b", "vnet", "", "", &[], &[("addressSpace", "10.2.0.0/16")]),
        res("vm1", "vm", "b", "app", &[], &[("sku", "Standard_D2s_v5")]),
    ]);
    let v = values_for(&est, &BTreeMap::new());
    assert!(plan_routes(&est, &v).spokes.is_empty());
    assert!(!files(&est).main_bicep.contains("route-table"));

    // Firewall Basic is generated since task 015, so it is a hub too.
    let est = estimate(vec![
        res("hub", "vnet", "", "", &["spoke"], &[("addressSpace", "10.1.0.0/16")]),
        res("spoke", "vnet", "", "", &[], &[("addressSpace", "10.2.0.0/16")]),
        res("fw", "firewall", "hub", "AzureFirewallSubnet", &[], &[("tier", "Basic")]),
    ]);
    let v = values_for(&est, &BTreeMap::new());
    assert!(plan_routes(&est, &v).hubs.contains_key("fw"));
    assert!(files(&est).main_bicep.contains("route-table"));

    // A firewall with no peered VNet: no routes, and the file says why.
    let est = estimate(vec![res("hub", "vnet", "", "", &[], &[("addressSpace", "10.1.0.0/16")]), res("fw", "firewall", "hub", "AzureFirewallSubnet", &[], &[("tier", "Standard")])]);
    let b = files(&est).main_bicep;
    assert!(!b.contains("route-table"));
    assert!(b.contains("No spoke VNet is peered with this firewall's VNet"));
}

#[test]
fn a_spoke_peered_with_the_hub_from_its_own_side_is_routed_too() {
    // connectsTo listed on the spoke, not the hub.
    let est = estimate(vec![
        res("hub", "vnet", "", "", &[], &[("addressSpace", "10.1.0.0/16")]),
        res("spoke", "vnet", "", "", &["hub"], &[("addressSpace", "10.2.0.0/16")]),
        res("fw", "firewall", "hub", "AzureFirewallSubnet", &[], &[("tier", "Standard")]),
        res("vm1", "vm", "spoke", "app", &[], &[("sku", "Standard_D2s_v5")]),
    ]);
    let v = values_for(&est, &BTreeMap::new());
    let plan = plan_routes(&est, &v);
    assert_eq!(plan.spokes["spoke"].hub.firewall_id, "fw");
    assert!(files(&est).main_bicep.contains("routeTableResourceId: rt_spoke.outputs.resourceId"));
}

#[test]
fn review_fixes() {
    // Two firewalls in one hub: only the first is generated; the second is a TODO, so nothing
    // can take the pinned IP before it.
    let est = estimate(vec![
        res("hub", "vnet", "", "", &["spoke"], &[("addressSpace", "10.1.0.0/16")]),
        res("spoke", "vnet", "", "", &[], &[("addressSpace", "10.2.0.0/16")]),
        res("fw1", "firewall", "hub", "AzureFirewallSubnet", &[], &[("tier", "Standard")]),
        res("fw2", "firewall", "hub", "AzureFirewallSubnet", &[], &[("tier", "Premium")]),
        res("vm1", "vm", "spoke", "app", &[], &[("sku", "Standard_D2s_v5")]),
    ]);
    let b = files(&est).main_bicep;
    assert!(b.contains("module firewall_fw1 "));
    assert!(!b.contains("module firewall_fw2 "));
    assert!(b.contains("already has Azure Firewall fw1"), "{b}");

    // A VNet with its own (Basic) firewall is never a spoke of another hub.
    let est = estimate(vec![
        res("hub", "vnet", "", "", &["branch"], &[("addressSpace", "10.1.0.0/16")]),
        res("branch", "vnet", "", "", &[], &[("addressSpace", "10.2.0.0/16")]),
        res("fw", "firewall", "hub", "AzureFirewallSubnet", &[], &[("tier", "Standard")]),
        res("fwb", "firewall", "branch", "AzureFirewallSubnet", &[], &[("tier", "Basic")]),
    ]);
    let v = values_for(&est, &BTreeMap::new());
    assert!(plan_routes(&est, &v).spokes.is_empty());

    // Route Server and firewall management subnets never get a route table.
    let est = estimate(vec![
        res("hub", "vnet", "", "", &["spoke"], &[("addressSpace", "10.1.0.0/16")]),
        res("spoke", "vnet", "", "", &[], &[("addressSpace", "10.2.0.0/16")]),
        res("fw", "firewall", "hub", "AzureFirewallSubnet", &[], &[("tier", "Standard")]),
        res("vm1", "vm", "spoke", "app", &[], &[("sku", "Standard_D2s_v5")]),
        res("vm2", "vm", "spoke", "RouteServerSubnet", &[], &[("sku", "Standard_D2s_v5")]),
    ]);
    let b = files(&est).main_bicep;
    let spoke = module(&b, "vnet_spoke");
    let rs = &spoke[spoke.find("name: 'RouteServerSubnet'").unwrap()..];
    assert!(!rs[..rs.find('}').unwrap()].contains("routeTableResourceId"), "{spoke}");
    assert_eq!(spoke.matches("routeTableResourceId").count(), 1);
}

#[test]
fn long_deployment_names_stay_unique() {
    let long = "a-very-long-virtual-network-name-that-goes-on-and-on";
    let est = estimate(vec![
        res(&format!("{long}-one"), "vnet", "", "", &[], &[("addressSpace", "10.1.0.0/16")]),
        res(&format!("{long}-two"), "vnet", "", "", &[], &[("addressSpace", "10.2.0.0/16")]),
    ]);
    let b = files(&est).main_bicep;
    let names: Vec<&str> = b.lines().filter(|l| l.trim_start().starts_with("name: '") && l.contains("-deploy'")).collect();
    let unique: std::collections::HashSet<&&str> = names.iter().collect();
    assert_eq!(names.len(), unique.len(), "{names:?}");
    assert!(names.iter().all(|n| n.trim().len() <= "name: ''".len() + 57), "{names:?}");
}
