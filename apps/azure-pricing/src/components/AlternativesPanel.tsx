import { useEffect, useState } from 'react';
import { errText, suggestAlternatives } from '../lib/api';
import { money } from '../lib/format';
import { Estimate, PricedAlternative } from '../types';

interface AlternativesPanelProps {
  estimate: Estimate;
  onClose: () => void;
  onSaveVariant: (est: Estimate, monthly: string) => Promise<void>;
}

export function AlternativesPanel({ estimate, onClose, onSaveVariant }: AlternativesPanelProps) {
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [items, setItems] = useState<PricedAlternative[]>([]);
  const [savingId, setSavingId] = useState('');

  useEffect(() => {
    let alive = true;
    setLoading(true);
    setError('');
    suggestAlternatives(estimate)
      .then((res) => {
        if (alive) setItems(res);
      })
      .catch((e) => {
        if (alive) setError(errText(e));
      })
      .finally(() => {
        if (alive) setLoading(false);
      });
    return () => {
      alive = false;
    };
  }, [estimate]);

  const handleSave = async (alt: PricedAlternative) => {
    setSavingId(alt.id);
    setError('');
    try {
      await onSaveVariant(alt.estimate, alt.monthly);
    } catch (e) {
      setError(`Could not save variant: ${errText(e)}`);
    } finally {
      setSavingId('');
    }
  };

  return (
    <div className="card">
      <div className="card-header">
        <div>
          <h3 className="card-title mb-0">Suggested Alternative Configurations</h3>
          <div className="text-muted small">
            Deterministic what-if variants priced from the Azure Retail Prices API cache. Saving a variant creates a new
            estimate copy so your baseline stays untouched.
          </div>
        </div>
        <button className="btn btn-sm" type="button" onClick={onClose}>
          Close
        </button>
      </div>
      <div className="card-body">
        {loading && <div className="text-muted">Pricing alternative scenarios…</div>}
        {error && <div className="alert alert-danger mb-0">{error}</div>}
        {!loading && !error && items.length === 0 && (
          <div className="text-muted">
            No alternative scenarios apply to this estimate yet (add VMs, Nonprod resources, SQL, Storage, Firewall,
            Bastion, or DDoS to explore optimizations).
          </div>
        )}
        {!loading && !error && items.length > 0 && (
          <div className="d-flex flex-column gap-3">
            {items.map((alt) => {
              const saves = alt.monthlyDelta.startsWith('-');
              return (
                <div className="card" key={alt.id}>
                  <div className="card-body">
                    <div className="d-flex justify-content-between align-items-start gap-3 flex-wrap">
                      <div>
                        <div className="d-flex align-items-center gap-2 flex-wrap">
                          <span className="badge badge-blue">{alt.category}</span>
                          <strong>{alt.title}</strong>
                          {alt.incomplete && <span className="badge badge-yellow">Some meters missing</span>}
                        </div>
                        <div className="text-muted small mt-1">{alt.summary}</div>
                      </div>
                      <div className="text-end">
                        <div className="h3 mb-0">{money(alt.monthly)} / mo</div>
                        <div className={saves ? 'text-success small fw-semibold' : 'text-muted small'}>
                          {saves ? `Saves ${money(alt.monthlyDelta.slice(1))}/mo (${alt.percentSaved}%)` : `${money(alt.monthlyDelta)}/mo`}
                          {' · '}
                          {saves ? `${money(alt.annualDelta.slice(1))}/yr` : `${money(alt.annualDelta)}/yr`}
                        </div>
                      </div>
                    </div>

                    {alt.tradeoffs.length > 0 && (
                      <ul className="small text-muted mt-2 mb-2 ps-3">
                        {alt.tradeoffs.map((t, idx) => (
                          <li key={idx}>{t}</li>
                        ))}
                      </ul>
                    )}

                    <div className="d-flex justify-content-between align-items-center flex-wrap gap-2 mt-2">
                      <details className="small">
                        <summary className="text-muted">
                          Changed resources ({alt.comparison.resources.length})
                        </summary>
                        <ul className="mt-1 mb-0 ps-3">
                          {alt.comparison.resources.map((r) => (
                            <li key={r.name + r.environment + r.region}>
                              <strong>{r.name}</strong> ({r.environment || 'default'}): {r.changes.join('; ')} →{' '}
                              {money(r.delta)}/mo
                            </li>
                          ))}
                        </ul>
                      </details>
                      <button
                        className="btn btn-sm btn-primary"
                        type="button"
                        disabled={savingId === alt.id}
                        onClick={() => handleSave(alt)}
                      >
                        {savingId === alt.id ? 'Saving…' : 'Save as new estimate'}
                      </button>
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
