//! Prerequisites panel (task 010, decision 13; the spec "Prerequisites").
//!
//! Finds Bicep CLI, Azure CLI and LM Studio, and installs a missing one with winget after the
//! user confirms in the UI. Only the fixed package IDs below ever reach winget, and winget is
//! started directly with an argument list (no shell) and no console window.

use azprice_bicep::{find_cli, BicepCli};
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy)]
pub struct Tool {
    pub id: &'static str,
    pub name: &'static str,
    pub winget_id: &'static str,
    pub publisher: &'static str,
    /// The version checked on 2026-12-03; winget installs the latest.
    pub checked_version: &'static str,
    pub licence: &'static str,
    pub licence_url: &'static str,
    pub required: bool,
    pub needed_for: &'static str,
}

pub const TOOLS: [Tool; 3] = [
    Tool {
        id: "bicep",
        name: "Bicep CLI",
        winget_id: "Microsoft.Bicep",
        publisher: "Microsoft",
        checked_version: "0.49.2",
        licence: "MIT",
        licence_url: "https://github.com/Azure/bicep/blob/main/LICENSE",
        required: true,
        needed_for: "Compiling and linting Bicep builds. A build is never Validated without it.",
    },
    Tool {
        id: "azure-cli",
        name: "Azure CLI",
        winget_id: "Microsoft.AzureCLI",
        publisher: "Microsoft",
        checked_version: "2.94.0",
        licence: "MIT",
        licence_url: "https://github.com/Azure/azure-cli/blob/dev/LICENSE",
        required: false,
        needed_for: "Running what-if and deploying a build yourself. Installs machine-wide, so Windows asks for admin rights.",
    },
    Tool {
        id: "lm-studio",
        name: "LM Studio",
        winget_id: "ElementLabs.LMStudio",
        publisher: "Element Labs",
        checked_version: "",
        licence: "Freeware",
        licence_url: "https://lmstudio.ai/terms",
        required: false,
        needed_for: "Only for a local AI model (the OpenAI-compatible URL provider in AI Setup).",
    },
];

pub const NO_WINGET: &str = "winget not found. On a managed PC, install the tool from Company Portal; otherwise get winget (App Installer) from the Microsoft Store, or download the tool from its official page.";

/// The tool for a fixed id. Anything else is rejected before a process starts.
pub fn tool(id: &str) -> Result<&'static Tool, String> {
    TOOLS.iter().find(|t| t.id == id).ok_or_else(|| format!("Unknown prerequisite '{id}'."))
}

/// The exact winget arguments from the spec.
pub fn install_args(t: &Tool) -> Vec<&'static str> {
    vec![
        "install",
        "--id",
        t.winget_id,
        "--exact",
        "--source",
        "winget",
        "--silent",
        "--accept-package-agreements",
        "--accept-source-agreements",
        "--disable-interactivity",
    ]
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Prereq {
    pub id: &'static str,
    pub name: &'static str,
    pub required: bool,
    pub found: bool,
    pub version: String,
    /// Where it was found, or why it is missing.
    pub detail: String,
    pub needed_for: &'static str,
    pub winget_id: &'static str,
    pub publisher: &'static str,
    pub checked_version: &'static str,
    pub licence: &'static str,
    pub licence_url: &'static str,
}

fn command(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

fn output(exe: &Path, args: &[&str]) -> Option<String> {
    let out = command(exe).args(args).stdin(Stdio::null()).output().ok()?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    out.status.success().then_some(text)
}

/// "Bicep CLI version 0.49.2 (abc)" -> "0.49.2"; `az version` JSON -> its "azure-cli" value.
pub fn parse_version(text: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(text.trim()) {
        if let Some(s) = v["azure-cli"].as_str() {
            return s.to_string();
        }
    }
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_ascii_digit() && c != '.'))
        .find(|w| w.split('.').count() >= 3 && w.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())))
        .unwrap_or("")
        .to_string()
}

fn on_path(names: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

pub fn find_winget() -> Option<PathBuf> {
    // Check the trusted WindowsApps location first before searching user-writable PATH entries.
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let p = PathBuf::from(local).join("Microsoft").join("WindowsApps").join("winget.exe");
        if p.exists() {
            return Some(p);
        }
    }
    on_path(&["winget.exe"])
}

