import { useEffect, useRef, useState } from 'react';
import { REGIONS } from '../data/regions';
import { errText, importDesign, importTemplate, intakeImport, intakeStarter, learnSearch } from '../lib/api';
import { downloadText, newId, nowIso, slugify } from '../lib/format';
import { Estimate, ImportResult, KindDef, LearnRef } from '../types';

interface ImportPageProps {
  catalog: KindDef[];
  selectedModel: string;
  onImported: (est: Estimate) => void;
  onStartBlank: () => void;
  onOpenSetup: () => void;
}

const MAX_BYTES = 400_000;
// Same limits and file types as `compile_folder_to_arm`, which checks them again.
const FOLDER_FILES = /\.(bicep|json|yaml|yml|txt|sh|ps1|conf|xml)$/i;
const FOLDER_MAX_FILES = 500;
const FOLDER_MAX_BYTES = 5_000_000;

interface BicepFolder {
  files: { path: string; content: string }[];
  entry: string;
}

/** 'arm' or 'bicep' when the text is a template the app can read without an AI. */
function templateFormat(text: string, fileName: string): 'arm' | 'bicep' | null {
  const t = text.trim();
  if (t.startsWith('{')) {
    try {
      const j = JSON.parse(t);
      return typeof j.$schema === 'string' && /deploymenttemplate/i.test(j.$schema) && j.resources ? 'arm' : null;
    } catch {
      return null;
    }
  }
  if (/\.bicep$/i.test(fileName)) return 'bicep';
  return /^\s*(resource|module)\s+\w+\s+'[^']+'/m.test(t) ? 'bicep' : null;
}

function isIntakeManifest(text: string): boolean {
  return text.includes('azprice-intake/v1');
}

