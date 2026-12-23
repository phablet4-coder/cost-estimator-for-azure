import { useState } from 'react';
import { money, shortDate } from '../lib/format';
import { Estimate, EstimateSummary } from '../types';

interface LibraryPageProps {
  items: EstimateSummary[];
  currentId: string;
  onOpen: (id: string) => void;
  onDelete: (id: string) => void;
  onDuplicate: (id: string) => void;
  onImportJson: (est: Estimate) => void;
}

export function LibraryPage({ items, currentId, onOpen, onDelete, onDuplicate, onImportJson }: LibraryPageProps) {
  const [search, setSearch] = useState('');
  const [confirmId, setConfirmId] = useState('');
  const [msg, setMsg] = useState('');
  const q = search.trim().toLowerCase();
  const filtered = items.filter((i) => !q || `${i.name} ${i.description}`.toLowerCase().includes(q));

  const importFile = async (file: File | undefined) => {
    if (!file) return;
    try {
      const est = JSON.parse(await file.text()) as Estimate;
      if (!est || typeof est.name !== 'string' || !Array.isArray(est.resources))
        throw new Error('Not an estimate file');
      onImportJson(est);
      setMsg(`Imported ${est.name}.`);
    } catch (err) {
      setMsg(`Could not import: ${err instanceof Error ? err.message : String(err)}`);
    }
  };

  return (
    <div className="card">
      <div className="card-header">
        <h2 className="card-title">Saved estimates</h2>
        <div className="flex gap-2">
          <input
            className="form-control form-control-sm"
            style={{ width: 220 }}
            placeholder="Search"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
          <label className="btn btn-sm">
            Import JSON…
            <input type="file" accept=".json" hidden onChange={(e) => importFile(e.target.files?.[0])} />
          </label>
        </div>
      </div>
      {msg && <div className="card-body py-2 text-muted small">{msg}</div>}
      {!filtered.length ? (
        <div className="card-body text-muted">
          {items.length ? 'Nothing matches.' : 'No saved estimates yet. Save one from the Estimate page.'}
        </div>
      ) : (
        <div className="table-responsive">
          <table className="table table-vcenter card-table">
            <thead>
              <tr>
                <th>Name</th>
                <th className="text-end">Resources</th>
                <th className="text-end">Last total / month</th>
                <th>Updated</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {filtered.map((i) => (
                <tr key={i.id}>
                  <td>
                    <div className="fw-semibold">
                      {i.name} {i.id === currentId && <span className="badge badge-blue ms-1">open</span>}
                    </div>
                    <div className="text-muted small">{i.description}</div>
                  </td>
                  <td className="text-end">{i.resourceCount}</td>
                  <td className="text-end">{i.lastTotal ? money(i.lastTotal) : '—'}</td>
                  <td className="small">{shortDate(i.updatedAt)}</td>
                  <td className="text-end">
                    <div className="flex gap-2 justify-end">
                      <button className="btn btn-sm btn-primary" type="button" onClick={() => onOpen(i.id)}>
                        Open
                      </button>
                      <button className="btn btn-sm" type="button" onClick={() => onDuplicate(i.id)}>
                        Duplicate
                      </button>
                      {confirmId === i.id ? (
                        <>
                          <button
                            className="btn btn-sm btn-danger"
                            type="button"
                            onClick={() => {
                              onDelete(i.id);
                              setConfirmId('');
                            }}
                          >
                            Delete for good
                          </button>
                          <button className="btn btn-sm" type="button" onClick={() => setConfirmId('')}>
                            Keep
                          </button>
                        </>
                      ) : (
                        <button
                          className="btn btn-sm btn-ghost-danger"
                          type="button"
                          onClick={() => setConfirmId(i.id)}
                        >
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
