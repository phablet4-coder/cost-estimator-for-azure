//! Acceptance tests for task 022: ARM templates and Bicep files
//! (compiled to ARM by the Bicep CLI in the Docker image) import into an estimate without an AI.

use azprice_core::arm::import_template;
use azprice_core::model::{Estimate, Resource};
use std::path::PathBuf;
use std::process::Command;

fn dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/templates"))
}

fn one<'a>(e: &'a Estimate, name: &str) -> &'a Resource {
    e.resources.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("no resource '{name}' in {:#?}", e.resources.iter().map(|r| (&r.name, &r.kind)).collect::<Vec<_>>()))
}

fn p<'a>(r: &'a Resource, k: &str) -> &'a str {
    r.params.get(k).map(String::as_str).unwrap_or("")
}

fn asks(e: &Estimate, r: &Resource) -> Vec<String> {
    e.questions.iter().filter(|q| q.resource_id == r.id).map(|q| q.text.clone()).collect()
}

#[test]
fn handwritten_arm_template() {
    let json = std::fs::read_to_string(dir().join("handwritten.json")).unwrap();
    let out = import_template("Demo", &json, None, "East US 2", "est").unwrap();
    let e = &out.estimate;

    // Copy loop of 3 Windows VMs; the OS disk size is the Windows image default (127 GB -> P10).
    let vm = e.resources.iter().find(|r| r.kind == "vm").unwrap();
    assert_eq!((vm.quantity, p(vm, "sku"), p(vm, "os"), p(vm, "osDisk"), vm.region.as_str(), vm.environment.as_str()), (3, "Standard_D4s_v5", "windows", "P10", "eastus2", "Prod"));
    assert!(vm.notes.contains("127 GB"), "{}", vm.notes);

    let disk = one(e, "data1");
    assert_eq!((disk.kind.as_str(), p(disk, "tier"), p(disk, "redundancy")), ("managed-disk", "E15", "ZRS"));

    let fw = one(e, "demo-fw");
    assert_eq!((fw.kind.as_str(), p(fw, "tier"), fw.status.as_str()), ("firewall", "Premium", "needs-input"));
    assert!(asks(e, fw).iter().any(|q| q.contains("GB processed")));

    assert!(!e.resources.iter().any(|r| r.kind == "bastion"), "condition false: not deployed");

    let st = one(e, "stdemo");
    assert_eq!((st.kind.as_str(), p(st, "redundancy"), p(st, "accessTier"), st.region.as_str(), st.status.as_str()), ("storage-blob", "RA-GRS", "Cool", "westus2", "needs-input"));

    let kv = one(e, "kv");
    assert_eq!((kv.kind.as_str(), p(kv, "tier")), ("key-vault", "Premium"));

    let db = one(e, "app");
    assert_eq!(
        (db.kind.as_str(), p(db, "vcores"), p(db, "zoneRedundant"), p(db, "storageGb"), p(db, "license"), p(db, "backupRedundancy")),
        ("sql-database", "2", "yes", "32", "hybrid-benefit", "LRS")
    );
    // A parameter with no value is asked for, never guessed.
    let reports = one(e, "reports");
    assert_eq!(reports.status, "needs-input");
    assert!(asks(e, reports).iter().any(|q| q.contains("sqlSize")), "{:?}", asks(e, reports));

    let logs = one(e, "logs");
    assert_eq!((logs.kind.as_str(), p(logs, "pricingTier"), logs.status.as_str()), ("log-analytics", "200", "needs-input"));
    // Task 025: analytics retention from an expression.
    assert_eq!(p(logs, "retentionDays"), "90");

    let web = e.resources.iter().find(|r| r.notes.contains("Microsoft.Web/sites")).unwrap();
    assert_eq!(web.kind, "note");

    let skipped = out.warnings.iter().find(|w| w.starts_with("Left out")).unwrap();
    assert!(skipped.contains("networkSecurityGroups (1)") && skipped.contains("servers (1)"), "{skipped}");
}

#[test]
fn no_region_means_a_question_not_a_guess() {
    let json = std::fs::read_to_string(dir().join("handwritten.json")).unwrap();
    let e = import_template("Demo", &json, None, "", "est").unwrap().estimate;
    let kv = one(&e, "kv");
    assert_eq!((kv.region.as_str(), kv.status.as_str()), ("", "needs-input"));
    assert!(asks(&e, kv).iter().any(|q| q.contains("pick a region")));
    // A literal location still reads.
    assert_eq!(one(&e, "stdemo").region, "westus2");
}

