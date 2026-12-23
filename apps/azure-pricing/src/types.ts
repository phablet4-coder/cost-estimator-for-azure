// Mirrors the Rust types in crates/azprice-core. Money and other Decimal values arrive as strings.

export type ActiveView = 'import' | 'estimate' | 'diagram' | 'bicep' | 'explorer' | 'library' | 'compare' | 'bicepLibrary' | 'help' | 'setup';

export interface ParamDef {
  key: string;
  label: string;
  kind: 'text' | 'number' | 'select' | 'bool';
  default: string;
  options: string[];
  required: boolean;
  help: string;
}

export interface KindDef {
  id: string;
  label: string;
  category: string;
  usesQuantity: boolean;
  usesHours: boolean;
  usesCommitment: boolean;
  isNetwork: boolean;
  params: ParamDef[];
  notes: string;
}

export interface LearnRef {
  title: string;
  url: string;
}

export type ResourceStatus = 'known' | 'assumed' | 'needs-input';

export interface Resource {
  id: string;
  name: string;
  kind: string;
  environment: string;
  region: string;
  quantity: number;
  hours: string;
  commitment: string;
  params: Record<string, string>;
  vnet: string;
  subnet: string;
  connectsTo: string[];
  status: ResourceStatus;
  source: string;
  notes: string;
  learnRefs: LearnRef[];
}

export interface Question {
  id: string;
  text: string;
  resourceId: string;
  answer: string;
}

export interface Estimate {
  id: string;
  name: string;
  description: string;
  sourceDocument: string;
  createdAt: string;
  updatedAt: string;
  resources: Resource[];
  questions: Question[];
}

export interface LineResult {
  resourceId: string;
  resourceName: string;
  kind: string;
  environment: string;
  region: string;
  label: string;
  serviceName: string;
  productName: string;
  skuName: string;
  meterName: string;
  meterId: string;
  unitOfMeasure: string;
  unitPrice: string | null;
  tiered: boolean;
  usage: string;
  multiplier: string;
  commitment: string;
  monthly: string;
  effectiveDate: string;
  priceRegion: string;
  filter: string;
  note: string;
  reference: string;
  error: string | null;
}

export interface Totals {
  monthly: string;
  annual: string;
  byEnvironment: Record<string, string>;
  byRegion: Record<string, string>;
  byEnvironmentRegion: Record<string, Record<string, string>>;
  byCategory: Record<string, string>;
  byResource: Record<string, string>;
  lineCount: number;
  errorCount: number;
  needsInputCount: number;
}

export interface EstimateResult {
  estimateId: string;
  currency: string;
  lines: LineResult[];
  totals: Totals;
}

export interface PricedEstimate {
  result: EstimateResult;
  fetched: number;
  fromCache: number;
  staleUsed: number;
}

export interface EstimateSummary {
  id: string;
  name: string;
  description: string;
  resourceCount: number;
  updatedAt: string;
  lastTotal: string;
}

export interface CacheInfo {
  entries: number;
  rows: number;
  oldestEpoch: number | null;
  newestEpoch: number | null;
}

export interface AppInfo {
  version: string;
  dataDir: string;
  cache: CacheInfo;
  aiProvider: ProviderId;
  aiProviderLabel: string;
  aiBaseUrl: string;
  aiModel: string;
}

export interface PriceRow {
  currencyCode: string;
  tierMinimumUnits: string;
  unitPrice: string;
  armRegionName: string;
  effectiveStartDate: string;
  meterId: string;
  meterName: string;
  productName: string;
  skuName: string;
  serviceName: string;
  serviceFamily: string;
  unitOfMeasure: string;
  type: string;
  isPrimaryMeterRegion: boolean;
  armSkuName: string;
  reservationTerm: string | null;
  savingsPlan: { unitPrice: string; term: string }[] | null;
}

export interface PriceQuery {
  serviceName: string;
  region: string;
  armSkuName: string;
  productName: string;
  skuName: string;
  meterName: string;
  contains: string;
  priceType: string;
}

export interface LearnDoc {
  title: string;
  url: string;
  content: string;
}

export interface ImportResult {
  estimate: Estimate;
  chunks: number;
  warnings: string[];
}

export interface MenuPrefs {
  menuLayout: 'left' | 'right' | 'compact' | 'top';
  menuStyle: 'default' | 'dark' | 'accent';
}

// -- Bicep builder (task 007 commands; shapes from crates/azprice-bicep) ---------------------------

export type BuildStatus = 'Draft' | 'Validated' | 'Failed';
export type BuildMode = 'auto' | 'guided';

export interface WizardQuestion {
  id: string;
  label: string;
  help: string;
  default: string;
  required: boolean;
}