export function ImportPage({ catalog, selectedModel, onImported, onStartBlank, onOpenSetup }: ImportPageProps) {
  const [name, setName] = useState('');
  const [text, setText] = useState('');
  const [ground, setGround] = useState(true);
  const [busy, setBusy] = useState(false);
  const [elapsed, setElapsed] = useState(0);
  const [status, setStatus] = useState('');
  const [warnings, setWarnings] = useState<string[]>([]);
  const [fileName, setFileName] = useState('');
  const [region, setRegion] = useState('');
  const [params, setParams] = useState('');
  const [paramsFile, setParamsFile] = useState('');
  const [folder, setFolder] = useState<BicepFolder | null>(null);
  const [dragOver, setDragOver] = useState(false);
  const [intakeScenario, setIntakeScenario] = useState('test-to-azure');
  const [intakeRegion, setIntakeRegion] = useState('eastus2');
  const [intakeCopied, setIntakeCopied] = useState(false);
  const isIntake = isIntakeManifest(text);
  const format = isIntake ? null : templateFormat(text, fileName);
  const timer = useRef<number | null>(null);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      if (timer.current) window.clearInterval(timer.current);
    };
  }, []);

  const onFile = async (file: File | undefined) => {
    if (!file) return;
    if (file.size > MAX_BYTES) {
      setStatus(`That file is ${Math.round(file.size / 1024)} KB; the limit is ${Math.round(MAX_BYTES / 1024)} KB of text.`);
      return;
    }
    if (!/\.(md|markdown|txt|bicep|json|yaml|yml)$/i.test(file.name)) {
      setStatus(
        'Open a text file (.md, .txt, .bicep, .json, .yaml). Save Word or PDF designs as Markdown or text first.'
      );
      return;
    }
    setText(await file.text());
    setFolder(null);
    setFileName(file.name);
    setParams('');
    setParamsFile('');
    if (!name) setName(file.name.replace(/\.[^.]+$/, '').replace(/[_-]+/g, ' '));
    setStatus(`Loaded ${file.name}.`);
  };

  const onParamsFile = async (file: File | undefined) => {
    if (!file) return;
    if (file.size > MAX_BYTES || !/\.(json|bicepparam)$/i.test(file.name)) {
      setStatus('Open a parameters file (.parameters.json, or .bicepparam for a Bicep file).');
      return;
    }
    setParams(await file.text());
    setParamsFile(file.name);
    setStatus(`Loaded parameters from ${file.name}.`);
  };

  /** A folder with main.bicep and its local modules, cloud-init files and .bicepparam. */
  const onFolder = async (list: FileList | null) => {
    if (!list?.length) return;
    // Paths relative to the chosen folder; hidden folders (.git) are skipped.
    const all = Array.from(list)
      .map((file) => ({ file, path: file.webkitRelativePath.split('/').slice(1).join('/') }))
      .filter((f) => f.path && !f.path.split('/').some((p) => p.startsWith('.') || p === 'node_modules'));
    const picked = all.filter((f) => FOLDER_FILES.test(f.path) && !/(^|\/)bicepconfig\.json$/i.test(f.path));
    const roots = picked.filter((f) => !f.path.includes('/') && /\.bicep$/i.test(f.path));
    const main = roots.find((f) => f.path.toLowerCase() === 'main.bicep') || (roots.length === 1 ? roots[0] : null);
    if (!main) {
      setStatus('Choose the folder that holds main.bicep (or only one .bicep file) at its top level.');
      return;
    }
    if (picked.length > FOLDER_MAX_FILES || picked.reduce((n, f) => n + f.file.size, 0) > FOLDER_MAX_BYTES) {
      setStatus('That folder is too large: the limit is 500 files and 5 MB. Choose the infrastructure folder only.');
      return;
    }
    const files = await Promise.all(picked.map(async (f) => ({ path: f.path, content: await f.file.text() })));
    const paramFiles = all.filter((f) => /\.bicepparam$/i.test(f.path));
    const only = paramFiles.length === 1 ? paramFiles[0] : null;
    setFolder({ files, entry: main.path });
    setText(files.find((f) => f.path === main.path)!.content);
    setFileName(main.path);
    setParams(only ? await only.file.text() : '');
    setParamsFile(only ? only.path : '');
    if (!name) setName(main.file.webkitRelativePath.split('/')[0].replace(/[_-]+/g, ' '));
    setStatus(
      `Loaded ${main.path} with ${files.length - 1} other file(s)` +
        (only ? ` and ${only.path}.` : paramFiles.length > 1 ? '. Several .bicepparam files found: open the one you want.' : '.')
    );
  };

  const generateStarterMd = async (copyOnly: boolean) => {
    try {
      const md = await intakeStarter({
        projectName: name.trim() || 'Azure Migration Estimate',
        scenario: intakeScenario,
        environments: ['Prod', 'Nonprod'],
        primaryRegion: intakeRegion,
        secondaryRegion: '',
        categories: []
      });
      if (copyOnly) {
        await navigator.clipboard.writeText(md);
        setIntakeCopied(true);
        setTimeout(() => setIntakeCopied(false), 2500);
        setStatus('Copied starter intake .md to clipboard. Paste it into any AI tool to build your config.');
      } else {
        downloadText(`${slugify(name || 'azure-migration')}-intake.md`, md, 'text/markdown;charset=utf-8');
        setStatus('Downloaded the standard intake template. Give it to any AI assistant, then open the file it gives back here.');
      }
    } catch (err) {
      setStatus(`Could not generate intake file: ${errText(err)}`);
    }
  };

  const run = (how: 'ai' | 'template' | 'intake') => async () => {
    if (!text.trim()) {
      setStatus('Paste or open a design first.');
      return;
    }
    setBusy(true);
    setWarnings([]);
    setElapsed(0);
    const started = Date.now();
    timer.current = window.setInterval(() => setElapsed(Math.round((Date.now() - started) / 1000)), 1000);
    try {
      const id = newId('est');
      let res: ImportResult;
      if (how === 'intake') {
        setStatus('Reading the azprice-intake/v1 manifest and validating against pricing & Bicep rules.');
        const ir = await intakeImport(text, id);
        res = { estimate: ir.estimate, chunks: 1, warnings: ir.warnings };
      } else if (how === 'template' && format) {
        setStatus(format === 'bicep' ? 'Compiling the Bicep file and reading the template.' : 'Reading the template.');
        res = await importTemplate(name || 'Imported template', text, format, params, region, id, format === 'bicep' ? folder : null);
      } else {
        setStatus(
          `Reading the design with ${selectedModel}. A long design is read in parts; this can take a few minutes.`
        );
        res = await importDesign(name || 'Imported design', text, selectedModel, id);
      }
      const est = res.estimate;
      est.createdAt = nowIso();
      est.updatedAt = est.createdAt;
      setWarnings(res.warnings);

      if (ground) {
        const kinds = Array.from(new Set(est.resources.map((r) => r.kind))).filter((k) => k !== 'note' && k !== 'vnet');
        const refs = new Map<string, LearnRef[]>();
        for (let i = 0; i < kinds.length; i++) {
          const k = catalog.find((c) => c.id === kinds[i]);
          setStatus(`Grounding with Microsoft Learn: ${k?.label || kinds[i]} (${i + 1} of ${kinds.length})`);
          try {
            const docs = await learnSearch(`Azure ${k?.label || kinds[i]} pricing SKUs limits`, 2);
            refs.set(
              kinds[i],
              docs.filter((d) => d.url).map((d) => ({ title: d.title, url: d.url }))
            );
          } catch {
            refs.set(kinds[i], []);
          }
        }
        for (const r of est.resources) {
          const add = refs.get(r.kind) || [];
          const seen = new Set(r.learnRefs.map((x) => x.url));
          r.learnRefs = r.learnRefs.concat(add.filter((x) => !seen.has(x.url)));
        }
      }

      if (!mounted.current) return;
      setStatus(
        `Found ${est.resources.length} resources in ${res.chunks} part(s), with ${est.questions.length} open question(s). Opening the estimate.`
      );
      onImported(est);
    } catch (err) {
      if (mounted.current) setStatus(`Import failed: ${errText(err)}`);
    } finally {
      if (timer.current) window.clearInterval(timer.current);
      if (mounted.current) setBusy(false);
    }
  };

  return (
    <div className="row">
      <div className="col-8">
        <div
          className={`card${dragOver ? ' border-primary' : ''}`}
          onDragOver={(e) => {
            e.preventDefault();
            setDragOver(true);
          }}
          onDragLeave={() => setDragOver(false)}
          onDrop={(e) => {
            e.preventDefault();
            setDragOver(false);
            const f = e.dataTransfer.files?.[0];
            if (f && /\.(bicepparam)$/i.test(f.name)) {
              onParamsFile(f);
            } else {
              onFile(f);
            }
          }}
        >
          <div className="card-header">
            <h2 className="card-title">Design document</h2>
            <label className="btn btn-sm ms-auto me-2" title="A Bicep project: main.bicep with its local modules">
              Open folder…
              <input
                type="file"
                hidden
                {...{ webkitdirectory: '' }}
                onChange={(e) => {
                  onFolder(e.target.files).catch((err) => setStatus(`Could not read the folder: ${errText(err)}`));
                  e.target.value = '';
                }}
              />
            </label>
            <label className="btn btn-sm">
              Open file…
              <input
                type="file"
                accept=".md,.markdown,.txt,.bicep,.json,.yaml,.yml"
                hidden
                onChange={(e) => {
                  onFile(e.target.files?.[0]);
                  e.target.value = '';
                }}
              />
            </label>
          </div>
          <div className="card-body d-flex flex-column gap-3">
            <div>
              <label className="form-label" htmlFor="estName">
                Estimate name
              </label>
              <input
                id="estName"
                className="form-control"
                placeholder="For example: Azure build v1.3"
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
            </div>
            <div className="alert alert-info mb-0 py-2 small">
              New design? Start from the{' '}
              <a
                href="#"
                onClick={(e) => {
                  e.preventDefault();
                  generateStarterMd(false);
                }}
              >
                standard intake template (.md)
              </a>
              . Give it to any AI assistant, answer its questions, then open the file it gives back here. It imports with
              no AI key.
            </div>
            <textarea
              className="form-control code-editor"
              style={{ minHeight: 380 }}
              placeholder="Paste or drop a file here: an architecture document, a build list, or a Bicep or ARM template."
              value={text}
              onChange={(e) => {
                setText(e.target.value);
                if (!e.target.value.trim()) {
                  setFileName('');
                  setFolder(null);
                }
              }}
            />
            {isIntake && (
              <div className="alert alert-success mb-0">
                This is an <code>azprice-intake/v1</code> manifest. The app can import and validate it directly with no
                AI. Any missing pricing or Bicep fields can be exported back as a Follow-Up Intake <code>.md</code>.
              </div>
            )}
            {format && (
              <div className="alert alert-success mb-0 d-flex flex-column gap-2">
                <div>
                  This is {format === 'bicep' ? 'a Bicep file' : 'an ARM template'}. The app can read it directly: no AI, and
                  the design never leaves this PC{format === 'bicep' ? ' (registry modules are downloaded to compile it)' : ''}.
                  Values the template does not give, like usage, become questions.
                </div>
                <div className="d-flex gap-2 items-center flex-wrap">
                  <label className="form-label mb-0" htmlFor="tplRegion">
                    Region for resources that use the resource group's location
                  </label>
                  <select
                    id="tplRegion"
                    className="form-select form-select-sm"
                    style={{ width: 'auto' }}
                    value={region}
                    onChange={(e) => setRegion(e.target.value)}
                  >
                    <option value="">Ask me for each resource</option>
                    {REGIONS.map((r) => (
                      <option key={r.id} value={r.id}>
                        {r.name}
                      </option>
                    ))}
                  </select>
                </div>
                <div className="d-flex gap-2 items-center flex-wrap">
                  <label className="btn btn-sm">
                    {paramsFile ? 'Change parameters file…' : 'Add parameters file…'}
                    <input
                      type="file"
                      accept={format === 'bicep' ? '.bicepparam,.json' : '.json'}
                      hidden
                      onChange={(e) => {
                        onParamsFile(e.target.files?.[0]);
                        e.target.value = '';
                      }}
                    />
                  </label>
                  {paramsFile ? (
                    <>
                      <span className="small">Parameters: {paramsFile}</span>
                      <button
                        className="btn btn-sm btn-ghost"
                        type="button"
                        onClick={() => {
                          setParams('');
                          setParamsFile('');
                        }}
                      >
                        Remove
                      </button>
                    </>
                  ) : (
                    <span className="small">Optional. Without one, parameters use their defaults.</span>
                  )}
                </div>
                {format === 'bicep' && paramsFile.toLowerCase().endsWith('.bicepparam') && (
                  <div className="small">
                    Environment variables in the .bicepparam (readEnvironmentVariable) are not read, so no secret leaves
                    this PC's environment.
                  </div>
                )}
              </div>
            )}
            <label className="form-check">
              <input
                className="form-check-input"
                type="checkbox"
                checked={ground}
                onChange={(e) => setGround(e.target.checked)}
              />
              <span className="form-check-label">Ground each resource type with Microsoft Learn after import</span>
            </label>
            <div className="flex gap-2 flex-wrap items-center">
              {isIntake && (
                <button className="btn btn-primary" type="button" disabled={busy} onClick={run('intake')}>
                  {busy ? `Importing… ${elapsed}s` : 'Import intake manifest (no AI)'}
                </button>
              )}
              {format && (
                <button className="btn btn-primary" type="button" disabled={busy} onClick={run('template')}>
                  {busy ? `Importing… ${elapsed}s` : 'Import template (no AI)'}
                </button>
              )}
              <button
                className={format || isIntake ? 'btn' : 'btn btn-primary'}
                type="button"
                disabled={busy || !selectedModel}
                onClick={run('ai')}
              >
                {busy && !format && !isIntake ? `Importing… ${elapsed}s` : 'Import with AI'}
              </button>
              <button className="btn" type="button" disabled={busy} onClick={onStartBlank}>
                Start a blank estimate
              </button>
              {!selectedModel && !format && !isIntake && (
                <button className="btn btn-sm btn-outline" type="button" onClick={onOpenSetup}>
                  Set up an AI provider first
                </button>
              )}
            </div>
            {status && <div className="alert alert-info mb-0">{status}</div>}
            {warnings.map((w) => (
              <div key={w} className="alert alert-warning mb-0">
                {w}
              </div>
            ))}
          </div>
        </div>
      </div>
      <div className="col-4 d-flex flex-column gap-3">
        <div className="card">
          <div className="card-header">
            <h2 className="card-title">Standard intake template (.md)</h2>
          </div>
          <div className="card-body d-flex flex-column gap-2 small">
            <p className="text-muted mb-1">
              The standard way to start a design. Download the template and give it to <strong>any AI assistant</strong>{' '}
              (ChatGPT, Claude, Copilot, Gemini or a local model). It interviews you, then writes a design this app imports
              with no AI key. It always lists every service the app can price. Keep real names, data and IDs out of it: the
              template's privacy rules say what to leave out.
            </p>
            <div>
              <label className="form-label mb-1" htmlFor="intakeScenario">
                Migration scenario
              </label>
              <select
                id="intakeScenario"
                className="form-select form-select-sm"
                value={intakeScenario}
                onChange={(e) => setIntakeScenario(e.target.value)}
              >
                <option value="test-to-azure">Test / On-prem migration to Azure</option>
                <option value="new-landing-zone">New Azure landing zone</option>
                <option value="modernize">Application modernization</option>
              </select>
            </div>
            <div>
              <label className="form-label mb-1" htmlFor="intakeRegion">
                Primary region
              </label>
              <select
                id="intakeRegion"
                className="form-select form-select-sm"
                value={intakeRegion}
                onChange={(e) => setIntakeRegion(e.target.value)}
              >
                {REGIONS.map((r) => (
                  <option key={r.id} value={r.id}>
                    {r.name}
                  </option>
                ))}
              </select>
            </div>
            <div className="d-flex gap-2 mt-1 flex-wrap">
              <button className="btn btn-sm btn-primary" type="button" onClick={() => generateStarterMd(false)}>
                Download intake template (.md)
              </button>
              <button className="btn btn-sm" type="button" onClick={() => generateStarterMd(true)}>
                {intakeCopied ? 'Copied!' : 'Copy .md'}
              </button>
            </div>
          </div>
        </div>
        <div className="card">
          <div className="card-header">
            <h2 className="card-title">How the import works</h2>
          </div>
          <div className="card-body">
            <ol className="ps-3 mb-0 d-flex flex-column gap-2 small">
              <li>
                <strong>Extract.</strong> The AI model you picked lists every billable item: kind, region, environment, count,
                size. It never prices anything.
              </li>
              <li>
                <strong>Templates.</strong> An ARM template or a Bicep file is read by the app itself, with no AI: SKUs,
                tiers, sizes and counts come from the template.
              </li>
              <li>
                <strong>Check.</strong> Each item is run through the pricing rules. Anything the design does not state
                becomes an open question, never a guess.
              </li>
              <li>
                <strong>Ground.</strong> Each resource type gets Microsoft Learn references, shown next to its lines.
              </li>
              <li>
                <strong>Price.</strong> The app prices every meter from the Azure Retail Prices API with exact decimal
                math, tiers and reservation terms.
              </li>
              <li>
                <strong>Review.</strong> Answer the questions, adjust anything, and save the estimate to the library.
              </li>
            </ol>
          </div>
        </div>
      </div>
    </div>
  );
}
