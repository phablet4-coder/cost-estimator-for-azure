//! Saved builds for the library (task 007): making a build, checking it, marking it stale, exporting it.
//!
//! The store in `azprice-core` keeps the metadata in columns and `BuildBody` as JSON.
//! Check order (decision 12): design rules, then the Bicep compiler, then the linter. A build is
//! only Validated when the compiler really ran; with no CLI it stays Draft.

use crate::generate::{generate, BicepFiles};
use crate::header::{cost_header, fingerprint};
use crate::rules::{check_rules, Finding, Severity};
use crate::values::values_for;
use azprice_core::engine::EstimateResult;
use azprice_core::model::Estimate;
use azprice_core::store::BicepBuildMeta;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::str::FromStr;

pub const NO_CLI_MESSAGE: &str = "Bicep CLI not found. Install it with the Prerequisites button (or `winget install Microsoft.Bicep`), then check again. The build stays Draft until the compiler has run.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildStatus {
    Draft,
    Validated,
    Failed,
}

impl BuildStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            BuildStatus::Draft => "Draft",
            BuildStatus::Validated => "Validated",
            BuildStatus::Failed => "Failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckStep {
    /// "rules", "build" or "lint".
    pub name: String,
    pub ok: bool,
    pub output: String,
}

/// What the store keeps as JSON in `bicep_builds.body`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildBody {
    pub files: BicepFiles,
    pub answers: BTreeMap<String, String>,
    /// The priced estimate when the build was made (`EstimateResult` as JSON).
    pub cost: serde_json::Value,
    pub findings: Vec<Finding>,
    #[serde(default)]
    pub checks: Vec<CheckStep>,
    /// The last check's outcome in one sentence, for the library list.
    #[serde(default)]
    pub message: String,
    /// The AI review (task 009): advice only, cleared whenever the build is checked again.
    #[serde(default)]
    pub advice: Option<crate::review::Advice>,
}

/// A build as the app sees it. `stale` is worked out when the build is opened, never stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BicepBuild {
    pub meta: BicepBuildMeta,
    pub body: BuildBody,
    #[serde(default)]
    pub stale: bool,
}

impl BicepBuild {
    pub fn status(&self) -> BuildStatus {
        match self.meta.status.as_str() {
            "Validated" => BuildStatus::Validated,
            "Failed" => BuildStatus::Failed,
            _ => BuildStatus::Draft,
        }
    }

    pub fn body_json(&self) -> Result<String, String> {
        serde_json::to_string(&self.body).map_err(|e| e.to_string())
    }

    pub fn from_row(meta: BicepBuildMeta, body: &str) -> Result<BicepBuild, String> {
        let body = serde_json::from_str(body).map_err(|e| format!("Saved build {} is unreadable: {e}", meta.id))?;
        Ok(BicepBuild { meta, body, stale: false })
    }
}

/// Makes a new, unsaved Draft build. `mode` is "auto" (every value a default) or "guided" (answers).
pub fn new_build(id: &str, est: &Estimate, priced: &EstimateResult, mode: &str, answers: &BTreeMap<String, String>, now_iso: &str) -> Result<BicepBuild, String> {
    let answers = match mode {
        "auto" => BTreeMap::new(),
        "guided" => answers.clone(),
        other => return Err(format!("Unknown build mode '{other}'; use auto or guided.")),
    };
    let fp = fingerprint(est);
    let values = crate::values::with_law_tiers(values_for(est, &answers), priced);
    let header = cost_header(est, priced, &fp, now_iso.get(..10).unwrap_or(now_iso));
    let files = generate(est, &values, &header);
    let findings = check_rules(est, &values);
    Ok(BicepBuild {
        meta: BicepBuildMeta {
            id: id.into(),
            name: est.name.clone(),
            estimate_id: est.id.clone(),
            fingerprint: fp,
            mode: mode.into(),
            created_at: now_iso.into(),
            updated_at: now_iso.into(),
            total: priced.totals.monthly.round_dp(2).to_string(),
            status: BuildStatus::Draft.as_str().into(),
        },
        body: BuildBody {
            files,
            answers,
            cost: serde_json::to_value(priced).map_err(|e| e.to_string())?,
            findings,
            checks: vec![],
            message: "Not checked yet.".into(),
            advice: None,
        },
        stale: false,
    })
}

