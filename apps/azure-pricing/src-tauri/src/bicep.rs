//! Bicep builder commands (task 007). The logic lives in the `azprice-bicep` crate; these only load,
//! price and save. Nothing here writes Bicep or approves a build.

use crate::{ai, blocking, consent_for, lock, prices, St};
use azprice_bicep::{apply_advice, check_build, export_files, find_cli, is_stale, iso_utc, new_build, questions_for, BicepBuild, WizardQuestion};
use azprice_core::engine::{price_estimate, EstimateResult};
use azprice_core::model::Estimate;
use azprice_core::store::{BicepBuildMeta, Store};
use reqwest::blocking::Client;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static CHECK_SEQ: AtomicU64 = AtomicU64::new(1);

fn validate_build_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("Invalid Bicep build id.".into());
    }
    Ok(())
}

fn load_estimate(store: &Mutex<Store>, id: &str) -> Result<Estimate, String> {
    lock(store)?.get_estimate(id)?.ok_or_else(|| format!("Estimate {id} was not found. Save the estimate first."))
}

fn load_build(store: &Mutex<Store>, id: &str) -> Result<BicepBuild, String> {
    let (meta, body) = lock(store)?.get_bicep_build(id)?.ok_or_else(|| format!("Bicep build {id} was not found."))?;
    BicepBuild::from_row(meta, &body)
}

fn save(store: &Mutex<Store>, b: &BicepBuild) -> Result<(), String> {
    lock(store)?.save_bicep_build(&b.meta, &b.body_json()?)
}

/// Prices through the same cache as the estimate page; never refreshes from here.
fn reprice(store: &Arc<Mutex<Store>>, http: &Client, est: &Estimate) -> EstimateResult {
    let mut src = prices::CachedApi::new(store, http, false);
    price_estimate(est, &mut src)
}

/// Sets `stale` (never stored): true when the estimate or its total changed since the build.
fn with_stale(store: &Arc<Mutex<Store>>, http: &Client, mut b: BicepBuild) -> BicepBuild {
    let est = lock(store).ok().and_then(|s| s.get_estimate(&b.meta.estimate_id).ok().flatten());
    b.stale = match est {
        Some(est) => {
            let priced = reprice(store, http, &est);
            is_stale(&b, &est, &priced)
        }
        None => true,
    };
    b
}

fn now() -> String {
    iso_utc(prices::now_epoch())
}

#[tauri::command]
pub fn bicep_questions(state: St, estimate_id: String) -> Result<Vec<WizardQuestion>, String> {
    Ok(questions_for(&load_estimate(&state.store, &estimate_id)?))
}

