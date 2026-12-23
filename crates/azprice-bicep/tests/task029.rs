//! Acceptance tests for task 029: a Bicep project with local
//! modules imports from its folder. The fixture is made up; no real infrastructure.

use azprice_bicep::{compile_folder_to_arm, find_cli};
use azprice_core::arm::import_template;

const MAIN: &str = "param adminKey string
module vms 'modules/vms.bicep' = {
  name: 'vms'
  params: {
    adminKey: adminKey
    customData: loadFileAsBase64('cloud-init/app.yaml')
  }
}
module net 'modules/net.bicep' = {
  name: 'net'
}
";
const VMS: &str = "param adminKey string
param customData string
resource vm 'Microsoft.Compute/virtualMachines@2024-07-01' = [for i in range(0, 2): {
  name: 'vm-app-${i}'
  location: resourceGroup().location
  properties: {
    hardwareProfile: { vmSize: 'Standard_D2as_v5' }
    osProfile: {
      computerName: 'app${i}'
      adminUsername: 'ops'
      customData: customData
      linuxConfiguration: { ssh: { publicKeys: [ { path: '/home/ops/.ssh/authorized_keys', keyData: adminKey } ] } }
    }
    storageProfile: {
      imageReference: { publisher: 'Canonical', offer: 'ubuntu-24_04-lts', sku: 'server', version: 'latest' }
      osDisk: { createOption: 'FromImage', diskSizeGB: 128, managedDisk: { storageAccountType: 'StandardSSD_LRS' } }
    }
    networkProfile: { networkInterfaces: [] }
  }
}]
";
const NET: &str = "resource pip 'Microsoft.Network/publicIPAddresses@2024-05-01' = {
  name: 'pip-app'
  location: resourceGroup().location
  sku: { name: 'Standard' }
  properties: { publicIPAllocationMethod: 'Static' }
}
";

fn project(dir: &str) -> Vec<(String, String)> {
    [("main.bicep", MAIN), ("modules/vms.bicep", VMS), ("modules/net.bicep", NET), ("cloud-init/app.yaml", "#cloud-config\n")]
        .iter()
        .map(|(p, c)| (format!("{dir}{p}"), c.to_string()))
        .collect()
}

fn work(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("azprice-029-{name}-{}", std::process::id()))
}

#[test]
fn a_folder_with_local_modules_prices_every_resource() {
    for dir in ["", "infra/"] {
        let w = work(&dir.replace('/', ""));
        // The parameters file points somewhere else and reads the environment, as real ones do.
        let params = "using '../main.bicep'\nparam adminKey = readEnvironmentVariable('AZPRICE_029_SECRET')\n";
        std::env::set_var("AZPRICE_029_SECRET", "must-not-appear");
        let (tpl, p) = compile_folder_to_arm(&find_cli(), &project(dir), &format!("{dir}main.bicep"), Some(params), &w).expect("Bicep CLI (run the tests in Docker)");
        assert!(!w.exists(), "the work folder is removed");
        let p = p.unwrap();
        assert!(!p.contains("must-not-appear") && !tpl.contains("must-not-appear"), "no secret is read");
        let e = import_template("P", &tpl, Some(&p), "eastus", "p").unwrap().estimate;
        let vm = e.resources.iter().find(|r| r.kind == "vm").expect("the VMs from a module");
        assert_eq!((vm.quantity, vm.params.get("sku").map(String::as_str)), (2, Some("Standard_D2as_v5")));
        assert!(e.resources.iter().any(|r| r.kind == "public-ip"), "the second module");
    }
}

#[test]
fn a_missing_module_is_an_error_not_a_smaller_estimate() {
    let files: Vec<_> = project("").into_iter().filter(|(p, _)| p != "modules/net.bicep").collect();
    let err = compile_folder_to_arm(&find_cli(), &files, "main.bicep", None, &work("missing")).unwrap_err();
    assert!(err.contains("does not compile"), "{err}");
}

#[test]
fn paths_outside_the_folder_and_unexpected_files_are_refused() {
    let w = work("paths");
    for bad in ["../x.bicep", "/etc/x.bicep", "a/../../x.bicep", "C:/x.bicep", "a\\x.bicep", "a//x.bicep", "bicepconfig.json", "sub/BicepConfig.json", "run.exe", ".env"] {
        let mut files = project("");
        files.push((bad.to_string(), String::new()));
        let err = compile_folder_to_arm(&find_cli(), &files, "main.bicep", None, &w).unwrap_err();
        assert!(err.contains("does not accept"), "{bad}: {err}");
        assert!(!w.exists(), "nothing was written");
    }
    assert!(compile_folder_to_arm(&find_cli(), &project(""), "other.bicep", None, &w).is_err());
}

#[test]
fn an_imported_file_cannot_read_outside_its_folder() {
    let w = work("confine");
    for bad in ["var a = loadTextContent('../x')", "module m 'br/../../x.bicep' = {name: 'm'}"] {
        let err = azprice_bicep::compile_to_arm(&find_cli(), bad, None, &w).unwrap_err();
        assert!(err.contains("not a file inside"), "{bad}: {err}");
        assert!(!w.exists(), "nothing was written");
    }
}
