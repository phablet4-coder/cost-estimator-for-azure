// One wrapper per Tauri command in src-tauri/src/lib.rs.
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { openUrl } from '@tauri-apps/plugin-opener';
import {
  AppInfo,
  BicepBuild,
  BicepBuildMeta,
  BuildMode,
  AiSetup,
  ConsentChoice,
  ConsentRequest,
  InstallResult,
  Prereq,
  ProviderId,
  CacheInfo,
  Comparison,
  Estimate,
  EstimateSummary,
  ImportResult,
  IntakeImportResult,
  IntakeOptions,
  KindDef,
  LearnDoc,
  PricedAlternative,
  PricedEstimate,
  PriceQuery,
  PriceRow,
  WizardQuestion
} from '../types';

export const appInfo = () => invoke<AppInfo>('app_info');
export const getCatalog = () => invoke<KindDef[]>('get_catalog');
export const priceEstimate = (estimate: Estimate, refresh: boolean) =>
  invoke<PricedEstimate>('price', { estimate, refresh });
export const searchPrices = (query: PriceQuery) => invoke<PriceRow[]>('search_prices', { query });
export const clearPriceCache = () => invoke<CacheInfo>('clear_price_cache');
export const listEstimates = () => invoke<EstimateSummary[]>('list_estimates');
export const getEstimate = (id: string) => invoke<Estimate | null>('get_estimate', { id });
export const saveEstimate = (estimate: Estimate, lastTotal: string) =>
  invoke<void>('save_estimate', { estimate, lastTotal });
export const compareEstimates = (aId: string, bId: string) =>
  invoke<Comparison>('compare_estimates', { aId, bId });
export const deleteEstimate = (id: string) => invoke<boolean>('delete_estimate', { id });
// -- AI providers (task 011) ----------------------------------------------------------------------

export const aiGetSetup = () => invoke<AiSetup>('ai_get_setup');
export const aiSetKey = (provider: ProviderId, baseUrl: string, key: string) =>
  invoke<string>('ai_set_key', { provider, baseUrl, key });
export const aiClearKey = (provider: ProviderId, baseUrl: string) => invoke<void>('ai_clear_key', { provider, baseUrl });
export const aiKeyHint = (provider: ProviderId, baseUrl: string) => invoke<string>('ai_key_hint', { provider, baseUrl });
export const listModels = (provider: ProviderId, baseUrl?: string) =>
  invoke<string[]>('list_models', { provider, baseUrl: baseUrl ?? null });
export const saveAiConfig = (provider: ProviderId, baseUrl: string, model: string) =>
  invoke<void>('save_ai_config', { provider, baseUrl, model });
export const aiConsent = (provider: ProviderId, choice: ConsentChoice) => invoke<void>('ai_consent', { provider, choice });
export const aiResetConsent = (provider: ProviderId) => invoke<void>('ai_reset_consent', { provider });
export const aiTest = () => invoke<string>('ai_test');

// Commands that send design data to a cloud provider fail with this prefix until the user answers
// the consent dialog (decision 17). The check itself is in Rust; this only shows the dialog.
const CONSENT_NEEDED = 'CONSENT_NEEDED ';
/** Fired after a consent answer is saved, so an open AI Setup card shows it. */
export const AI_SETUP_CHANGED = 'azprice-ai-setup-changed';
type ConsentAsker = (req: ConsentRequest) => Promise<ConsentChoice>;
let askConsent: ConsentAsker | null = null;

/** App.tsx registers the dialog here. */
export function setConsentAsker(f: ConsentAsker | null): void {
  askConsent = f;
}

async function withConsent<T>(call: () => Promise<T>): Promise<T> {
  try {
    return await call();
  } catch (err) {
    const text = errText(err);
    if (!text.startsWith(CONSENT_NEEDED) || !askConsent) throw err;
    const req = JSON.parse(text.slice(CONSENT_NEEDED.length)) as ConsentRequest;
    const choice = await askConsent(req);
    await aiConsent(req.provider, choice);
    window.dispatchEvent(new Event(AI_SETUP_CHANGED));
    if (choice === 'cancel') throw new Error('Cancelled: nothing was sent.');
    if (choice === 'never') throw new Error(`Blocked: you chose Never for ${req.providerLabel}. Reset it in AI Setup.`);
    return call();
  }
}

export const importDesign = (name: string, text: string, model: string, idSeed: string) =>
  withConsent(() => invoke<ImportResult>('import_design', { name, text, model, idSeed }));
export const importTemplate = (
  name: string,
  text: string,
  format: 'arm' | 'bicep',
  params: string,
  region: string,
  idSeed: string,
  folder: { files: { path: string; content: string }[]; entry: string } | null = null
) => invoke<ImportResult>('import_template', { name, text, format, params, region, idSeed, ...folder });
export const intakeStarter = (options: IntakeOptions) => invoke<string>('intake_starter', { options });
export const intakeImport = (text: string, idSeed: string) =>
  invoke<IntakeImportResult>('intake_import', { text, idSeed });
export const intakeFollowup = (estimate: Estimate) => invoke<string>('intake_followup', { estimate });
export const suggestAlternatives = (estimate: Estimate) =>
  invoke<PricedAlternative[]>('suggest_alternatives', { estimate });
export const learnSearch = (query: string, maxResults = 3) => invoke<LearnDoc[]>('learn_search', { query, maxResults });

export const bicepQuestions = (estimateId: string) => invoke<WizardQuestion[]>('bicep_questions', { estimateId });
export const bicepGenerate = (estimateId: string, mode: BuildMode, answers: Record<string, string>) =>
  invoke<BicepBuild>('bicep_generate', { estimateId, mode, answers });
export const bicepSave = (build: BicepBuild) => invoke<void>('bicep_save', { build });
export const bicepCheck = (buildId: string) => invoke<BicepBuild>('bicep_check', { buildId });
/** AI review (task 009): advice only, behind the consent check. */
export const bicepAiReview = (buildId: string) => withConsent(() => invoke<BicepBuild>('bicep_ai_review', { buildId }));
export const bicepList = () => invoke<BicepBuildMeta[]>('bicep_list');
export const bicepGet = (buildId: string) => invoke<BicepBuild>('bicep_get', { buildId });
export const bicepDelete = (buildId: string) => invoke<boolean>('bicep_delete', { buildId });
export const bicepExport = (buildId: string, folder: string) => invoke<string[]>('bicep_export', { buildId, folder });

// -- Prerequisites (task 010) ---------------------------------------------------------------------

export const prereqStatus = () => invoke<Prereq[]>('prereq_status');

/** Runs winget for one fixed tool; `onLine` gets each output line while it runs. */
export async function prereqInstall(id: Prereq['id'], onLine: (line: string) => void): Promise<InstallResult> {
  const unlisten = await listen<string>('prereq-output', (e) => onLine(e.payload));
  try {
    return await invoke<InstallResult>('prereq_install', { id });
  } finally {
    unlisten();
  }
}

export async function openExternal(url: string): Promise<void> {
  if (!/^https:\/\//i.test(url)) return;
  try {
    await openUrl(url);
  } catch {
    window.open(url, '_blank', 'noopener,noreferrer');
  }
}

export function errText(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}