/// True when the estimate changed since the build was made: a different total, or different
/// resources (fingerprint), either of which makes the files or the cost header out of date.
pub fn is_stale(build: &BicepBuild, est: &Estimate, priced: &EstimateResult) -> bool {
    let snapshot = Decimal::from_str(&build.meta.total).ok();
    snapshot != Some(priced.totals.monthly.round_dp(2)) || fingerprint(est) != build.meta.fingerprint
}

// -- Bicep CLI ------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum BicepCli {
    /// The standalone `bicep` executable.
    Bicep(PathBuf),
    /// The Azure CLI, which runs Bicep as `az bicep ...`.
    Az(PathBuf),
    None,
}

/// Looks for `bicep` on PATH, else `az`.
pub fn find_cli() -> BicepCli {
    find_cli_in(std::env::var_os("PATH").as_deref())
}

pub fn find_cli_in(path_var: Option<&OsStr>) -> BicepCli {
    let dirs: Vec<PathBuf> = path_var.map(|p| std::env::split_paths(p).collect()).unwrap_or_default();
    let find = |names: &[&str]| dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file());
    if let Some(p) = find(if cfg!(windows) { &["bicep.exe"] } else { &["bicep"] }) {
        return BicepCli::Bicep(p);
    }
    if let Some(p) = find(if cfg!(windows) { &["az.cmd", "az.exe"] } else { &["az"] }) {
        return BicepCli::Az(p);
    }
    BicepCli::None
}

/// Compiles a Bicep file to an ARM template (JSON) for the template importer, with its `.bicepparam`
/// file when given (then also returns the parameters JSON). `work_dir` is emptied and gets
/// `main.bicep` (and `main.bicepparam`); registry modules (`br/public:`) are restored, which needs
/// internet the first time. Local modules are not available here; see `compile_folder_to_arm`.
pub fn compile_to_arm(cli: &BicepCli, bicep: &str, bicepparam: Option<&str>, work_dir: &Path) -> Result<(String, Option<String>), String> {
    let files = [("main.bicep".to_string(), bicep.to_string())];
    compile_folder_to_arm(cli, &files, "main.bicep", bicepparam, work_dir)
}

/// File types an imported folder may bring: Bicep and the text files its `load*` functions read.
/// Anything else (including `bicepconfig.json` and `.bicepparam`) is refused or left out by the page.
const FOLDER_EXTENSIONS: &[&str] = &["bicep", "json", "yaml", "yml", "txt", "sh", "ps1", "conf", "xml"];
const FOLDER_MAX_FILES: usize = 500;
const FOLDER_MAX_BYTES: usize = 5_000_000;

/// True for a relative `a/b/c.ext` path that stays inside the work folder: no drive, root, `..`,
/// backslash, quote or control character.
fn safe_relative(path: &str) -> bool {
    !path.chars().any(|c| c.is_control() || matches!(c, '\\' | ':' | '\''))
        && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
}

fn check_folder(files: &[(String, String)], entry: &str) -> Result<(), String> {
    if files.len() > FOLDER_MAX_FILES || files.iter().map(|(_, c)| c.len()).sum::<usize>() > FOLDER_MAX_BYTES {
        return Err(format!("That folder is too large to import: the limit is {FOLDER_MAX_FILES} files and {} MB.", FOLDER_MAX_BYTES / 1_000_000));
    }
    for (path, _) in files {
        let lower = path.to_ascii_lowercase();
        let known = lower.rsplit_once('.').is_some_and(|(_, ext)| FOLDER_EXTENSIONS.contains(&ext));
        if !safe_relative(path) || !known || lower.rsplit('/').next() == Some("bicepconfig.json") {
            return Err(format!("The folder has a file the importer does not accept: {path}"));
        }
    }
    if !entry.ends_with(".bicep") || !files.iter().any(|(p, _)| p == entry) {
        return Err(format!("The main Bicep file '{entry}' is not in the folder."));
    }
    Ok(())
}

/// Like `compile_to_arm`, for a Bicep file with local modules: `files` are (relative path, text)
/// pairs from one folder, `entry` the file to compile. Everything is written under `work_dir`,
/// which is removed afterwards. The `.bicepparam` is retargeted at `entry`, wherever it came from.
pub fn compile_folder_to_arm(cli: &BicepCli, files: &[(String, String)], entry: &str, bicepparam: Option<&str>, work_dir: &Path) -> Result<(String, Option<String>), String> {
    check_folder(files, entry)?;
    for (path, content) in files {
        crate::confine::check_file(path, content)?;
    }
    let _ = std::fs::remove_dir_all(work_dir);
    let result = write_folder(files, work_dir).and_then(|()| compile_in(cli, entry, bicepparam.map(str::trim).filter(|p| !p.is_empty()), work_dir));
    let _ = std::fs::remove_dir_all(work_dir);
    result
}