#[test]
fn rejects_what_is_not_a_template() {
    assert!(import_template("x", "not json", None, "eastus2", "e").is_err());
    assert!(import_template("x", r#"{"$schema": "https://schema.management.azure.com/schemas/2019-04-01/deploymentParameters.json#", "parameters": {}}"#, None, "eastus2", "e").is_err());
}

#[test]
fn bicep_with_a_local_module_and_an_avm_module() {
    let out = Command::new("bicep").args(["build", "main.bicep", "--stdout"]).current_dir(dir()).output().expect("Bicep CLI (run the tests in Docker)");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let json = String::from_utf8(out.stdout).unwrap();
    let res = import_template("Bicep", &json, None, "eastus2", "b").unwrap();
    let e = &res.estimate;
    let names: Vec<(&str, &str)> = e.resources.iter().map(|r| (r.name.as_str(), r.kind.as_str())).collect();

    // Local module: parameters pass through to the nested deployment.
    let hub = one(e, "vnet-hub");
    assert_eq!((hub.kind.as_str(), p(hub, "addressSpace"), hub.environment.as_str(), hub.region.as_str()), ("vnet", "10.0.0.0/16", "Nonprod", "eastus2"));
    let peer = one(e, "vnet-hub peering hub-to-spoke");
    assert_eq!((peer.kind.as_str(), peer.status.as_str()), ("vnet-peering", "needs-input"));
    let nat = one(e, "nat-Nonprod");
    assert_eq!((nat.kind.as_str(), p(nat, "sku")), ("nat-gateway", "standard"));

    // for loop over range(0, 2) with DDoS IP Protection on each address.
    let pip = e.resources.iter().find(|r| r.kind == "public-ip").unwrap_or_else(|| panic!("{names:?}"));
    assert_eq!(pip.quantity, 2);
    assert_eq!(e.resources.iter().find(|r| r.kind == "ddos-ip-protection").map(|r| r.quantity), Some(2));

    // AVM module: the commitment tier passes through the module's own expressions.
    let law = e.resources.iter().find(|r| r.kind == "log-analytics").unwrap_or_else(|| panic!("{names:?} {:?}", res.warnings));
    assert_eq!((law.name.as_str(), p(law, "pricingTier")), ("log-test", "100"));
    // The module's optional children (diagnostics, solutions, tables...) are off by default.
    assert!(!e.resources.iter().any(|r| r.kind == "note"), "{names:?}");
}

#[test]
fn parameters_file_wins_over_defaults() {
    // Task 023: a .parameters.json file; a Key Vault reference is never read, and an unknown name is a warning.
    let json = std::fs::read_to_string(dir().join("handwritten.json")).unwrap();
    let params = r#"{
      "$schema": "https://schema.management.azure.com/schemas/2019-04-01/deploymentParameters.json#",
      "contentVersion": "1.0.0.0",
      "parameters": {
        "vmCount": { "value": 2 },
        "vmSize": { "value": "Standard_E8s_v5" },
        "sqlSize": { "reference": { "keyVault": { "id": "/subscriptions/x/resourceGroups/y/providers/Microsoft.KeyVault/vaults/z" }, "secretName": "s" } },
        "extra": { "value": 1 }
      }
    }"#;
    let out = import_template("Demo", &json, Some(params), "eastus2", "est").unwrap();
    let e = &out.estimate;
    let vm = e.resources.iter().find(|r| r.kind == "vm").unwrap();
    assert_eq!((vm.quantity, p(vm, "sku")), (2, "Standard_E8s_v5"));
    let reports = one(e, "reports");
    assert!(asks(e, reports).iter().any(|q| q.contains("Key Vault reference")), "{:?}", asks(e, reports));
    assert!(out.warnings.iter().any(|w| w.contains("'extra'")), "{:?}", out.warnings);
    // A template given as the parameters file is refused.
    assert!(import_template("Demo", &json, Some(&json), "eastus2", "est").is_err());
}

#[test]
fn placement_and_connections_from_resource_ids() {
    // Task 024: VNet and subnet from subnet ids (a VM through its NIC), peerings connect the VNets,
    // a private endpoint connects to the database on the server it points at.
    let json = std::fs::read_to_string(dir().join("placement.json")).unwrap();
    let e = import_template("Placement", &json, None, "eastus2", "pl").unwrap().estimate;
    let place = |n: &str| (one(&e, n).vnet.clone(), one(&e, n).subnet.clone());
    assert_eq!(place("fw"), ("vnet-hub".to_string(), "AzureFirewallSubnet".to_string()));
    assert_eq!(place("vm1"), ("vnet-spoke".to_string(), "app".to_string()));
    assert_eq!(place("pe-sql"), ("vnet-spoke".to_string(), "endpoints".to_string()));
    let (hub, spoke, db) = (one(&e, "vnet-hub"), one(&e, "vnet-spoke"), one(&e, "appdb"));
    assert_eq!(hub.connects_to, vec![spoke.id.clone()]);
    assert_eq!(spoke.connects_to, vec![hub.id.clone()]);
    assert_eq!(one(&e, "pe-sql").connects_to, vec![db.id.clone()]);
}

#[test]
fn defender_plans_from_pricings() {
    // Task 026: Microsoft.Security/pricings become Defender plans with a quantity question;
    // Free plans are left out; plans without a rule stay notes.
    let json = r#"{
      "$schema": "https://schema.management.azure.com/schemas/2019-04-01/deploymentTemplate.json#",
      "contentVersion": "1.0.0.0",
      "resources": [
        { "type": "Microsoft.Security/pricings", "apiVersion": "2024-01-01", "name": "StorageAccounts", "properties": { "pricingTier": "Standard", "subPlan": "DefenderForStorageV2" } },
        { "type": "Microsoft.Security/pricings", "apiVersion": "2024-01-01", "name": "KeyVaults", "properties": { "pricingTier": "Standard" } },
        { "type": "Microsoft.Security/pricings", "apiVersion": "2024-01-01", "name": "Arm", "properties": { "pricingTier": "Standard" } },
        { "type": "Microsoft.Security/pricings", "apiVersion": "2024-01-01", "name": "Dns", "properties": { "pricingTier": "Free" } },
        { "type": "Microsoft.Security/pricings", "apiVersion": "2024-01-01", "name": "CloudPosture", "properties": { "pricingTier": "Standard" } }
      ]
    }"#;
    let e = import_template("Defender", json, None, "eastus2", "d").unwrap().estimate;
    let plan = |n: &str| one(&e, n);
    assert_eq!((plan("StorageAccounts").kind.as_str(), p(plan("StorageAccounts"), "plan")), ("defender-plan", "Storage"));
    assert!(asks(&e, plan("StorageAccounts")).iter().any(|q| q.contains("storage accounts")));
    assert_eq!(p(plan("KeyVaults"), "plan"), "Key Vault");
    assert_eq!(p(plan("Arm"), "plan"), "Resource Manager");
    assert!(!e.resources.iter().any(|r| r.name == "Dns"), "Free is left out");
    assert_eq!(plan("CloudPosture").kind, "note");
}

