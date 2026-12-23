import { useEffect, useRef, useState } from 'react';
import {
  bicepAiReview,
  bicepCheck,
  bicepExport,
  bicepGenerate,
  bicepQuestions,
  bicepSave,
  errText,
  openExternal
} from '../lib/api';
import { money, shortDate } from '../lib/format';
import { BicepBuild, BuildMode, BuildStatus, EstimateSummary, WizardQuestion } from '../types';
import { PrerequisitesCard } from './PrerequisitesCard';

// -- Shared review view (wizard step 4 and the library's Open) ------------------------------------

const STATUS_CLASS: Record<BuildStatus, string> = {
  Validated: 'badge badge-green',
  Draft: 'badge badge-yellow',
  Failed: 'badge badge-red'
};

export function StatusBadge({ status }: { status: BuildStatus }) {
  return <span className={STATUS_CLASS[status] || 'badge'}>{status}</span>;
}

async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    // Fallback for webviews without the async clipboard API.
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand('copy');
    ta.remove();
    return ok;
  }
}

function CodeBlock({ title, text }: { title: string; text: string }) {
  const [copied, setCopied] = useState('');
  return (
    <div className="card mb-3">
      <div className="card-header">
        <h3 className="card-title">{title}</h3>
        <div className="flex items-center gap-2">
          {copied && <span className="text-muted small">{copied}</span>}
          <button
            className="btn btn-sm"
            type="button"
            onClick={async () => setCopied((await copyText(text)) ? 'Copied' : 'Copy failed')}
          >
            Copy
          </button>
        </div>
      </div>
      <pre className="bicep-code" style={{ margin: 0, maxHeight: 420, overflow: 'auto', fontSize: 12, padding: 12 }}>
        {text}
      </pre>
    </div>
  );
}

