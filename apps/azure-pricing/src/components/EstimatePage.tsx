import { Fragment, useMemo, useState } from 'react';
import { ChevronDown, ChevronRight, Copy, Pencil, Trash2 } from 'lucide-react';
import { errText, intakeFollowup, openExternal } from '../lib/api';
import { downloadText, money, newId, num, slugify, unitMoney } from '../lib/format';
import { estimateCsv, estimateMarkdown, printEstimate } from '../lib/export';
import { regionName } from '../data/regions';
import { Estimate, KindDef, PricedEstimate, Resource } from '../types';
import { AlternativesPanel } from './AlternativesPanel';
import { ResourceEditor } from './ResourceEditor';

interface EstimatePageProps {
  estimate: Estimate;
  priced: PricedEstimate | null;
  pricing: boolean;
  pricedAt: string;
  priceError: string;
  catalog: KindDef[];
  dirty: boolean;
  onChange: (est: Estimate) => void;
  onPrice: (refresh: boolean) => void;
  onSave: () => void;
  onSaveVariant: (est: Estimate, monthly: string) => Promise<void>;
}

const STATUS_BADGE: Record<string, string> = {
  known: 'badge badge-green',
  assumed: 'badge badge-yellow',
  'needs-input': 'badge badge-red'
};

function blankResource(env: string, region: string): Resource {
  return {
    id: newId('r'),
    name: '',
    kind: 'vm',
    environment: env,
    region,
    quantity: 1,
    hours: '730',
    commitment: 'payg',
    params: {},
    vnet: '',
    subnet: '',
    connectsTo: [],
    status: 'known',
    source: '',
    notes: '',
    learnRefs: []
  };
}

function paramSummary(r: Resource): string {
  return Object.entries(r.params)
    .filter(([, v]) => v !== '')
    .map(([k, v]) => `${k}: ${v}`)
    .join(' · ');
}