#[test]
fn a_hostile_template_is_limited_and_does_not_crash() {
    // A huge copy count is capped.
    let storage = r#"{"type":"Microsoft.Storage/storageAccounts","name":"st","location":"eastus2","sku":{"name":"Standard_LRS"},"copy":{"name":"c","count":COUNT}}"#;
    let tpl = |r: &str| format!(r#"{{"$schema":"https://schema.management.azure.com/schemas/2019-04-01/deploymentTemplate.json#","resources":[{r}]}}"#);
    let out = import_template("x", &tpl(&storage.replace("COUNT", "4294967295")), None, "", "est").unwrap();
    assert!(out.estimate.resources.len() <= 800, "{}", out.estimate.resources.len());
    assert!(out.warnings.iter().any(|w| w.contains("more than 800")), "{:?}", out.warnings);
    let many = vec![storage.replace("COUNT", "800"); 10].join(",");
    let out = import_template("x", &tpl(&many), None, "", "est").unwrap();
    assert!(out.estimate.resources.len() <= 5000);

    // A very long chain of property accesses is an unread value, not a stack overflow.
    let chain = format!("[parameters('a'){}]", ".b".repeat(200_000));
    let vault = format!(r#"{{"type":"Microsoft.KeyVault/vaults","name":"kv","location":"{chain}"}}"#);
    assert!(import_template("x", &tpl(&vault), None, "", "est").is_ok());

    // Text that doubles at each step stops at the limit.
    let mut vars = vec![r#""v0":"aaaaaaaaaaaaaaaa""#.to_string()];
    for i in 1..30 {
        vars.push(format!(r#""v{i}":"[concat(variables('v{p}'), variables('v{p}'))]""#, p = i - 1));
    }
    let bomb = format!(
        r#"{{"$schema":"https://schema.management.azure.com/schemas/2019-04-01/deploymentTemplate.json#","variables":{{{}}},"resources":[{{"type":"Microsoft.KeyVault/vaults","name":"kv","location":"[variables('v29')]"}}]}}"#,
        vars.join(",")
    );
    assert!(import_template("x", &bomb, None, "", "est").is_ok());
}