fn detect(t: &Tool) -> Prereq {
    let (found, version, detail) = match t.id {
        "bicep" => match find_cli() {
            BicepCli::Bicep(p) => {
                let v = output(&p, &["--version"]).map(|o| parse_version(&o)).unwrap_or_default();
                (true, v, p.display().to_string())
            }
            BicepCli::Az(p) => match output(&p, &["bicep", "version"]) {
                Some(o) => (true, parse_version(&o), format!("Through the Azure CLI ({})", p.display())),
                None => (false, String::new(), "The Azure CLI is installed but its Bicep is not. Install Bicep CLI.".into()),
            },
            BicepCli::None => (false, String::new(), "Not found on PATH.".into()),
        },
        "azure-cli" => match on_path(&["az.cmd", "az.exe", "az"]) {
            Some(p) => {
                let v = output(&p, &["version", "--output", "json"]).map(|o| parse_version(&o)).unwrap_or_default();
                (true, v, p.display().to_string())
            }
            None => (false, String::new(), "Not found on PATH.".into()),
        },
        _ => {
            let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
            let candidates = [
                home.map(|h| h.join(".lmstudio").join("bin").join("lms.exe")),
                std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Programs").join("LM Studio").join("LM Studio.exe")),
                std::env::var_os("ProgramFiles").map(|d| PathBuf::from(d).join("LM Studio").join("LM Studio.exe")),
            ];
            match candidates.into_iter().flatten().find(|p| p.exists()) {
                Some(p) => (true, String::new(), p.display().to_string()),
                None => (false, String::new(), "Not installed.".into()),
            }
        }
    };
    Prereq {
        id: t.id,
        name: t.name,
        required: t.required,
        found,
        version,
        detail,
        needed_for: t.needed_for,
        winget_id: t.winget_id,
        publisher: t.publisher,
        checked_version: t.checked_version,
        licence: t.licence,
        licence_url: t.licence_url,
    }
}

pub fn status() -> Vec<Prereq> {
    TOOLS.iter().map(detect).collect()
}