export function EstimatePage({
  estimate,
  priced,
  pricing,
  pricedAt,
  priceError,
  catalog,
  dirty,
  onChange,
  onPrice,
  onSave,
  onSaveVariant
}: EstimatePageProps) {
  const [editing, setEditing] = useState<Resource | null>(null);
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [envFilter, setEnvFilter] = useState('');
  const [search, setSearch] = useState('');
  const [showAlternatives, setShowAlternatives] = useState(false);
  const [followupError, setFollowupError] = useState('');
  const result = priced?.result || null;
  const openQuestionsCount = estimate.questions.filter((q) => !q.answer).length;
  const hasGaps = openQuestionsCount > 0 || (result ? result.totals.errorCount > 0 || result.totals.needsInputCount > 0 : false);

  const downloadFollowup = async () => {
    setFollowupError('');
    try {
      const md = await intakeFollowup(estimate);
      downloadText(`${slugify(estimate.name)}-followup-intake.md`, md, 'text/markdown;charset=utf-8');
    } catch (e) {
      setFollowupError(`Could not generate follow-up intake: ${errText(e)}`);
    }
  };

  const environments = useMemo(() => {
    const s = new Set(estimate.resources.map((r) => r.environment).filter(Boolean));
    if (!s.size) ['Prod', 'Nonprod'].forEach((e) => s.add(e));
    return Array.from(s);
  }, [estimate.resources]);

  const kindLabel = (id: string) => catalog.find((k) => k.id === id)?.label || id;

  const update = (patch: Partial<Estimate>) => onChange({ ...estimate, ...patch });
  const saveResource = (r: Resource) => {
    const exists = estimate.resources.some((x) => x.id === r.id);
    update({ resources: exists ? estimate.resources.map((x) => (x.id === r.id ? r : x)) : [...estimate.resources, r] });
    setEditing(null);
  };
  const removeResource = (id: string) =>
    update({
      resources: estimate.resources
        .filter((x) => x.id !== id)
        .map((x) => ({ ...x, connectsTo: x.connectsTo.filter((c) => c !== id) })),
      questions: estimate.questions.filter((q) => q.resourceId !== id)
    });
  const duplicate = (r: Resource) => {
    const copy = {
      ...r,
      id: newId('r'),
      name: `${r.name} (copy)`,
      params: { ...r.params },
      learnRefs: [...r.learnRefs]
    };
    update({ resources: [...estimate.resources, copy] });
  };
  const toggle = (id: string) =>
    setExpanded((prev) => {
      const n = new Set(prev);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });

  const q = search.trim().toLowerCase();
  const visible = estimate.resources.filter(
    (r) =>
      (!envFilter || r.environment === envFilter) &&
      (!q || `${r.name} ${r.kind} ${r.region} ${paramSummary(r)} ${r.notes}`.toLowerCase().includes(q))
  );
  const groups = Array.from(new Set(visible.map((r) => r.environment || '(none)')));
  const openQuestions = estimate.questions.filter((x) => !x.answer.trim());
  const lineErrors = result?.lines.filter((l) => l.error) || [];

  return (
    <div className="d-flex flex-column gap-3">
      <div className="card">
        <div className="card-body flex items-center gap-2 flex-wrap">
          <input
            className="form-control"
            style={{ maxWidth: 360, fontWeight: 600 }}
            aria-label="Estimate name"
            value={estimate.name}
            onChange={(e) => update({ name: e.target.value })}
          />
          <button className="btn btn-primary" type="button" onClick={onSave}>
            {dirty ? 'Save to library' : 'Saved'}
          </button>
          <button className="btn" type="button" disabled={pricing} onClick={() => onPrice(false)}>
            {pricing ? 'Pricing…' : 'Recalculate'}
          </button>
          <button
            className="btn"
            type="button"
            disabled={pricing}
            onClick={() => onPrice(true)}
            title="Fetch every price again from the API"
          >
            Refresh prices
          </button>
          <button
            className="btn"
            type="button"
            onClick={() => setEditing(blankResource(envFilter || environments[0] || 'Prod', 'eastus2'))}
          >
            Add resource
          </button>
          <button
            className={showAlternatives ? 'btn btn-primary' : 'btn'}
            type="button"
            disabled={!estimate.resources.length}
            onClick={() => setShowAlternatives((v) => !v)}
          >
            Alternatives
          </button>
          {hasGaps && (
            <button
              className="btn btn-outline"
              type="button"
              title="Download an updated intake .md listing only open questions and missing values for any AI tool"
              onClick={downloadFollowup}
            >
              Follow-up intake .md
            </button>
          )}
          <div className="ms-auto flex gap-2 flex-wrap">
            <button
              className="btn btn-sm"
              type="button"
              disabled={!result}
              onClick={() =>
                result && downloadText(`${slugify(estimate.name)}.csv`, estimateCsv(result), 'text/csv;charset=utf-8')
              }
            >
              CSV
            </button>
            <button
              className="btn btn-sm"
              type="button"
              onClick={() =>
                downloadText(
                  `${slugify(estimate.name)}.md`,
                  estimateMarkdown(estimate, result),
                  'text/markdown;charset=utf-8'
                )
              }
            >
              Markdown
            </button>
            <button
              className="btn btn-sm"
              type="button"
              onClick={() =>
                downloadText(`${slugify(estimate.name)}.json`, JSON.stringify(estimate, null, 2), 'application/json')
              }
            >
              JSON
            </button>
            <button
              className="btn btn-sm"
              type="button"
              disabled={!result}
              onClick={() => result && printEstimate(estimate, result)}
            >
              Print / PDF
            </button>
          </div>
        </div>
        <div className="card-footer text-muted small">
          {priceError
            ? `Pricing failed: ${priceError}`
            : priced
              ? `Priced ${pricedAt}: ${priced.fromCache} meter group(s) from the local cache, ${priced.fetched} fetched from the Azure Retail Prices API${
                  priced.staleUsed ? `, ${priced.staleUsed} from an older cache because the API was unreachable` : ''
                }. List prices in USD.`
              : 'Not priced yet.'}
        </div>
      </div>

      {followupError && <div className="alert alert-danger mb-0">{followupError}</div>}

      {showAlternatives && (
        <AlternativesPanel
          estimate={estimate}
          onClose={() => setShowAlternatives(false)}
          onSaveVariant={onSaveVariant}
        />
      )}

      {result && (
        <div className="stat-row">
          <div className="card stat">
            <div className="stat-label">Monthly total</div>
            <div className="stat-value">{money(result.totals.monthly)}</div>
            <div className="text-muted small">{money(result.totals.annual)} a year</div>
          </div>
          {Object.entries(result.totals.byEnvironment).map(([env, v]) => (
            <div className="card stat" key={env}>
              <div className="stat-label">{env}</div>
              <div className="stat-value">{money(v)}</div>
              <div className="text-muted small">
                {Object.entries(result.totals.byEnvironmentRegion[env] || {})
                  .map(([reg, x]) => `${regionName(reg)} ${money(x)}`)
                  .join(' · ')}
              </div>
            </div>
          ))}
          <div className="card stat">
            <div className="stat-label">Needs attention</div>
            <div className="stat-value">{lineErrors.length + openQuestions.length}</div>
            <div className="text-muted small">
              {lineErrors.length} unpriced line(s) · {openQuestions.length} open question(s)
            </div>
          </div>
        </div>
      )}

      {openQuestions.length > 0 && (
        <div className="card">
          <div className="card-header">
            <h3 className="card-title">Open questions</h3>
            <span className="text-muted small">The design does not say. Answer here, then edit the resource.</span>
          </div>
          <div className="list-group list-group-flush">
            {openQuestions.map((qq) => {
              const res = estimate.resources.find((r) => r.id === qq.resourceId);
              return (
                <div className="list-group-item flex items-center gap-2 flex-wrap" key={qq.id}>
                  <div style={{ flex: 1, minWidth: 260 }}>{qq.text}</div>
                  <input
                    className="form-control form-control-sm"
                    style={{ maxWidth: 260 }}
                    placeholder="Answer or decision"
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') {
                        const v = (e.target as HTMLInputElement).value;
                        update({
                          questions: estimate.questions.map((x) =>
                            x.id === qq.id ? { ...x, answer: v || 'Resolved' } : x
                          )
                        });
                      }
                    }}
                  />
                  {res && (
                    <button className="btn btn-sm" type="button" onClick={() => setEditing(res)}>
                      Edit {res.name}
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      )}

      <div className="card">
        <div className="card-header">
          <h3 className="card-title">Resources</h3>
          <div className="flex gap-2">
            <select
              className="form-select form-select-sm"
              style={{ width: 'auto' }}
              value={envFilter}
              onChange={(e) => setEnvFilter(e.target.value)}
            >
              <option value="">All environments</option>
              {environments.map((e) => (
                <option key={e} value={e}>
                  {e}
                </option>
              ))}
            </select>
            <input
              className="form-control form-control-sm"
              style={{ width: 200 }}
              placeholder="Filter"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
            />
          </div>
        </div>
        {!estimate.resources.length ? (
          <div className="card-body text-muted">No resources yet. Import a design or add resources one by one.</div>
        ) : (
          <div className="table-responsive">
            <table className="table table-vcenter card-table est-table">
              <thead>
                <tr>
                  <th style={{ width: 28 }} />
                  <th>Resource</th>
                  <th>Kind</th>
                  <th>Region</th>
                  <th className="text-end">Qty</th>
                  <th>Settings</th>
                  <th className="text-end">Monthly</th>
                  <th style={{ width: 110 }} />
                </tr>
              </thead>
              <tbody>
                {groups.map((env) => {
                  const rs = visible.filter((r) => (r.environment || '(none)') === env);
                  return (
                    <Fragment key={env}>
                      <tr className="group-row">
                        <td colSpan={6}>{env}</td>
                        <td className="text-end">{result ? money(result.totals.byEnvironment[env]) : ''}</td>
                        <td />
                      </tr>
                      {rs.map((r) => {
                        const lines = result?.lines.filter((l) => l.resourceId === r.id) || [];
                        const hasErr = lines.some((l) => l.error);
                        const open = expanded.has(r.id);
                        return (
                          <Fragment key={r.id}>
                            <tr className={hasErr ? 'row-error' : ''}>
                              <td>
                                <button
                                  className="btn btn-sm btn-ghost-secondary p-0"
                                  type="button"
                                  aria-label="Show lines"
                                  onClick={() => toggle(r.id)}
                                >
                                  {open ? <ChevronDown size={16} /> : <ChevronRight size={16} />}
                                </button>
                              </td>
                              <td>
                                <div className="fw-semibold">{r.name}</div>
                                <span className={STATUS_BADGE[r.status] || 'badge'}>{r.status}</span>
                              </td>
                              <td>{kindLabel(r.kind)}</td>
                              <td>{regionName(r.region)}</td>
                              <td className="text-end">{r.quantity}</td>
                              <td className="small text-muted settings-cell">
                                {paramSummary(r)}
                                {r.commitment !== 'payg' ? ` · ${r.commitment}` : ''}
                                {Number(r.hours) !== 730 && catalog.find((k) => k.id === r.kind)?.usesHours
                                  ? ` · ${r.hours} h`
                                  : ''}
                              </td>
                              <td className="text-end fw-semibold">
                                {hasErr ? (
                                  <span className="text-danger">check</span>
                                ) : result ? (
                                  money(result.totals.byResource[r.id] || '0')
                                ) : (
                                  ''
                                )}
                              </td>
                              <td className="text-end">
                                <button
                                  className="btn btn-sm btn-ghost-secondary p-1"
                                  type="button"
                                  title="Edit"
                                  onClick={() => setEditing(r)}
                                >
                                  <Pencil size={14} />
                                </button>
                                <button
                                  className="btn btn-sm btn-ghost-secondary p-1"
                                  type="button"
                                  title="Duplicate"
                                  onClick={() => duplicate(r)}
                                >
                                  <Copy size={14} />
                                </button>
                                <button
                                  className="btn btn-sm btn-ghost-danger p-1"
                                  type="button"
                                  title="Delete"
                                  onClick={() => removeResource(r.id)}
                                >
                                  <Trash2 size={14} />
                                </button>
                              </td>
                            </tr>
                            {open && (
                              <tr className="detail-row">
                                <td />
                                <td colSpan={7}>
                                  {r.notes && <div className="small mb-1">Notes: {r.notes}</div>}
                                  {r.source && <div className="small text-muted mb-2">Source: {r.source}</div>}
                                  <table className="table table-sm mb-2 lines-table">
                                    <thead>
                                      <tr>
                                        <th>Line</th>
                                        <th>Meter</th>
                                        <th className="text-end">Unit price</th>
                                        <th className="text-end">Usage</th>
                                        <th className="text-end">×</th>
                                        <th className="text-end">Monthly</th>
                                      </tr>
                                    </thead>
                                    <tbody>
                                      {lines.map((l, i) => (
                                        <tr key={i}>
                                          <td>
                                            {l.label}
                                            {l.note && <div className="text-muted small">{l.note}</div>}
                                            {l.reference && (
                                              <button
                                                className="btn btn-link btn-sm p-0 d-block"
                                                type="button"
                                                onClick={() => openExternal(l.reference)}
                                              >
                                                Microsoft Learn
                                              </button>
                                            )}
                                          </td>
                                          <td className="small">
                                            {l.error ? (
                                              <span className="text-danger">{l.error}</span>
                                            ) : (
                                              <>
                                                {l.productName} · {l.skuName} · {l.meterName}
                                                <div className="text-muted">
                                                  {l.priceRegion} · effective {l.effectiveDate}
                                                  {l.tiered ? ' · tiered' : ''}
                                                </div>
                                              </>
                                            )}
                                          </td>
                                          <td className="text-end small">
                                            {l.error
                                              ? ''
                                              : l.tiered
                                                ? `tiered, from ${unitMoney(l.unitPrice)} / ${l.unitOfMeasure}`
                                                : `${unitMoney(l.unitPrice)} / ${l.commitment.startsWith('ri') ? 'term' : l.unitOfMeasure}`}
                                          </td>
                                          <td className="text-end small">{num(l.usage)}</td>
                                          <td className="text-end small">{num(l.multiplier)}</td>
                                          <td className="text-end">{l.error ? '' : money(l.monthly)}</td>
                                        </tr>
                                      ))}
                                      {!lines.length && (
                                        <tr>
                                          <td colSpan={6} className="text-muted">
                                            {result ? 'No Azure charge.' : 'Not priced yet.'}
                                          </td>
                                        </tr>
                                      )}
                                    </tbody>
                                  </table>
                                  {r.learnRefs.length > 0 && (
                                    <div className="small">
                                      Microsoft Learn:{' '}
                                      {r.learnRefs.map((ref) => (
                                        <button
                                          key={ref.url}
                                          className="btn btn-link btn-sm p-0 me-2"
                                          type="button"
                                          onClick={() => openExternal(ref.url)}
                                        >
                                          {ref.title}
                                        </button>
                                      ))}
                                    </div>
                                  )}
                                </td>
                              </tr>
                            )}
                          </Fragment>
                        );
                      })}
                    </Fragment>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </div>

      {editing && (
        <ResourceEditor
          resource={editing}
          catalog={catalog}
          others={estimate.resources.filter((x) => x.id !== editing.id)}
          environments={environments}
          onSave={saveResource}
          onCancel={() => setEditing(null)}
        />
      )}
    </div>
  );
}