function ExportPanel({ build }: { build: BicepBuild }) {
  const [folder, setFolder] = useState('');
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [written, setWritten] = useState<string[]>([]);
  const [error, setError] = useState('');
  const errors = build.body.findings.filter((f) => f.severity === 'Error');
  const failed = build.meta.status === 'Failed';

  const doExport = async () => {
    setBusy(true);
    setError('');
    setWritten([]);
    try {
      setWritten(await bicepExport(build.meta.id, folder.trim()));
      setConfirming(false);
    } catch (err) {
      setError(errText(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="card mb-3">
      <div className="card-header">
        <h3 className="card-title">Export</h3>
      </div>
      <div className="card-body">
        <div className="text-muted small mb-2">
          Writes main.bicep, main.bicepparam and README.md into an empty folder. Existing files are never overwritten.
        </div>
        <div className="flex gap-2">
          <input
            className="form-control"
            placeholder="Folder path, e.g. C:\Users\me\Documents\contoso-build"
            value={folder}
            onChange={(e) => {
              setFolder(e.target.value);
              setConfirming(false);
            }}
          />
          <button
            className="btn btn-primary"
            type="button"
            disabled={!folder.trim() || busy}
            onClick={() => (failed ? setConfirming(true) : doExport())}
          >
            {busy ? 'Exporting…' : 'Export'}
          </button>
        </div>
        {confirming && (
          <div className="alert alert-danger mt-3 mb-0">
            <div className="fw-semibold mb-1">This build failed its checks. It will not deploy as it is.</div>
            {errors.length ? (
              <ul className="mb-2">
                {errors.map((f, i) => (
                  <li key={i}>
                    {f.resourceId ? `${f.resourceId}: ` : ''}
                    {f.message}
                  </li>
                ))}
              </ul>
            ) : (
              <div className="mb-2">{build.body.message}</div>
            )}
            <div className="flex gap-2">
              <button className="btn btn-sm btn-danger" type="button" disabled={busy} onClick={doExport}>
                Export anyway
              </button>
              <button className="btn btn-sm" type="button" onClick={() => setConfirming(false)}>
                Cancel
              </button>
            </div>
          </div>
        )}
        {error && <div className="alert alert-danger mt-3 mb-0">{error}</div>}
        {written.length > 0 && (
          <div className="alert alert-success mt-3 mb-0">
            <div className="fw-semibold mb-1">Exported:</div>
            {written.map((p) => (
              <div key={p} className="small">
                {p}
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

const VERDICT: Record<string, [string, string]> = {
  ok: ['badge badge-green', 'looks fine'],
  issue: ['badge badge-red', 'issue'],
  suggestion: ['badge badge-blue', 'suggestion']
};

function Overruled({ by }: { by: string }) {
  return by ? <div className="text-danger small fw-semibold">Overruled by {by}: the check result stands.</div> : null;
}

/** AI review (task 009): advice only. The checks above always win. */
export function AiReviewCard({ build, onUpdate }: { build: BicepBuild; onUpdate?: (b: BicepBuild) => void }) {
  const [busy, setBusy] = useState(false);
  const [unavailable, setUnavailable] = useState('');
  const a = build.body.advice;
  // False once the user leaves this build, so a late reply never reopens or replaces a screen.
  const live = useRef(true);
  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, [build.meta.id]);

  const run = async () => {
    const id = build.meta.id;
    setBusy(true);
    setUnavailable('');
    try {
      const b = await bicepAiReview(id);
      if (live.current && b.meta.id === id) onUpdate?.(b);
    } catch (err) {
      if (live.current) setUnavailable(errText(err));
    } finally {
      if (live.current) setBusy(false);
    }
  };

  return (
    <div className="card mb-3">
      <div className="card-header">
        <h3 className="card-title">AI review</h3>
        <button className="btn btn-sm" type="button" disabled={busy || !onUpdate} onClick={run}>
          {busy ? 'Reviewing…' : a ? 'Review again' : 'Get AI review'}
        </button>
      </div>
      <div className="card-body">
        <div className="text-muted small mb-2">
          Advice only, from the AI you picked in AI Setup. It cannot pass a build, remove a finding or change a file;
          where it disagrees with the rules, compiler or linter, the check wins.
        </div>
        {busy && <div className="alert alert-info mb-0">Asking the AI. A large build can take a minute or two.</div>}
        {!busy && unavailable && <div className="alert alert-warning mb-0">AI review unavailable: {unavailable}</div>}
        {!busy && !unavailable && !a && <div className="text-muted">No AI review yet.</div>}
        {!busy && a && (
          <>
            <div className="mb-2">
              <span
                className={
                  a.overall === 'pass' ? 'badge badge-green' : a.overall === 'fail' ? 'badge badge-red' : 'badge'
                }
              >
                AI view: {a.overall}
              </span>{' '}
              <span className="text-muted small">
                {a.provider} · {a.model} · {shortDate(a.createdAt)}
              </span>
            </div>
            <Overruled by={a.overallOverruledBy} />
            {a.summary && (
              <p className="mt-2" style={{ whiteSpace: 'pre-wrap' }}>
                {a.summary}
              </p>
            )}
            {a.items.length > 0 && (
              <div className="table-responsive">
                <table className="table table-vcenter card-table">
                  <tbody>
                    {a.items.map((it, i) => (
                      <tr key={i}>
                        <td style={{ width: 110 }}>
                          <span className={(VERDICT[it.verdict] ?? VERDICT.suggestion)[0]}>
                            {(VERDICT[it.verdict] ?? VERDICT.suggestion)[1]}
                          </span>
                        </td>
                        <td className="small" style={{ width: 200, wordBreak: 'break-all' }} title={it.resourceId}>
                          {it.resourceId ? it.resourceId.split('/').pop() : 'Whole build'}
                        </td>
                        <td>
                          <div style={{ textDecoration: it.overruledBy ? 'line-through' : undefined }}>{it.text}</div>
                          <Overruled by={it.overruledBy} />
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            {a.sources.length > 0 && (
              <div className="small text-muted mt-2">
                Pages from the Microsoft Learn search given to the AI:{' '}
                {a.sources.map((u) => (
                  <button
                    key={u}
                    className="btn btn-link btn-sm p-0 me-2 align-baseline"
                    type="button"
                    onClick={() => openExternal(u)}
                  >
                    {u.replace('https://learn.microsoft.com', '')}
                  </button>
                ))}
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
}

export function BuildReview({ build, onUpdate }: { build: BicepBuild; onUpdate?: (b: BicepBuild) => void }) {
  const { meta, body } = build;
  const [checking, setChecking] = useState(false);
  const [checkErr, setCheckErr] = useState('');

  const runCheckAgain = async () => {
    setChecking(true);
    setCheckErr('');
    try {
      const updated = await bicepCheck(meta.id);
      onUpdate?.(updated);
    } catch (e) {
      setCheckErr(errText(e));
    } finally {
      setChecking(false);
    }
  };

  return (
    <>
      {build.stale && (
        <div className="alert alert-warning">Stale: the estimate changed since this build. Generate again.</div>
      )}
      <div className="card mb-3">
        <div className="card-header">
          <h3 className="card-title">{meta.name}</h3>
          <div className="d-flex gap-2 align-items-center">
            <button className="btn btn-sm" type="button" disabled={checking} onClick={runCheckAgain}>
              {checking ? 'Checking…' : 'Check again'}
            </button>
            <StatusBadge status={meta.status} />
          </div>
        </div>
        <div className="card-body">
          {checkErr && <div className="alert alert-danger mb-2">{checkErr}</div>}
          <div className="mb-2">{body.message}</div>
          <div className="text-muted small">
            {meta.mode === 'auto' ? 'Auto build' : 'Guided build'} · {money(meta.total)} / month when built · updated{' '}
            {shortDate(meta.updatedAt)}
          </div>
          {body.checks.length > 0 && (
            <div className="mt-3">
              {body.checks.map((c) => (
                <details key={c.name} className="mb-1">
                  <summary>
                    <span className={c.ok ? 'badge badge-green' : 'badge badge-red'}>{c.ok ? 'pass' : 'fail'}</span>{' '}
                    {c.name}
                  </summary>
                  {c.output && (
                    <pre style={{ fontSize: 12, whiteSpace: 'pre-wrap', maxHeight: 240, overflow: 'auto' }}>
                      {c.output}
                    </pre>
                  )}
                </details>
              ))}
            </div>
          )}
        </div>
      </div>

      <div className="card mb-3">
        <div className="card-header">
          <h3 className="card-title">Findings</h3>
          <span className="badge">{body.findings.length}</span>
        </div>
        {body.findings.length === 0 ? (
          <div className="card-body text-muted">No design rule findings.</div>
        ) : (
          <div className="table-responsive">
            <table className="table table-vcenter card-table">
              <thead>
                <tr>
                  <th>Severity</th>
                  <th>Resource</th>
                  <th>Message</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {body.findings.map((f, i) => (
                  <tr key={i}>
                    <td>
                      <span className={f.severity === 'Error' ? 'badge badge-red' : 'badge badge-yellow'}>
                        {f.severity}
                      </span>
                    </td>
                    <td className="small">{f.resourceId}</td>
                    <td>{f.message}</td>
                    <td className="text-end">
                      {f.learnUrl && (
                        <button
                          className="btn btn-sm btn-ghost-primary"
                          type="button"
                          onClick={() => openExternal(f.learnUrl)}
                        >
                          Learn
                        </button>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>

      <AiReviewCard build={build} onUpdate={onUpdate} />
      <CodeBlock title="main.bicep" text={body.files.mainBicep} />
      <CodeBlock title="main.bicepparam" text={body.files.mainBicepparam} />
      {body.files.readme && <CodeBlock title="README.md" text={body.files.readme} />}
      <ExportPanel build={build} />
    </>
  );
}

// -- Wizard ---------------------------------------------------------------------------------------

interface BicepWizardPageProps {
  estimates: EstimateSummary[];
  currentEstimateId: string;
  /** Called after a build is saved, so the library count refreshes. */
  onSaved: () => void;
}

const STEPS = ['Estimate', 'Mode', 'Questions', 'Review'];

export function BicepWizardPage({ estimates, currentEstimateId, onSaved }: BicepWizardPageProps) {
  const [step, setStep] = useState(1);
  const [estimateId, setEstimateId] = useState('');
  const [mode, setMode] = useState<BuildMode>('auto');
  const [questions, setQuestions] = useState<WizardQuestion[]>([]);
  const [answers, setAnswers] = useState<Record<string, string>>({});
  const [build, setBuild] = useState<BicepBuild | null>(null);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');

  useEffect(() => {
    if (estimateId || !estimates.length) return;
    setEstimateId(estimates.some((e) => e.id === currentEstimateId) ? currentEstimateId : estimates[0].id);
  }, [estimates, currentEstimateId, estimateId]);

  const chosen = estimates.find((e) => e.id === estimateId);
  const missingRequired = questions.filter((q) => q.required && !(answers[q.id] ?? '').trim());

  const loadQuestions = async () => {
    setBusy('Loading questions…');
    setError('');
    try {
      const qs = await bicepQuestions(estimateId);
      setQuestions(qs);
      setAnswers(Object.fromEntries(qs.map((q) => [q.id, q.default])));
      setStep(3);
    } catch (err) {
      setError(errText(err));
    } finally {
      setBusy('');
    }
  };

  const generate = async () => {
    setError('');
    setBuild(null);
    try {
      setBusy('Generating…');
      const fresh = await bicepGenerate(estimateId, mode, mode === 'guided' ? answers : {});
      setBusy('Saving…');
      await bicepSave(fresh);
      onSaved();
      setBusy('Checking: rules, bicep build, bicep lint…');
      setBuild(await bicepCheck(fresh.meta.id));
      onSaved();
      setStep(4);
    } catch (err) {
      setError(errText(err));
    } finally {
      setBusy('');
    }
  };

  const restart = () => {
    setStep(1);
    setBuild(null);
    setQuestions([]);
    setAnswers({});
    setError('');
  };

  return (
    <>
      <div className="card mb-3">
        <div className="card-body py-2">
          <div className="flex gap-2 flex-wrap items-center">
            {STEPS.map((s, i) => {
              const n = i + 1;
              const skipped = n === 3 && mode === 'auto';
              return (
                <span key={s} className={`badge ${step === n ? 'badge-blue' : skipped ? '' : 'badge-outline'}`}>
                  {n}. {s}
                  {skipped ? ' (skipped)' : ''}
                </span>
              );
            })}
          </div>
        </div>
      </div>

      <PrerequisitesCard bicepBanner />
      {error && <div className="alert alert-danger">{error}</div>}
      {busy && <div className="alert alert-info">{busy}</div>}

      {step === 1 && (
        <div className="card">
          <div className="card-header">
            <h2 className="card-title">1. Pick a saved estimate</h2>
          </div>
          <div className="card-body">
            {!estimates.length ? (
              <div className="text-muted">
                No saved estimates. Save an estimate first; the builder works from saved ones.
              </div>
            ) : (
              <>
                <select className="form-select mb-2" value={estimateId} onChange={(e) => setEstimateId(e.target.value)}>
                  {estimates.map((e) => (
                    <option key={e.id} value={e.id}>
                      {e.name} · {e.resourceCount} resources{e.lastTotal ? ` · ${money(e.lastTotal)}/month` : ''}
                    </option>
                  ))}
                </select>
                {chosen?.description && <div className="text-muted small mb-2">{chosen.description}</div>}
                <div className="text-muted small mb-3">
                  The build uses the last saved version. Save the estimate first if you changed it.
                </div>
                <button className="btn btn-primary" type="button" disabled={!estimateId} onClick={() => setStep(2)}>
                  Next
                </button>
              </>
            )}
          </div>
        </div>
      )}

      {step === 2 && (
        <div className="card">
          <div className="card-header">
            <h2 className="card-title">2. Auto or guided</h2>
          </div>
          <div className="card-body">
            <label className="form-check mb-2">
              <input
                className="form-check-input"
                type="radio"
                checked={mode === 'auto'}
                onChange={() => setMode('auto')}
              />
              <span className="form-check-label">
                <strong>Auto build</strong>: every value is a default (naming, address spaces, admin names). Each
                default is listed at the top of main.bicep for review.
              </span>
            </label>
            <label className="form-check mb-3">
              <input
                className="form-check-input"
                type="radio"
                checked={mode === 'guided'}
                onChange={() => setMode('guided')}
              />
              <span className="form-check-label">
                <strong>Guided</strong>: answer a few questions; anything left as the default is still listed for
                review.
              </span>
            </label>
            <div className="flex gap-2">
              <button className="btn" type="button" onClick={() => setStep(1)}>
                Back
              </button>
              <button
                className="btn btn-primary"
                type="button"
                disabled={!!busy}
                onClick={() => (mode === 'guided' ? loadQuestions() : generate())}
              >
                {mode === 'guided' ? 'Next' : 'Generate'}
              </button>
            </div>
          </div>
        </div>
      )}

      {step === 3 && (
        <div className="card">
          <div className="card-header">
            <h2 className="card-title">3. Questions</h2>
          </div>
          <div className="card-body">
            {questions.length === 0 && <div className="text-muted mb-3">This estimate needs no answers.</div>}
            {questions.map((q) => (
              <div key={q.id} className="mb-3">
                <label className={`form-label${q.required ? ' required' : ''}`} htmlFor={`q-${q.id}`}>
                  {q.label}
                  {q.required && <span className="text-danger"> *</span>}
                </label>
                <input
                  id={`q-${q.id}`}
                  className="form-control"
                  value={answers[q.id] ?? ''}
                  onChange={(e) => setAnswers((a) => ({ ...a, [q.id]: e.target.value }))}
                />
                {q.help && <div className="form-hint text-muted small">{q.help}</div>}
              </div>
            ))}
            <div className="flex gap-2">
              <button className="btn" type="button" onClick={() => setStep(2)}>
                Back
              </button>
              <button
                className="btn btn-primary"
                type="button"
                disabled={!!busy || missingRequired.length > 0}
                title={missingRequired.length ? `Required: ${missingRequired.map((q) => q.label).join(', ')}` : ''}
                onClick={generate}
              >
                Generate
              </button>
            </div>
          </div>
        </div>
      )}

      {step === 4 && build && (
        <>
          <div className="alert alert-success flex items-center justify-between gap-2">
            <span>Saved to the Bicep Library.</span>
            <button className="btn btn-sm" type="button" onClick={restart}>
              New build
            </button>
          </div>
          <BuildReview build={build} onUpdate={setBuild} />
        </>
      )}
    </>
  );
}
