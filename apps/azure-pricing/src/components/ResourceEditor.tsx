import { useEffect, useState } from 'react';
import { errText, learnSearch, openExternal } from '../lib/api';
import { REGIONS } from '../data/regions';
import { KindDef, LearnDoc, Resource, ResourceStatus } from '../types';

interface ResourceEditorProps {
  resource: Resource;
  catalog: KindDef[];
  others: Resource[];
  environments: string[];
  onSave: (r: Resource) => void;
  onCancel: () => void;
}

const COMMITMENTS = [
  { id: 'payg', label: 'Pay as you go' },
  { id: 'ri-1y', label: 'Reserved, 1 year' },
  { id: 'ri-3y', label: 'Reserved, 3 years' },
  { id: 'sp-1y', label: 'Savings plan, 1 year' },
  { id: 'sp-3y', label: 'Savings plan, 3 years' }
];

export function ResourceEditor({ resource, catalog, others, environments, onSave, onCancel }: ResourceEditorProps) {
  const [r, setR] = useState<Resource>(resource);
  const [learnDocs, setLearnDocs] = useState<LearnDoc[]>([]);
  const [learnMsg, setLearnMsg] = useState('');
  const def = catalog.find((k) => k.id === r.kind);

  useEffect(() => setR(resource), [resource]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onCancel();
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onCancel]);

  const set = <K extends keyof Resource>(k: K, v: Resource[K]) => setR((prev) => ({ ...prev, [k]: v }));
  const setParam = (k: string, v: string) => setR((prev) => ({ ...prev, params: { ...prev.params, [k]: v } }));

  const searchLearn = async () => {
    setLearnMsg('Searching Microsoft Learn…');
    try {
      const q = `Azure ${def?.label || r.kind} ${r.params.sku || r.params.tier || ''} pricing limits`.trim();
      const docs = await learnSearch(q, 5);
      setLearnDocs(docs.filter((d) => d.url));
      setLearnMsg(docs.length ? '' : 'No results.');
    } catch (err) {
      setLearnMsg(`Learn search failed: ${errText(err)}`);
    }
  };

  const regionKnown = REGIONS.some((x) => x.id === r.region);

  return (
    <div className="modal-backdrop-custom" role="dialog" aria-modal="true">
      <div className="card modal-card">
        <div className="card-header">
          <h2 className="card-title">{resource.name ? `Edit: ${resource.name}` : 'Add resource'}</h2>
          <button type="button" className="btn-close" aria-label="Close" onClick={onCancel} />
        </div>
        <div className="card-body modal-scroll d-flex flex-column gap-3">
          <div className="row">
            <div className="col-6">
              <label className="form-label">Name</label>
              <input className="form-control" value={r.name} onChange={(e) => set('name', e.target.value)} />
            </div>
            <div className="col-6">
              <label className="form-label">Kind</label>
              <select
                className="form-select"
                value={r.kind}
                onChange={(e) => setR((prev) => ({ ...prev, kind: e.target.value, params: {} }))}
              >
                {Array.from(new Set(catalog.map((k) => k.category))).map((cat) => (
                  <optgroup key={cat} label={cat}>
                    {catalog
                      .filter((k) => k.category === cat)
                      .map((k) => (
                        <option key={k.id} value={k.id}>
                          {k.label}
                        </option>
                      ))}
                  </optgroup>
                ))}
              </select>
              {def?.notes && <div className="form-hint">{def.notes}</div>}
            </div>
          </div>

          <div className="row">
            <div className="col-4">
              <label className="form-label">Environment</label>
              <input
                className="form-control"
                list="envList"
                value={r.environment}
                onChange={(e) => set('environment', e.target.value)}
              />
              <datalist id="envList">
                {environments.map((e) => (
                  <option key={e} value={e} />
                ))}
              </datalist>
            </div>
            <div className="col-4">
              <label className="form-label">Region</label>
              <select
                className="form-select"
                value={regionKnown ? r.region : '__other'}
                onChange={(e) => set('region', e.target.value === '__other' ? '' : e.target.value)}
              >
                {REGIONS.map((x) => (
                  <option key={x.id} value={x.id}>
                    {x.name} ({x.id})
                  </option>
                ))}
                <option value="__other">Other…</option>
              </select>
              {!regionKnown && (
                <input
                  className="form-control mt-1"
                  placeholder="armRegionName, for example westus3"
                  value={r.region}
                  onChange={(e) => set('region', e.target.value.trim().toLowerCase())}
                />
              )}
            </div>
            <div className="col-4">
              <label className="form-label">Status</label>
              <select
                className="form-select"
                value={r.status}
                onChange={(e) => set('status', e.target.value as ResourceStatus)}
              >
                <option value="known">Known (stated in the design)</option>
                <option value="assumed">Assumed</option>
                <option value="needs-input">Needs input</option>
              </select>
            </div>
          </div>

          {(def?.usesQuantity || def?.usesHours || def?.usesCommitment) && (
            <div className="row">
              {def?.usesQuantity && (
                <div className="col-4">
                  <label className="form-label">Quantity</label>
                  <input
                    className="form-control"
                    type="number"
                    min={1}
                    value={r.quantity}
                    onChange={(e) => set('quantity', Math.max(1, Math.round(Number(e.target.value) || 1)))}
                  />
                </div>
              )}
              {def?.usesHours && (
                <div className="col-4">
                  <label className="form-label">Hours a month</label>
                  <input
                    className="form-control"
                    type="number"
                    min={0}
                    max={744}
                    value={r.hours}
                    onChange={(e) => set('hours', e.target.value)}
                  />
                  <div className="form-hint">730 = always on</div>
                </div>
              )}
              {def?.usesCommitment && (
                <div className="col-4">
                  <label className="form-label">Pricing</label>
                  <select
                    className="form-select"
                    value={r.commitment}
                    onChange={(e) => set('commitment', e.target.value)}
                  >
                    {COMMITMENTS.map((c) => (
                      <option key={c.id} value={c.id}>
                        {c.label}
                      </option>
                    ))}
                  </select>
                </div>
              )}
            </div>
          )}

          {def && def.params.length > 0 && (
            <div className="row">
              {def.params.map((p) => (
                <div className="col-6" key={p.key}>
                  <label className="form-label">
                    {p.label}
                    {p.required && <span className="text-danger"> *</span>}
                  </label>
                  {p.kind === 'select' ? (
                    <select
                      className="form-select"
                      value={r.params[p.key] ?? p.default}
                      onChange={(e) => setParam(p.key, e.target.value)}
                    >
                      {p.options.map((o) => (
                        <option key={o} value={o}>
                          {o || '(none)'}
                        </option>
                      ))}
                    </select>
                  ) : p.kind === 'bool' ? (
                    <label className="form-check form-switch mt-2">
                      <input
                        className="form-check-input"
                        type="checkbox"
                        checked={/^(yes|true|1)$/i.test(r.params[p.key] ?? p.default)}
                        onChange={(e) => setParam(p.key, e.target.checked ? 'yes' : 'no')}
                      />
                      <span className="form-check-label">
                        {/^(yes|true|1)$/i.test(r.params[p.key] ?? p.default) ? 'Yes' : 'No'}
                      </span>
                    </label>
                  ) : (
                    <input
                      className="form-control"
                      type={p.kind === 'number' ? 'number' : 'text'}
                      min={p.kind === 'number' ? 0 : undefined}
                      placeholder={p.default}
                      value={r.params[p.key] ?? ''}
                      onChange={(e) => setParam(p.key, e.target.value)}
                    />
                  )}
                  {p.help && <div className="form-hint">{p.help}</div>}
                </div>
              ))}
            </div>
          )}

          <div className="row">
            <div className="col-4">
              <label className="form-label">VNet</label>
              <input className="form-control" value={r.vnet} onChange={(e) => set('vnet', e.target.value)} />
            </div>
            <div className="col-4">
              <label className="form-label">Subnet</label>
              <input className="form-control" value={r.subnet} onChange={(e) => set('subnet', e.target.value)} />
            </div>
            <div className="col-4">
              <label className="form-label">Connects to</label>
              <select
                className="form-select"
                multiple
                size={4}
                value={r.connectsTo}
                onChange={(e) =>
                  set(
                    'connectsTo',
                    Array.from(e.target.selectedOptions).map((o) => o.value)
                  )
                }
              >
                {others.map((o) => (
                  <option key={o.id} value={o.id}>
                    {o.name} ({o.environment})
                  </option>
                ))}
              </select>
            </div>
          </div>

          <div className="row">
            <div className="col-6">
              <label className="form-label">Source in the design</label>
              <textarea
                className="form-control"
                rows={2}
                value={r.source}
                onChange={(e) => set('source', e.target.value)}
              />
            </div>
            <div className="col-6">
              <label className="form-label">Notes and assumptions</label>
              <textarea
                className="form-control"
                rows={2}
                value={r.notes}
                onChange={(e) => set('notes', e.target.value)}
              />
            </div>
          </div>

          <div>
            <div className="flex items-center justify-between">
              <label className="form-label mb-0">Microsoft Learn references</label>
              <button className="btn btn-sm" type="button" onClick={searchLearn}>
                Search Learn
              </button>
            </div>
            <ul className="list-unstyled mt-2 mb-0 small">
              {r.learnRefs.map((ref) => (
                <li key={ref.url} className="flex items-center gap-2">
                  <button className="btn btn-link btn-sm p-0" type="button" onClick={() => openExternal(ref.url)}>
                    {ref.title}
                  </button>
                  <button
                    className="btn btn-sm btn-ghost-danger p-0 px-1"
                    type="button"
                    aria-label="Remove reference"
                    onClick={() =>
                      set(
                        'learnRefs',
                        r.learnRefs.filter((x) => x.url !== ref.url)
                      )
                    }
                  >
                    ×
                  </button>
                </li>
              ))}
            </ul>
            {learnMsg && <div className="text-muted small">{learnMsg}</div>}
            {learnDocs.length > 0 && (
              <div className="learn-results mt-2">
                {learnDocs.map((d) => (
                  <div key={d.url} className="learn-result">
                    <div className="flex items-center justify-between gap-2">
                      <strong className="small">{d.title}</strong>
                      <button
                        className="btn btn-sm"
                        type="button"
                        disabled={r.learnRefs.some((x) => x.url === d.url)}
                        onClick={() => set('learnRefs', [...r.learnRefs, { title: d.title, url: d.url }])}
                      >
                        Attach
                      </button>
                    </div>
                    <div className="text-muted small learn-snippet">{d.content.slice(0, 400)}</div>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
        <div className="card-footer flex gap-2 justify-between">
          <button className="btn" type="button" onClick={onCancel}>
            Cancel
          </button>
          <button className="btn btn-primary" type="button" disabled={!r.name.trim()} onClick={() => onSave(r)}>
            Save resource
          </button>
        </div>
      </div>
    </div>
  );
}
