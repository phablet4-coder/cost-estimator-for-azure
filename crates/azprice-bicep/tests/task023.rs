//! Acceptance tests for task 023: a Bicep file imports with its
//! .bicepparam, whose environment reads are blanked so no secret is read from this PC.

use azprice_bicep::library::params_for_import;
use azprice_bicep::{compile_to_arm, find_cli};
use azprice_core::arm::import_template;
use std::path::PathBuf;

fn templates() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../azprice-core/tests/templates"))
}

#[test]
fn env_reads_are_blanked_and_using_points_at_main() {
    let p = params_for_import("using '../x.bicep'\nparam a = readEnvironmentVariable('A')\nparam b = sys.readEnvironmentVariable('B', 'it''s (x)')\nparam c = 'keep'\n");
    assert_eq!(p.unwrap(), "using './main.bicep'\nparam a = ''\nparam b = ''\nparam c = 'keep'\n");
    // Spellings the blanking does not catch are refused, never passed to the CLI (security review).
    for bad in ["param a = readEnvironmentVariable ('X')", "param a = readEnvironmentVariable/* c */('X')", "param a = ReadEnvironmentVariable ('X')", "param a = externalInput('x')"] {
        assert!(params_for_import(&format!("using './x.bicep'\n{bad}\n")).is_err(), "{bad}");
    }
    // Blanked, leaving Bicep that does not compile: the call is gone either way.
    assert!(!params_for_import("param a = sys . readEnvironmentVariable('X')\n").unwrap().contains("readEnvironmentVariable"));
    // Any whitespace after `using`, so the build never points at another template.
    assert!(params_for_import("using\t'../other.bicep'\n").unwrap().starts_with("using './main.bicep'"), "a tab after using");
}

#[test]
fn the_cli_gets_a_cleared_environment() {
    use azprice_bicep::library::cli_env_allowed;
    for keep in ["PATH", "SystemRoot", "TEMP", "USERPROFILE", "LOCALAPPDATA", "HOME", "DOTNET_ROOT", "HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY"] {
        assert!(cli_env_allowed(keep), "{keep}");
    }
    for drop in ["AZURE_CLIENT_SECRET", "ARM_CLIENT_SECRET", "GITHUB_TOKEN", "AZPRICE_VM_ADMIN_PASSWORD", "ANTHROPIC_API_KEY"] {
        assert!(!cli_env_allowed(drop), "{drop}");
    }
}

#[test]
fn bicep_with_bicepparam() {
    let bicep = std::fs::read_to_string(templates().join("params.bicep")).unwrap();
    let bp = std::fs::read_to_string(templates().join("params.bicepparam")).unwrap();
    let work = std::env::temp_dir().join("azprice-023");
    let (tpl, params) = compile_to_arm(&find_cli(), &bicep, Some(&bp), &work).expect("Bicep CLI (run the tests in Docker)");
    assert!(!work.exists(), "the work folder is removed");
    let params = params.unwrap();
    assert!(params.contains("\"adminPassword\"") && params.contains("\"value\": \"\""), "the secret is blank: {params}");
    let e = import_template("P", &tpl, Some(&params), "eastus2", "p").unwrap().estimate;
    let fw = e.resources.iter().find(|r| r.kind == "firewall").unwrap();
    assert_eq!(fw.params.get("tier").map(String::as_str), Some("Standard"), "the .bicepparam value wins over the default");
}