export interface BicepBuildMeta {
  id: string;
  name: string;
  estimateId: string;
  fingerprint: string;
  mode: BuildMode;
  createdAt: string;
  updatedAt: string;
  /** Monthly total as text, e.g. "1234.57". */
  total: string;
  status: BuildStatus;
}

export interface BicepFiles {
  mainBicep: string;
  mainBicepparam: string;
  readme: string;
}

export interface BicepFinding {
  severity: 'Error' | 'Warning';
  resourceId: string;
  message: string;
  learnUrl: string;
}

export interface CheckStep {
  /** "rules", "build" or "lint". */
  name: string;
  ok: boolean;
  output: string;
}

export interface BuildBody {
  files: BicepFiles;
  answers: Record<string, string>;
  cost: unknown;
  findings: BicepFinding[];
  checks: CheckStep[];
  message: string;
  /** AI review (task 009): advice only, cleared when the build is checked again. */
  advice?: Advice | null;
}

export interface AdviceItem {
  /** Empty for the whole build. */
  resourceId: string;
  verdict: 'ok' | 'issue' | 'suggestion';
  text: string;
  /** The check that contradicts this advice; empty if none. */
  overruledBy: string;
}

export interface Advice {
  provider: string;
  model: string;
  createdAt: string;
  overall: 'pass' | 'fail' | 'unsure';
  summary: string;
  overallOverruledBy: string;
  items: AdviceItem[];
  /** Microsoft Learn pages given to the model. */
  sources: string[];
}

export interface BicepBuild {
  meta: BicepBuildMeta;
  body: BuildBody;
  stale: boolean;
}

// -- AI providers (task 011) ----------------------------------------------------------------------

export type ProviderId = 'anthropic' | 'openai' | 'gemini' | 'ollama-cloud' | 'openai-compatible';

export interface ProviderInfo {
  id: ProviderId;
  label: string;
  needsKey: boolean;
  defaultModel: string;
  /** Last 4 characters of the saved key, or empty. The whole key never reaches the UI. */
  keyHint: string;
}

export interface AiSetup {
  provider: ProviderId;
  baseUrl: string;
  model: string;
  consent: Partial<Record<ProviderId, 'always' | 'never'>>;
  providers: ProviderInfo[];
}

export type ConsentChoice = 'always' | 'once' | 'cancel' | 'never';

export interface ConsentRequest {
  provider: ProviderId;
  providerLabel: string;
  /** One sentence for the dialog, e.g. "This design document will be sent to ... over the public internet." */
  purpose: string;
}

// -- Prerequisites (task 010) ---------------------------------------------------------------------

export interface Prereq {
  id: 'bicep' | 'azure-cli' | 'lm-studio';
  name: string;
  required: boolean;
  found: boolean;
  version: string;
  /** Where it was found, or why it is missing. */
  detail: string;
  neededFor: string;
  wingetId: string;
  publisher: string;
  /** Version checked when the spec was written; winget installs the latest. */
  checkedVersion: string;
  licence: string;
  licenceUrl: string;
}

export interface IntakeOptions {
  projectName: string;
  scenario: string;
  environments: string[];
  primaryRegion: string;
  secondaryRegion: string;
  categories: string[];
}

export interface IntakeGap {
  resourceId: string;
  resourceName: string;
  kind: string;
  source: string;
  message: string;
  hint: string;
  learnUrl: string;
}

export interface IntakeImportResult {
  estimate: Estimate;
  gaps: IntakeGap[];
  warnings: string[];
}

export interface PricedAlternative {
  id: string;
  title: string;
  category: string;
  summary: string;
  tradeoffs: string[];
  monthly: string;
  annual: string;
  monthlyDelta: string;
  annualDelta: string;
  percentSaved: string;
  incomplete: boolean;
  comparison: Comparison;
  estimate: Estimate;
}

export interface InstallResult {
  ok: boolean;
  exitCode: number | null;
  message: string;
  status: Prereq[];
}

// -- Compare two saved estimates (task 019) -------------------------------------------------------

export interface GroupDiff {
  key: string;
  a: string;
  b: string;
  delta: string;
}

export interface ResourceDiff {
  name: string;
  kind: string;
  environment: string;
  region: string;
  a: string | null;
  b: string | null;
  delta: string;
  changes: string[];
  aIncomplete: boolean;
  bIncomplete: boolean;
}

export interface Comparison {
  aName: string;
  bName: string;
  aTotal: string;
  bTotal: string;
  delta: string;
  byEnvironment: GroupDiff[];
  byEnvironmentRegion: GroupDiff[];
  byCategory: GroupDiff[];
  resources: ResourceDiff[];
  unchangedCount: number;
  aErrors: number;
  bErrors: number;
}
