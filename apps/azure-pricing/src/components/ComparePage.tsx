import { useEffect, useState } from 'react';
import { compareEstimates, errText } from '../lib/api';
import { money } from '../lib/format';
import { Comparison, EstimateSummary, GroupDiff } from '../types';

interface ComparePageProps {
  items: EstimateSummary[];
  currentId: string;
}

// Display only: every amount and difference is worked out in Rust (Decimal).
function Delta({ v }: { v: string }) {
  const n = Number(v);
  if (!Number.isFinite(n) || n === 0) return <span className="text-muted">—</span>;
  return <span className={n > 0 ? 'text-danger' : 'text-success'}>{n > 0 ? '+' : ''}{money(v)}</span>;
}

function GroupTable({ title, rows }: { title: string; rows: GroupDiff[] }) {
  if (rows.length === 0) return null;
  return (
    <div className="card mb-3">
      <div className="card-header">
        <h3 className="card-title">{title}</h3>
      </div>
      <table className="table table-vcenter card-table">
        <thead>
          <tr>
            <th></th>
            <th className="text-end">A</th>
            <th className="text-end">B</th>
            <th className="text-end">Difference</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((g) => (
            <tr key={g.key}>
              <td>{g.key || '(none)'}</td>
              <td className="text-end">{money(g.a)}</td>
              <td className="text-end">{money(g.b)}</td>
              <td className="text-end">
                <Delta v={g.delta} />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function ComparePage({ items, currentId }: ComparePageProps) {
  const [aId, setAId] = useState('');
  const [bId, setBId] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [cmp, setCmp] = useState<Comparison | null>(null);

  useEffect(() => {
    if (!aId && items.length > 0) setAId(items.some((i) => i.id === currentId) ? currentId : items[0].id);
  }, [items, currentId, aId]);

  const run = async () => {
    setBusy(true);
    setError('');
    setCmp(null);
    try {
      setCmp(await compareEstimates(aId, bId));
    } catch (err) {
      setError(errText(err));
    } finally {
      setBusy(false);
    }
  };

  const picker = (label: string, value: string, set: (v: string) => void) => (
    <label className="form-label" style={{ flex: 1 }}>
      {label}
      <select className="form-select" value={value} onChange={(e) => set(e.target.value)}>
        <option value="">Choose a saved estimate…</option>
        {items.map((i) => (
          <option key={i.id} value={i.id}>
            {i.name}
          </option>
        ))}
      </select>
    </label>
  );

  return (
    <div>
      <div className="card mb-3">
        <div className="card-body">
          <p className="text-muted">
            Duplicate an estimate in Saved Estimates, change one decision (a tier, a VM size, a region), save it, and
            compare the two here. Both are priced from the local price cache.
          </p>
          <div className="flex gap-2 items-end flex-wrap">
            {picker('A (baseline)', aId, setAId)}
            {picker('B', bId, setBId)}
            <button className="btn btn-primary" type="button" disabled={!aId || !bId || aId === bId || busy} onClick={run}>
              {busy ? 'Pricing…' : 'Compare'}
            </button>
          </div>
          {items.length < 2 && <div className="text-muted mt-2">Save at least two estimates to compare them.</div>}
          {error && <div className="text-danger mt-2">{error}</div>}
        </div>
      </div>

      {cmp && (
        <>
          <div className="card mb-3">
            <div className="card-body flex gap-4 flex-wrap">
              <div>
                <div className="text-muted">A: {cmp.aName}</div>
                <div className="h2">{money(cmp.aTotal)}</div>
              </div>
              <div>
                <div className="text-muted">B: {cmp.bName}</div>
                <div className="h2">{money(cmp.bTotal)}</div>
              </div>
              <div>
                <div className="text-muted">B minus A, per month</div>
                <div className="h2">
                  <Delta v={cmp.delta} />
                </div>
              </div>
            </div>
            {(cmp.aErrors > 0 || cmp.bErrors > 0) && (
              <div className="card-body text-warning">
                Lines with errors are not in the totals (A: {cmp.aErrors}, B: {cmp.bErrors}), so a total may be too
                low. Open the estimate to fix them.
              </div>
            )}
          </div>

          <div className="card mb-3">
            <div className="card-header">
              <h3 className="card-title">Resources that differ</h3>
              <span className="text-muted">{cmp.unchangedCount} unchanged</span>
            </div>
            {cmp.resources.length === 0 ? (
              <div className="card-body text-muted">No resource differs.</div>
            ) : (
              <table className="table table-vcenter card-table">
                <thead>
                  <tr>
                    <th>Resource</th>
                    <th>What changed</th>
                    <th className="text-end">A</th>
                    <th className="text-end">B</th>
                    <th className="text-end">Difference</th>
                  </tr>
                </thead>
                <tbody>
                  {cmp.resources.map((r, i) => (
                    <tr key={`${r.name}-${i}`}>
                      <td>
                        <div>{r.name}</div>
                        <div className="text-muted small">
                          {r.kind} · {r.environment} · {r.region}
                        </div>
                      </td>
                      <td className="small">
                        {r.changes.map((c) => (
                          <div key={c}>{c}</div>
                        ))}
                      </td>
                      <td className="text-end">
                        {r.a === null ? '—' : money(r.a)}
                        {r.aIncomplete && <div className="text-warning small">has errors</div>}
                      </td>
                      <td className="text-end">
                        {r.b === null ? '—' : money(r.b)}
                        {r.bIncomplete && <div className="text-warning small">has errors</div>}
                      </td>
                      <td className="text-end">
                        <Delta v={r.delta} />
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>

          <GroupTable title="By environment" rows={cmp.byEnvironment} />
          <GroupTable title="By environment and region" rows={cmp.byEnvironmentRegion} />
          <GroupTable title="By category" rows={cmp.byCategory} />
        </>
      )}
    </div>
  );
}
