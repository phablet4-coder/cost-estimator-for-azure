//! Tauri commands. Each is small, returns `Result<T, String>`, and has a wrapper in `src/lib/api.ts`.
//! Pricing logic lives in the `azprice-core` crate; this file only wires it to the window.

mod ai;
mod bicep;
mod learn;
mod prereq;
mod prices;
mod providers;

use azprice_ai::{apply_choice, key_hint, validate_base_url, Choice, Provider, Remembered, ALL_PROVIDERS};
use azprice_core::alternatives::{evaluate_alternatives, PricedAlternative};
use azprice_core::compare::{compare, Comparison};
use azprice_core::engine::{price_estimate, EstimateResult};
use azprice_core::intake::{
    generate_followup_intake, generate_starter_intake, parse_intake_markdown, IntakeGap,
    IntakeImportResult, IntakeOptions,
};
use azprice_core::model::Estimate;
use azprice_core::price::PriceRow;
use azprice_core::rules::{catalog, KindDef};
use azprice_core::store::{CacheInfo, EstimateSummary, Store};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

static IMPORT_SEQ: AtomicU64 = AtomicU64::new(1);

struct AppState {
    store: Arc<Mutex<Store>>,
    http: Client,
    /// Separate HTTP client with redirects disabled for AI calls so a local endpoint cannot
    /// 302-redirect to an external host (bypassing consent) or leak x-api-key / x-goog-api-key.
    http_ai: Client,
    data_dir: PathBuf,
    ai: Mutex<ai::AiConfig>,
    /// One-time "Allow this time" grants, by provider id, used by the next AI request only.
    consent_once: Mutex<HashSet<String>>,
}

type St<'a> = State<'a, AppState>;

fn lock<T>(m: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>, String> {
    m.lock().map_err(|e| e.to_string())
}

/// Run blocking work (HTTP, SQLite) off the UI thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: String,
    data_dir: String,
    cache: CacheInfo,
    ai_provider: String,
    ai_provider_label: String,
    ai_base_url: String,
    ai_model: String,
}

#[tauri::command]
fn app_info(state: St) -> Result<AppInfo, String> {
    let ai = lock(&state.ai)?.clone();
    Ok(AppInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        data_dir: state.data_dir.to_string_lossy().into(),
        cache: lock(&state.store)?.cache_info()?,
        ai_provider_label: ai.provider().map(|p| p.label()).unwrap_or("").into(),
        ai_provider: ai.provider,
        ai_base_url: ai.base_url,
        ai_model: ai.model,
    })
}

