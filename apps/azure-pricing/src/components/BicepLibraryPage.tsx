import { useState } from 'react';
import { bicepDelete, bicepGet, errText } from '../lib/api';
import { money, shortDate } from '../lib/format';
import { BicepBuild, BicepBuildMeta, EstimateSummary } from '../types';
import { BuildReview, StatusBadge } from './BicepWizardPage';

interface BicepLibraryPageProps {
  items: BicepBuildMeta[];
  estimates: EstimateSummary[];
  /** Reload the list after a delete. */
  onChanged: () => void;
  onNewBuild: () => void;
}

export function BicepLibraryPage({ items, estimates, onChanged, onNewBuild }: BicepLibraryPageProps) {
  const [search, setSearch] = useState('');
  const [confirmId, setConfirmId] = useState('');
  const [open, setOpen] = useState<BicepBuild | null>(null);
  const [busyId, setBusyId] = useState('');
  const [error, setError] = useState('');
  const q = search.trim().toLowerCase();
  const estimateName = (id: string) => estimates.find((e) => e.id === id)?.name ?? `${id} (deleted)`;
  const filtered = items.filter((i) => !q || `${i.name} ${estimateName(i.estimateId)}`.toLowerCase().includes(q));

  const openBuild = async (id: string) => {
    setBusyId(id);
    setError('');
    try {
      // Re-prices the estimate, so `stale` is current.
      setOpen(await bicepGet(id));
    } catch (err) {
      setError(errText(err));
    } finally {
      setBusyId('');
    }
  };

  const remove = async (id: string) => {
    setError('');
    try {
      await bicepDelete(id);
      if (open?.meta.id === id) setOpen(null);
      onChanged();
    } catch (err) {
      setError(errText(err));
    } finally {
      setConfirmId('');
    }
  };

  if (open) {
    return (
      <>
        <div className="mb-3">
          <button className="btn btn-sm" type="button" onClick={() => setOpen(null)}>
            ← Back to the Bicep Library
          </button>
        </div>
        <BuildReview build={open} onUpdate={setOpen} />
      </>
    );
  }

  return (
    <div className="card">
      <div className="card-header">
        <h2 className="card-title">Bicep builds</h2>
        <div className="flex gap-2">
          <input
            className="form-control form-control-sm"
            style={{ width: 220 }}
            placeholder="Search"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
          <button className="btn btn-sm btn-primary" type="button" onClick={onNewBuild}>
            New build
          </button>
        </div>
      </div>
      {error && <div className="card-body py-2"><div className="alert alert-danger mb-0">{error}</div></div>}
      {!filtered.length ? (
        <div className="card-body text-muted">
          {items.length ? 'Nothing matches.' : 'No Bicep builds yet. Make one with the Bicep Builder.'}
        </div>
      ) : (
        <div className="table-responsive">
          <table className="table table-vcenter card-table">
            <thead>
              <tr>
                <th>Name</th>
                <th>Estimate</th>
                <th className="text-end">Total / month</th>
                <th>Status</th>
                <th>Updated</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {filtered.map((i) => (
                <tr key={i.id}>
                  <td>
                    <div className="fw-semibold">{i.name}</div>
                    <div className="text-muted small">{i.mode === 'auto' ? 'Auto build' : 'Guided build'}</div>
                  </td>
                  <td className="small">{estimateName(i.estimateId)}</td>
                  <td className="text-end">{money(i.total)}</td>
                  <td>
                    <StatusBadge status={i.status} />
                  </td>
                  <td className="small">{shortDate(i.updatedAt)}</td>
                  <td className="text-end">
                    <div className="flex gap-2 justify-content-end">
                      <button
                        className="btn btn-sm btn-primary"
                        type="button"
                        disabled={busyId === i.id}
                        title="Open the build to review, copy or export it"
                        onClick={() => openBuild(i.id)}
                      >
                        {busyId === i.id ? 'Opening…' : 'Open'}
                      </button>
                      {confirmId === i.id ? (
                        <>
                          <button className="btn btn-sm btn-danger" type="button" onClick={() => remove(i.id)}>
                            Delete for good
                          </button>
                          <button className="btn btn-sm" type="button" onClick={() => setConfirmId('')}>
                            Keep
                          </button>
                        </>
                      ) : (
                        <button className="btn btn-sm btn-ghost-danger" type="button" onClick={() => setConfirmId(i.id)}>
                          Delete
                        </button>
                      )}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