fn write_folder(files: &[(String, String)], work_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(work_dir).map_err(|e| format!("Could not create {}: {e}", work_dir.display()))?;
    for (path, content) in files {
        let target = work_dir.join(path);
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
        }
        std::fs::write(&target, content).map_err(|e| format!("Could not write {path}: {e}"))?;
    }
    Ok(())
}

fn compile_in(cli: &BicepCli, entry: &str, bicepparam: Option<&str>, work_dir: &Path) -> Result<(String, Option<String>), String> {
    // The parameters file sits next to the entry file, so its `using` line is just the file name.
    let (dir, file) = entry.rsplit_once('/').map_or(("", entry), |(d, f)| (d, f));
    let params_path = if dir.is_empty() { "azprice-import.bicepparam".to_string() } else { format!("{dir}/azprice-import.bicepparam") };
    if let Some(bp) = bicepparam {
        let text = params_for_import(bp)?.replace("using './main.bicep'\n", &format!("using './{file}'\n"));
        crate::confine::check_file(&params_path, &text)?;
        std::fs::write(work_dir.join(&params_path), text).map_err(|e| format!("Could not write the parameters file: {e}"))?;
    }
    // "./" keeps a file name starting with "-" from being read as an option.
    let source = format!("./{}", if bicepparam.is_some() { &params_path } else { entry });
    let args: Vec<&str> = match (cli, bicepparam.is_some()) {
        (BicepCli::Bicep(_), false) => vec!["build", &source, "--stdout"],
        (BicepCli::Bicep(_), true) => vec!["build-params", &source, "--stdout"],
        (BicepCli::Az(_), false) => vec!["bicep", "build", "--file", &source, "--stdout"],
        (BicepCli::Az(_), true) => vec!["bicep", "build-params", "--file", &source, "--stdout"],
        (BicepCli::None, _) => {
            return Err("Bicep CLI not found, so the Bicep file cannot be compiled. Install it with the Prerequisites button (or `winget install Microsoft.Bicep`), or import the compiled ARM template (JSON) instead.".into())
        }
    };
    let exe = match cli {
        BicepCli::Bicep(p) | BicepCli::Az(p) => p,
        BicepCli::None => unreachable!(),
    };
    let mut cmd = Command::new(exe);
    cmd.args(&args).current_dir(work_dir);
    // A cleared environment: the CLI gets only the system variables it needs to run and restore
    // modules, so no way of reading the environment from the file can reach a secret.
    cmd.env_clear();
    for (k, v) in std::env::vars_os() {
        if cli_env_allowed(&k.to_string_lossy()) {
            cmd.env(k, v);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().map_err(|e| format!("Could not run {}: {e}", exe.display()))?;
    if !out.status.success() {
        let err: String = String::from_utf8_lossy(&out.stderr).lines().filter(|l| l.contains("Error")).take(10).collect::<Vec<_>>().join("\n");
        return Err(format!("The Bicep file does not compile. If it uses local modules (./x.bicep), use Open folder so they come with it.\n{err}"));
    }
    let text = String::from_utf8(out.stdout).map_err(|_| "The compiled template is not UTF-8.".to_string())?;
    if bicepparam.is_none() {
        return Ok((text, None));
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct BuiltParams {
        parameters_json: String,
        template_json: Option<String>,
    }
    let built: BuiltParams = serde_json::from_str(text.trim()).map_err(|e| format!("Unexpected output from bicep build-params: {e}"))?;
    let template = built.template_json.ok_or("bicep build-params returned no template.")?;
    Ok((template, Some(built.parameters_json)))
}

/// Environment variables the Bicep CLI (or az) keeps when it compiles an imported file: the system
/// paths and profile folders it needs to start and to cache registry modules. Nothing else.
pub fn cli_env_allowed(name: &str) -> bool {
    const KEEP: &[&str] = &[
        "PATH", "PATHEXT", "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC", "TEMP", "TMP", "TMPDIR", "HOME", "USERPROFILE", "HOMEDRIVE", "HOMEPATH",
        "LOCALAPPDATA", "APPDATA", "PROGRAMDATA", "PROGRAMFILES", "PROGRAMFILES(X86)", "PROGRAMW6432", "COMMONPROGRAMFILES", "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE", "OS", "LANG", "LC_ALL", "XDG_CACHE_HOME", "AZURE_CONFIG_DIR",
        "HTTPS_PROXY", "HTTP_PROXY", "NO_PROXY",
    ];
    let upper = name.to_ascii_uppercase();
    KEEP.contains(&upper.as_str()) || upper.starts_with("DOTNET_")
}

/// A `.bicepparam` file made ready for import: its `using` line points at `./main.bicep`, and every
/// `readEnvironmentVariable(...)` becomes `''`. A file that still mentions an environment or external
/// input function after that (another spelling, spacing or comment) is refused, and the CLI runs with
/// a cleared environment anyway (`cli_env_allowed`). Such parameters are not priced.
pub fn params_for_import(bicepparam: &str) -> Result<String, String> {
    let mut out = String::with_capacity(bicepparam.len());
    for line in bicepparam.lines() {
        if line.trim_start().strip_prefix("using").is_some_and(|r| r.starts_with(char::is_whitespace)) {
            out.push_str("using './main.bicep'\n");
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    let out = blank_env_reads(&out);
    let lower = out.to_ascii_lowercase();
    if ["readenvironmentvariable", "externalinput"].iter().any(|f| lower.contains(f)) {
        return Err("The .bicepparam reads environment variables or external inputs in a form the importer cannot blank. Write them as readEnvironmentVariable('NAME'), or import without the parameters file.".into());
    }
    Ok(out)
}

fn replace_env_reads(s: &str, replacement: &str) -> String {
    const CALL: &str = "readEnvironmentVariable(";
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(CALL) {
        let mut head = &rest[..i];
        if let Some(h) = head.strip_suffix("sys.") {
            head = h;
        }
        out.push_str(head);
        // Find the closing parenthesis, skipping quoted strings (\' escapes a quote in Bicep).
        let bytes = rest.as_bytes();
        let (mut j, mut depth, mut in_str) = (i + CALL.len(), 1, false);
        while j < bytes.len() && depth > 0 {
            match bytes[j] {
                b'\\' if in_str && j + 1 < bytes.len() => j += 1,
                b'\'' => in_str = !in_str,
                b'(' if !in_str => depth += 1,
                b')' if !in_str => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        out.push_str(replacement);
        rest = &rest[j.min(rest.len())..];
    }
    out.push_str(rest);
    out
}

fn blank_env_reads(s: &str) -> String {
    replace_env_reads(s, "''")
}

fn run(cli: &BicepCli, dir: &Path, step: &str) -> CheckStep {
    let (exe, args): (&PathBuf, Vec<&str>) = match (cli, step) {
        (BicepCli::Bicep(p), "build") => (p, vec!["build", "main.bicep", "--outfile", "main.json"]),
        (BicepCli::Bicep(p), "build-params") => (p, vec!["build-params", "check.bicepparam", "--outfile", "check.parameters.json"]),
        (BicepCli::Bicep(p), _) => (p, vec!["lint", "main.bicep"]),
        (BicepCli::Az(p), "build") => (p, vec!["bicep", "build", "--file", "main.bicep", "--outfile", "main.json"]),
        (BicepCli::Az(p), "build-params") => (p, vec!["bicep", "build-params", "--file", "check.bicepparam", "--outfile", "check.parameters.json"]),
        (BicepCli::Az(p), _) => (p, vec!["bicep", "lint", "--file", "main.bicep"]),
        (BicepCli::None, _) => return CheckStep { name: step.into(), ok: false, output: NO_CLI_MESSAGE.into() },
    };
    let mut cmd = Command::new(exe);
    cmd.args(&args).current_dir(dir);
    // Clear the environment (same rule as compile_to_arm, task 023) so build/lint/build-params
    // can never read arbitrary environment variables from the host.
    cmd.env_clear();
    for (k, v) in std::env::vars_os() {
        if cli_env_allowed(&k.to_string_lossy()) {
            cmd.env(k, v);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flashes up.
    }
    match cmd.output() {
        Ok(out) => {
            let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim().to_string();
            CheckStep { name: step.into(), ok: out.status.success() && !text.contains(": Error "), output: text }
        }
        Err(e) => CheckStep { name: step.into(), ok: false, output: format!("Could not run {}: {e}", exe.display()) },
    }
}

/// Runs the checks in order and updates the build's status, steps and message.
/// `work_dir` is emptied and gets the files; restoring the modules needs internet the first time.
pub fn check_build(build: &mut BicepBuild, est: &Estimate, cli: &BicepCli, work_dir: &Path, now_iso: &str) {
    let mut steps = Vec::new();
    let (status, message) = (|| {
        // 1. Design rules (task 005).
        let values = values_for(est, &build.body.answers);
        build.body.findings = check_rules(est, &values);
        let errors: Vec<&Finding> = build.body.findings.iter().filter(|f| f.severity == Severity::Error).collect();
        steps.push(CheckStep {
            name: "rules".into(),
            ok: errors.is_empty(),
            output: build.body.findings.iter().map(|f| format!("{:?} {}: {}", f.severity, f.resource_id, f.message)).collect::<Vec<_>>().join("\n"),
        });
        if !errors.is_empty() {
            return (BuildStatus::Failed, format!("{} design rule error(s). Fix the estimate, then generate again.", errors.len()));
        }
        // 2. Compiler. Without one the build is never Validated.
        if *cli == BicepCli::None {
            steps.push(run(cli, work_dir, "build"));
            return (BuildStatus::Draft, NO_CLI_MESSAGE.to_string());
        }
        let _ = std::fs::remove_dir_all(work_dir);
        if let Err(e) = std::fs::create_dir_all(work_dir).and_then(|_| write_files(&build.body.files, work_dir)) {
            return (BuildStatus::Draft, format!("Could not write the files to check them: {e}"));
        }
        let b = run(cli, work_dir, "build");
        let ok = b.ok;
        steps.push(b);
        if !ok {
            return (BuildStatus::Failed, "Bicep build failed. See the compiler output.".into());
        }
        // 3. Linter.
        let l = run(cli, work_dir, "lint");
        let (ok, warnings) = (l.ok, l.output.lines().filter(|x| x.contains(": Warning ")).count());
        steps.push(l);
        if !ok {
            return (BuildStatus::Failed, "Bicep lint failed. See the linter output.".into());
        }
        // 4. Parameters file validation (with readEnvironmentVariable replaced by a dummy
        // 16-char placeholder so @minLength(12) secret parameters validate without reading real env).
        if !build.body.files.main_bicepparam.trim().is_empty() {
            let safe_params = replace_env_reads(&build.body.files.main_bicepparam, "'placeholder-1234'");
            if let Ok(()) = std::fs::write(work_dir.join("check.bicepparam"), safe_params) {
                let p = run(cli, work_dir, "build-params");
                let p_ok = p.ok;
                steps.push(p);
                if !p_ok {
                    return (BuildStatus::Failed, "Bicep parameters check failed. See the compiler output.".into());
                }
            }
        }
        let w = if warnings > 0 { format!(" with {warnings} linter warning(s)") } else { String::new() };
        (BuildStatus::Validated, format!("Rules, build, lint and params passed{w}."))
    })();
    build.body.checks = steps;
    build.body.message = message;
    build.body.advice = None; // it was about the previous check
    build.meta.status = status.as_str().into();
    build.meta.updated_at = now_iso.into();
}

fn write_files(f: &BicepFiles, dir: &Path) -> std::io::Result<()> {
    std::fs::write(dir.join("main.bicep"), &f.main_bicep)?;
    std::fs::write(dir.join("main.bicepparam"), &f.main_bicepparam)?;
    std::fs::write(dir.join("README.md"), &f.readme)
}

/// Writes the three files to `folder`. Refuses to overwrite files that are already there (atomically).
pub fn export_files(f: &BicepFiles, folder: &Path) -> Result<Vec<PathBuf>, String> {
    use std::io::Write;
    if !folder.is_dir() {
        return Err(format!("Folder not found: {}", folder.display()));
    }
    let items = [
        ("main.bicep", f.main_bicep.as_bytes()),
        ("main.bicepparam", f.main_bicepparam.as_bytes()),
        ("README.md", f.readme.as_bytes()),
    ];
    let mut created = Vec::new();
    for (name, bytes) in items {
        let path = folder.join(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(e) = file.write_all(bytes) {
                    for p in &created {
                        let _ = std::fs::remove_file(p);
                    }
                    let _ = std::fs::remove_file(&path);
                    return Err(e.to_string());
                }
                created.push(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                for p in &created {
                    let _ = std::fs::remove_file(p);
                }
                return Err(format!("{name} already exists in {}. Choose an empty folder.", folder.display()));
            }
            Err(e) => {
                for p in &created {
                    let _ = std::fs::remove_file(p);
                }
                return Err(e.to_string());
            }
        }
    }
    Ok(created)
}

/// Seconds since 1970 as `YYYY-MM-DDTHH:MM:SSZ` (UTC).
pub fn iso_utc(epoch: i64) -> String {
    let (days, secs) = (epoch.div_euclid(86_400), epoch.rem_euclid(86_400));
    // Civil date from days (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
}