#[tauri::command]
fn get_catalog() -> Vec<KindDef> {
    catalog()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PricedEstimate {
    result: EstimateResult,
    fetched: usize,
    from_cache: usize,
    stale_used: usize,
}

#[tauri::command]
async fn price(state: St<'_>, estimate: Estimate, refresh: bool) -> Result<PricedEstimate, String> {
    let store = state.store.clone();
    let http = state.http.clone();
    blocking(move || {
        let mut src = prices::CachedApi::new(&store, &http, refresh);
        let result = price_estimate(&estimate, &mut src);
        Ok(PricedEstimate { result, fetched: src.fetched, from_cache: src.from_cache, stale_used: src.stale_used })
    })
    .await
}

/// Price two saved estimates through the cache and compare them (A is the baseline).
#[tauri::command]
async fn compare_estimates(state: St<'_>, a_id: String, b_id: String) -> Result<Comparison, String> {
    let store = state.store.clone();
    let http = state.http.clone();
    blocking(move || {
        let load = |id: &str| -> Result<Estimate, String> {
            lock(&store)?.get_estimate(id)?.ok_or_else(|| format!("Estimate {id} not found."))
        };
        let (a, b) = (load(&a_id)?, load(&b_id)?);
        let mut src = prices::CachedApi::new(&store, &http, false);
        let (ra, rb) = (price_estimate(&a, &mut src), price_estimate(&b, &mut src));
        Ok(compare(&a, &ra, &b, &rb))
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PriceQuery {
    service_name: String,
    region: String,
    arm_sku_name: String,
    product_name: String,
    sku_name: String,
    meter_name: String,
    contains: String,
    price_type: String,
}

fn odata_quote(s: &str) -> String {
    s.trim().replace('\'', "''")
}

#[tauri::command]
async fn search_prices(state: St<'_>, query: PriceQuery) -> Result<Vec<PriceRow>, String> {
    let mut parts = vec![];
    let mut add = |field: &str, v: &str| {
        if !v.trim().is_empty() {
            parts.push(format!("{field} eq '{}'", odata_quote(v)));
        }
    };
    add("serviceName", &query.service_name);
    add("armRegionName", &query.region);
    add("armSkuName", &query.arm_sku_name);
    add("productName", &query.product_name);
    add("skuName", &query.sku_name);
    add("meterName", &query.meter_name);
    add("type", &query.price_type);
    if !query.contains.trim().is_empty() {
        parts.push(format!("contains(meterName, '{}')", odata_quote(&query.contains)));
    }
    if parts.is_empty() {
        return Err("Give at least one filter, such as a service name.".into());
    }
    let filter = parts.join(" and ");
    let store = state.store.clone();
    let http = state.http.clone();
    blocking(move || {
        if let Some((t, rows)) = lock(&store)?.cache_get(&filter)? {
            if prices::now_epoch() - t < prices::MAX_AGE_SECS {
                return Ok(rows);
            }
        }
        let (raw, rows) = prices::fetch_filter(&http, &filter)?;
        lock(&store)?.cache_put(&filter, prices::now_epoch(), &raw, rows.len())?;
        Ok(rows)
    })
    .await
}

#[tauri::command]
fn clear_price_cache(state: St) -> Result<CacheInfo, String> {
    let s = lock(&state.store)?;
    s.cache_clear()?;
    s.cache_info()
}

#[tauri::command]
fn list_estimates(state: St) -> Result<Vec<EstimateSummary>, String> {
    lock(&state.store)?.list_estimates()
}

#[tauri::command]
fn get_estimate(state: St, id: String) -> Result<Option<Estimate>, String> {
    lock(&state.store)?.get_estimate(&id)
}

#[tauri::command]
fn save_estimate(state: St, estimate: Estimate, last_total: String) -> Result<(), String> {
    lock(&state.store)?.save_estimate(&estimate, &last_total)
}

#[tauri::command]
fn delete_estimate(state: St, id: String) -> Result<bool, String> {
    lock(&state.store)?.delete_estimate(&id)
}

// -- AI setup (task 011) --------------------------------------------------------------------------

fn provider(id: &str) -> Result<Provider, String> {
    Provider::from_id(id)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProviderInfo {
    id: &'static str,
    label: &'static str,
    needs_key: bool,
    default_model: &'static str,
    /// Last 4 characters of the saved key, or empty.
    key_hint: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AiSetup {
    provider: String,
    base_url: String,
    model: String,
    consent: BTreeMap<String, Remembered>,
    providers: Vec<ProviderInfo>,
}

#[tauri::command]
fn ai_get_setup(state: St) -> Result<AiSetup, String> {
    let cfg = lock(&state.ai)?.clone();
    let mut providers = Vec::new();
    for p in ALL_PROVIDERS {
        // A Credential Manager failure shows as "no key" here; saving a key reports the error.
        let hint = providers::get_key(p, &cfg.base_url).map(|k| key_hint(&k)).unwrap_or_default();
        providers.push(ProviderInfo { id: p.id(), label: p.label(), needs_key: p.needs_key(), default_model: p.default_model(), key_hint: hint });
    }
    Ok(AiSetup { provider: cfg.provider, base_url: cfg.base_url, model: cfg.model, consent: cfg.consent, providers })
}

#[tauri::command]
fn ai_set_key(provider: String, base_url: String, key: String) -> Result<String, String> {
    let p = self::provider(&provider)?;
    providers::set_key(p, &base_url, &key)?;
    Ok(key_hint(&key))
}

#[tauri::command]
fn ai_clear_key(provider: String, base_url: String) -> Result<(), String> {
    providers::clear_key(self::provider(&provider)?, &base_url)
}

#[tauri::command]
fn ai_key_hint(provider: String, base_url: String) -> Result<String, String> {
    Ok(key_hint(&providers::get_key(self::provider(&provider)?, &base_url)?))
}

#[tauri::command]
async fn list_models(state: St<'_>, provider: String, base_url: Option<String>) -> Result<Vec<String>, String> {
    let p = self::provider(&provider)?;
    let saved_base = lock(&state.ai)?.base_url.clone();
    let base = match base_url.filter(|s| !s.trim().is_empty()) {
        Some(b) => {
            if p == Provider::OpenAiCompatible {
                validate_base_url(&b)?
            } else {
                b
            }
        }
        None => saved_base,
    };
    let http = state.http_ai.clone();
    blocking(move || providers::list_models(&http, p, &base)).await
}

#[tauri::command]
fn save_ai_config(state: St, provider: String, base_url: String, model: String) -> Result<(), String> {
    let p = self::provider(&provider)?;
    let normalized_base = if p == Provider::OpenAiCompatible {
        validate_base_url(&base_url)?
    } else {
        base_url.trim().trim_end_matches('/').to_string()
    };
    let mut cfg = lock(&state.ai)?;
    let base_changed = !cfg.base_url.eq_ignore_ascii_case(&normalized_base);
    cfg.provider = provider;
    cfg.base_url = normalized_base;
    cfg.model = model.trim().to_string();
    // Any change to base_url resets remembered AND one-time consent for openai-compatible,
    // even if the user is temporarily switching to another provider in the same save call.
    if base_changed {
        cfg.consent.remove(Provider::OpenAiCompatible.id());
        lock(&state.consent_once)?.remove(Provider::OpenAiCompatible.id());
    }
    ai::save_config(&state.data_dir, &cfg)?;
    Ok(())
}

/// The answer from the consent dialog: "always", "once", "cancel" or "never".
#[tauri::command]
fn ai_consent(state: St, provider: String, choice: String) -> Result<(), String> {
    let p = self::provider(&provider)?;
    let choice = Choice::from_id(&choice)?;
    let mut cfg = lock(&state.ai)?;
    if apply_choice(&mut cfg, p, choice) {
        lock(&state.consent_once)?.insert(p.id().into());
    } else {
        lock(&state.consent_once)?.remove(p.id());
    }
    ai::save_config(&state.data_dir, &cfg)?;
    Ok(())
}

#[tauri::command]
fn ai_reset_consent(state: St, provider: String) -> Result<(), String> {
    let p = self::provider(&provider)?;
    let mut cfg = lock(&state.ai)?;
    cfg.consent.remove(p.id());
    ai::save_config(&state.data_dir, &cfg)?;
    Ok(())
}

/// Sends a one-word prompt (no design data) with the saved provider and model.
#[tauri::command]
async fn ai_test(state: St<'_>) -> Result<String, String> {
    let cfg = lock(&state.ai)?.clone();
    let http = state.http_ai.clone();
    blocking(move || providers::test(&http, &cfg)).await
}

/// Takes the one-time grant (if any) and runs the consent check before any design data is sent.
pub(crate) fn consent_for(state: &AppState, cfg: &ai::AiConfig, purpose: &str) -> Result<(), String> {
    let p = cfg.provider()?;
    let once = lock(&state.consent_once)?.remove(p.id());
    providers::check_consent(cfg, once, purpose)
}

#[tauri::command]
async fn import_design(state: St<'_>, name: String, text: String, model: String, id_seed: String) -> Result<ai::ImportResult, String> {
    let cfg = lock(&state.ai)?.clone();
    consent_for(&state, &cfg, "This design document")?;
    let http = state.http_ai.clone();
    blocking(move || ai::import_design(&http, &cfg, &model, &name, &text, &id_seed)).await
}

#[derive(serde::Deserialize)]
struct TemplateFile {
    path: String,
    content: String,
}

/// Reads an ARM template or a Bicep file (compiled with the Bicep CLI first) into an estimate draft.
/// No AI: nothing leaves the PC, except restoring Bicep registry modules.
#[tauri::command]
async fn import_template(state: St<'_>, name: String, text: String, format: String, params: String, region: String, id_seed: String, files: Option<Vec<TemplateFile>>, entry: Option<String>) -> Result<ai::ImportResult, String> {
    // A folder name the app makes: never a value from the page, since the folder is deleted after.
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let seq = IMPORT_SEQ.fetch_add(1, Ordering::Relaxed);
    let work = state.data_dir.join("template-import").join(format!("t{stamp:x}-{seq}"));
    blocking(move || {
        // Parameters: a .parameters.json file (JSON) for either format, or a .bicepparam for Bicep.
        let params = params.trim().to_string();
        let params_is_json = params.starts_with('{');
        // With a folder, `text` (what the page shows) stands in for the entry file.
        let folder = files.filter(|f| !f.is_empty()).zip(entry).map(|(files, entry)| {
            let files: Vec<(String, String)> = files
                .into_iter()
                .map(|f| if f.path == entry { (f.path, text.clone()) } else { (f.path, f.content) })
                .collect();
            (files, entry)
        });
        let compile = |bicepparam: Option<&str>| {
            let cli = azprice_bicep::find_cli();
            match &folder {
                Some((files, entry)) => azprice_bicep::compile_folder_to_arm(&cli, files, entry, bicepparam, &work),
                None => azprice_bicep::compile_to_arm(&cli, &text, bicepparam, &work),
            }
        };
        let (json, params_json) = match format.as_str() {
            "arm" if params.is_empty() || params_is_json => (text.clone(), Some(params)),
            "arm" => return Err("An ARM template takes a parameters file in JSON (.parameters.json), not a .bicepparam.".into()),
            "bicep" if params_is_json => (compile(None)?.0, Some(params)),
            "bicep" => compile(Some(&params))?,
            other => return Err(format!("Unknown template format '{other}'; use arm or bicep.")),
        };
        let r = azprice_core::arm::import_template(&name, &json, params_json.as_deref(), &region, &id_seed)?;
        Ok(ai::ImportResult { estimate: r.estimate, chunks: 1, warnings: r.warnings })
    })
    .await
}

/// Helper: convert Bicep design-rule findings into IntakeGaps so follow-up intake catches network/Bicep issues too.
fn bicep_intake_gaps(est: &Estimate) -> Vec<IntakeGap> {
    let values = azprice_bicep::values_for(est, &BTreeMap::new());
    azprice_bicep::check_rules(est, &values)
        .into_iter()
        .filter(|f| f.severity == azprice_bicep::Severity::Error)
        .map(|f| {
            let r = est.resources.iter().find(|r| r.id == f.resource_id);
            IntakeGap {
                resource_id: f.resource_id,
                resource_name: r.map(|x| x.name.clone()).unwrap_or_else(|| "Network / Bicep".into()),
                kind: r.map(|x| x.kind.clone()).unwrap_or_default(),
                source: "bicep-rule".into(),
                message: f.message,
                hint: String::new(),
                learn_url: f.learn_url,
            }
        })
        .collect()
}

#[tauri::command]
fn intake_starter(options: IntakeOptions) -> String {
    generate_starter_intake(&options)
}

#[tauri::command]
fn intake_import(text: String, id_seed: String) -> Result<IntakeImportResult, String> {
    let mut res = parse_intake_markdown(&text, &id_seed)?;
    for g in bicep_intake_gaps(&res.estimate) {
        if !res.gaps.iter().any(|x| x.resource_id == g.resource_id && x.message == g.message) {
            res.gaps.push(g);
        }
    }
    Ok(res)
}

#[tauri::command]
fn intake_followup(estimate: Estimate) -> String {
    let extra = bicep_intake_gaps(&estimate);
    generate_followup_intake(&estimate, &extra)
}

#[tauri::command]
async fn suggest_alternatives(state: St<'_>, estimate: Estimate) -> Result<Vec<PricedAlternative>, String> {
    let store = state.store.clone();
    let http = state.http.clone();
    blocking(move || {
        let mut src = prices::CachedApi::new(&store, &http, false);
        let baseline = price_estimate(&estimate, &mut src);
        Ok(evaluate_alternatives(&estimate, &baseline, &mut src))
    })
    .await
}

#[tauri::command]
async fn learn_search(state: St<'_>, query: String, max_results: Option<usize>) -> Result<Vec<learn::LearnDoc>, String> {
    let http = state.http.clone();
    blocking(move || learn::search(&http, &query, max_results.unwrap_or(3))).await
}

// -- Prerequisites (task 010) ---------------------------------------------------------------------

#[tauri::command]
async fn prereq_status() -> Result<Vec<prereq::Prereq>, String> {
    blocking(|| Ok(prereq::status())).await
}

/// Installs one fixed tool with winget. Output lines arrive as `prereq-output` events.
#[tauri::command]
async fn prereq_install(app: AppHandle, id: String) -> Result<prereq::InstallResult, String> {
    prereq::tool(&id)?;
    blocking(move || {
        prereq::install(&id, prereq::find_winget(), |line| {
            let _ = app.emit("prereq-output", line);
        })
    })
    .await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let data_dir = app.path().app_local_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let store = Store::open(&data_dir.join("azure-pricing.db"))?;
            let http = Client::builder()
                .user_agent(concat!("cost-estimator-for-azure/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(Duration::from_secs(15))
                .build()?;
            let http_ai = Client::builder()
                .user_agent(concat!("cost-estimator-for-azure/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(Duration::from_secs(15))
                .redirect(reqwest::redirect::Policy::none())
                .build()?;
            let ai = ai::load_config(&data_dir);
            app.manage(AppState { store: Arc::new(Mutex::new(store)), http, http_ai, data_dir, ai: Mutex::new(ai), consent_once: Mutex::new(HashSet::new()) });

            #[allow(unused_mut)]
            let mut window = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("Cost Estimator for Azure")
                .inner_size(1360.0, 880.0)
                .min_inner_size(960.0, 640.0);
            // Debug builds only: AZPRICE_DEVTOOLS_PORT opens WebView2's DevTools port on
            // 127.0.0.1 so the UI can be checked by a script. Release builds never have this.
            #[cfg(debug_assertions)]
            if let Ok(port) = std::env::var("AZPRICE_DEVTOOLS_PORT") {
                if let Ok(port) = port.trim().parse::<u16>() {
                    window = window.additional_browser_args(&format!(
                        "--remote-debugging-port={port} --remote-debugging-address=127.0.0.1"
                    ));
                }
            }
            window.build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            get_catalog,
            price,
            compare_estimates,
            search_prices,
            clear_price_cache,
            list_estimates,
            get_estimate,
            save_estimate,
            delete_estimate,
            ai_get_setup,
            ai_set_key,
            ai_clear_key,
            ai_key_hint,
            list_models,
            save_ai_config,
            ai_consent,
            ai_reset_consent,
            ai_test,
            import_design,
            import_template,
            intake_starter,
            intake_import,
            intake_followup,
            suggest_alternatives,
            prereq_status,
            prereq_install,
            learn_search,
            bicep::bicep_questions,
            bicep::bicep_generate,
            bicep::bicep_check,
            bicep::bicep_ai_review,
            bicep::bicep_save,
            bicep::bicep_list,
            bicep::bicep_get,
            bicep::bicep_delete,
            bicep::bicep_export
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Cost Estimator for Azure");
}