/// Splits winget's output (which redraws progress with `\r`) into lines worth showing.
pub fn clean_lines(chunk: &str) -> Vec<String> {
    chunk
        .split(['\r', '\n'])
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        // Spinner frames and progress bars.
        .filter(|l| !l.chars().all(|c| matches!(c, '-' | '\\' | '|' | '/' | ' ')))
        .filter(|l| !l.contains('█') && !l.contains('▒'))
        .map(String::from)
        .collect()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallResult {
    pub ok: bool,
    pub exit_code: Option<i32>,
    pub message: String,
    pub status: Vec<Prereq>,
}

/// Runs winget for one fixed tool, sending each output line to `on_line`, then re-detects.
/// `winget` is passed in so tests can run without it.
pub fn install(id: &str, winget: Option<PathBuf>, mut on_line: impl FnMut(String)) -> Result<InstallResult, String> {
    let t = tool(id)?; // 1. reject unknown ids before anything runs
    let Some(winget) = winget else {
        return Ok(InstallResult { ok: false, exit_code: None, message: NO_WINGET.into(), status: status() });
    };
    let mut child = command(&winget)
        .args(install_args(t))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start winget: {e}"))?;
    let err = child.stderr.take();
    let stdout = child.stdout.take();
    // Drain stderr concurrently so winget cannot deadlock if stderr exceeds the OS pipe buffer.
    let err_text = std::thread::scope(|s| {
        let err_handle = s.spawn(move || {
            let mut text = String::new();
            if let Some(mut e) = err {
                let _ = e.read_to_string(&mut text);
            }
            text
        });
        if let Some(mut out) = stdout {
            let mut buf = [0u8; 4096];
            while let Ok(n) = out.read(&mut buf) {
                if n == 0 {
                    break;
                }
                for l in clean_lines(&String::from_utf8_lossy(&buf[..n])) {
                    on_line(l);
                }
            }
        }
        err_handle.join().unwrap_or_default()
    });
    for l in clean_lines(&err_text) {
        on_line(l);
    }
    let code = child.wait().map_err(|e| e.to_string())?.code();
    refresh_path();
    let status = status();
    let found = status.iter().any(|p| p.id == t.id && p.found);
    let ok = code == Some(0) && found;
    let message = match (code, found) {
        (Some(0), true) => format!("{} is installed.", t.name),
        (Some(0), false) => format!("winget finished, but {} was not found yet. Restart the app; if it is still missing, install it from Company Portal.", t.name),
        (c, _) => format!(
            "winget stopped with exit code {}. If this PC is managed and you have no admin rights, install {} from Company Portal.",
            c.map(|c| c.to_string()).unwrap_or_else(|| "none".into()),
            t.name
        ),
    };
    Ok(InstallResult { ok, exit_code: code, message, status })
}

/// Expands `%NAME%` references from the process environment.
pub fn expand_env(s: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) if j > 0 => {
                let name = &after[..j];
                match lookup(name) {
                    Some(v) => out.push_str(&v),
                    None => out.push_str(&rest[i..i + j + 2]),
                }
                rest = &after[j + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// An installer changes PATH in the registry, not in this running app. Read it again so a tool
/// installed a moment ago is found without a restart. Keeps any entries the app started with.
pub fn refresh_path() {
    #[cfg(windows)]
    {
        use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        use winreg::RegKey;
        let read = |root, key: &str| -> String {
            RegKey::predef(root).open_subkey(key).and_then(|k| k.get_value::<String, _>("Path")).unwrap_or_default()
        };
        let machine = read(HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment");
        let user = read(HKEY_CURRENT_USER, "Environment");
        let lookup = |n: &str| std::env::var(n).ok();
        let mut parts: Vec<String> = Vec::new();
        for p in [machine, user, std::env::var("PATH").unwrap_or_default()] {
            for e in expand_env(&p, lookup).split(';') {
                let e = e.trim();
                if !e.is_empty() && !parts.iter().any(|x| x.eq_ignore_ascii_case(e)) {
                    parts.push(e.to_string());
                }
            }
        }
        std::env::set_var("PATH", parts.join(";"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_ids_are_rejected_before_any_process() {
        let mut lines = 0;
        let err = install("anything-else", Some(PathBuf::from("C:/does/not/exist/winget.exe")), |_| lines += 1).unwrap_err();
        assert!(err.contains("Unknown prerequisite"), "{err}");
        assert_eq!(lines, 0);
        assert!(install("bicep; calc.exe", None, |_| {}).is_err());
    }

    #[test]
    fn without_winget_the_result_says_so() {
        let r = install("bicep", None, |_| {}).unwrap();
        assert!(!r.ok);
        assert!(r.message.starts_with("winget not found") && r.message.contains("Company Portal"), "{}", r.message);
        assert_eq!(r.status.len(), 3);
    }

    #[test]
    fn winget_gets_the_exact_spec_arguments() {
        let a = install_args(tool("bicep").unwrap());
        assert_eq!(&a[..9], ["install", "--id", "Microsoft.Bicep", "--exact", "--source", "winget", "--silent", "--accept-package-agreements", "--accept-source-agreements"]);
        assert_eq!(install_args(tool("azure-cli").unwrap())[2], "Microsoft.AzureCLI");
        assert_eq!(install_args(tool("lm-studio").unwrap())[2], "ElementLabs.LMStudio");
    }

    #[test]
    fn bicep_is_required_and_the_others_optional() {
        assert!(tool("bicep").unwrap().required);
        assert!(!tool("azure-cli").unwrap().required && !tool("lm-studio").unwrap().required);
    }

    #[test]
    fn versions_parse() {
        assert_eq!(parse_version("Bicep CLI version 0.49.2 (a1b2c3d4e5)"), "0.49.2");
        assert_eq!(parse_version(r#"{"azure-cli": "2.94.0", "azure-cli-core": "2.94.0"}"#), "2.94.0");
        assert_eq!(parse_version("nothing here"), "");
    }

    #[test]
    fn winget_output_is_cleaned() {
        let raw = "\r   - \r   \\ \r   | \rFound Bicep CLI [Microsoft.Bicep] Version 0.49.2\r\n  ██████▒▒▒▒  2.00 MB / 5.00 MB\rSuccessfully installed\r\n";
        assert_eq!(clean_lines(raw), vec!["Found Bicep CLI [Microsoft.Bicep] Version 0.49.2", "Successfully installed"]);
    }

    #[test]
    fn env_vars_expand() {
        let look = |n: &str| (n == "USERPROFILE").then(|| "C:\\Users\\me".to_string());
        assert_eq!(expand_env("%USERPROFILE%\\bin;%MISSING%\\x;50%", look), "C:\\Users\\me\\bin;%MISSING%\\x;50%");
    }
}