/// Makes an unsaved Draft build. `mode` is "auto" or "guided".
#[tauri::command]
pub async fn bicep_generate(state: St<'_>, estimate_id: String, mode: String, answers: BTreeMap<String, String>) -> Result<BicepBuild, String> {
    let (store, http) = (state.store.clone(), state.http.clone());
    blocking(move || {
        let est = load_estimate(&store, &estimate_id)?;
        let priced = reprice(&store, &http, &est);
        let ts = now();
        let id = format!("b{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        new_build(&id, &est, &priced, &mode, &answers, &ts)
    })
    .await
}

/// Runs rules, `bicep build` and `bicep lint` in order and saves the result.
#[tauri::command]
pub async fn bicep_check(state: St<'_>, build_id: String) -> Result<BicepBuild, String> {
    validate_build_id(&build_id)?;
    let store = state.store.clone();
    // App-owned temp folder name (never derived from user/IPC input) so remove_dir_all cannot escape.
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let seq = CHECK_SEQ.fetch_add(1, Ordering::Relaxed);
    let work = state.data_dir.join("bicep-check").join(format!("c{stamp:x}-{seq}"));
    blocking(move || {
        let mut b = load_build(&store, &build_id)?;
        let est = load_estimate(&store, &b.meta.estimate_id)?;
        check_build(&mut b, &est, &find_cli(), &work, &now());
        let _ = std::fs::remove_dir_all(&work);
        save(&store, &b)?;
        Ok(b)
    })
    .await
}

/// AI review (task 009): asks the chosen provider for advice and stores it on the build. The
/// advice can never change the status, a finding or a file (`apply_advice` writes only `advice`).
#[tauri::command]
pub async fn bicep_ai_review(state: St<'_>, build_id: String) -> Result<BicepBuild, String> {
    validate_build_id(&build_id)?;
    let cfg = lock(&state.ai)?.clone();
    let reviewed = load_build(&state.store, &build_id)?;
    consent_for(&state, &cfg, "This Bicep build (its files, findings and check output)")?;
    let (store, http, http_ai) = (state.store.clone(), state.http.clone(), state.http_ai.clone());
    blocking(move || {
        let kinds: Vec<String> = load_estimate(&store, &reviewed.meta.estimate_id).map(|e| e.resources.into_iter().map(|r| r.kind).collect()).unwrap_or_default();
        let advice = ai::review_build(&http_ai, &cfg, &reviewed, &kinds, &now())?;
        // Reload, compare and save under one lock: the build may have been checked again while
        // the model was thinking, and a newer check must never be overwritten.
        let b = {
            let s = lock(&store)?;
            let (meta, body) = s.get_bicep_build(&build_id)?.ok_or_else(|| format!("Bicep build {build_id} was not found."))?;
            let mut b = BicepBuild::from_row(meta, &body)?;
            if b.meta.updated_at != reviewed.meta.updated_at || b.body.checks != reviewed.body.checks {
                return Err("The build changed while the AI was reviewing it. Run the AI review again.".into());
            }
            apply_advice(&mut b, advice);
            s.save_bicep_build(&b.meta, &b.body_json()?)?;
            b
        };
        Ok(with_stale(&store, &http, b))
    })
    .await
}

#[tauri::command]
pub fn bicep_save(state: St, build: BicepBuild) -> Result<(), String> {
    validate_build_id(&build.meta.id)?;
    let mut b = build;
    // Never trust a client-supplied Validated status: only `bicep_check` may mark a build Validated.
    let existing = lock(&state.store)?
        .get_bicep_build(&b.meta.id)?
        .and_then(|(m, body)| BicepBuild::from_row(m, &body).ok());
    let unchanged_verified = existing
        .as_ref()
        .map(|prev| prev.body.files == b.body.files && prev.meta.status == b.meta.status && prev.body.checks == b.body.checks)
        .unwrap_or(false);
    if !unchanged_verified {
        b.meta.status = "Draft".into();
        b.body.checks.clear();
        b.body.advice = None;
    }
    b.meta.updated_at = now();
    save(&state.store, &b)
}

#[tauri::command]
pub fn bicep_list(state: St) -> Result<Vec<BicepBuildMeta>, String> {
    lock(&state.store)?.list_bicep_builds()
}

/// Opens a build and re-prices its estimate; `stale` is true when the estimate or its total changed,
/// or the estimate was deleted.
#[tauri::command]
pub async fn bicep_get(state: St<'_>, build_id: String) -> Result<BicepBuild, String> {
    let (store, http) = (state.store.clone(), state.http.clone());
    blocking(move || {
        let b = load_build(&store, &build_id)?;
        Ok(with_stale(&store, &http, b))
    })
    .await
}

#[tauri::command]
pub fn bicep_delete(state: St, build_id: String) -> Result<bool, String> {
    lock(&state.store)?.delete_bicep_build(&build_id)
}

/// Writes main.bicep, main.bicepparam and README.md to an empty folder. Returns the paths.
#[tauri::command]
pub fn bicep_export(state: St, build_id: String, folder: String) -> Result<Vec<String>, String> {
    let b = load_build(&state.store, &build_id)?;
    let paths = export_files(&b.body.files, &PathBuf::from(folder))?;
    Ok(paths.into_iter().map(|p| p.to_string_lossy().into_owned()).collect())
}
