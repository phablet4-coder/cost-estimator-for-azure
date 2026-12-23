import { useEffect, useRef, useState } from 'react';
import { errText, openExternal, prereqInstall, prereqStatus } from '../lib/api';
import { Prereq } from '../types';

interface PrerequisitesCardProps {
  /** Bicep Builder banner: show only Bicep, and only when it is missing. */
  bicepBanner?: boolean;
}

export function PrerequisitesCard({ bicepBanner = false }: PrerequisitesCardProps) {
  const [items, setItems] = useState<Prereq[] | null>(null);
  const [confirm, setConfirm] = useState<Prereq[]>([]);
  const [running, setRunning] = useState('');
  const [log, setLog] = useState<string[]>([]);
  const [result, setResult] = useState<{ ok: boolean; text: string } | null>(null);
  const logRef = useRef<HTMLPreElement>(null);

  const refresh = async () => {
    try {
      setItems(await prereqStatus());
    } catch (err) {
      setResult({ ok: false, text: errText(err) });
    }
  };

  useEffect(() => {
    refresh();
  }, []);

  useEffect(() => {
    logRef.current?.scrollTo(0, logRef.current.scrollHeight);
  }, [log]);

  const shown = (items ?? []).filter((p) => !bicepBanner || p.id === 'bicep');
  if (bicepBanner && (!items || shown.every((p) => p.found)) && !running && !result) return null;

  const missingRequired = (items ?? []).filter((p) => p.required && !p.found);

  const install = async (list: Prereq[]) => {
    setConfirm([]);
    setLog([]);
    setResult(null);
    for (const p of list) {
      setRunning(p.name);
      setLog((l) => [...l, `> winget install --id ${p.wingetId} --exact`]);
      try {
        const r = await prereqInstall(p.id, (line) => setLog((l) => [...l, line]));
        setItems(r.status);
        setResult({ ok: r.ok, text: r.message });
        if (!r.ok) break; // never retry or carry on silently
      } catch (err) {
        setResult({ ok: false, text: errText(err) });
        break;
      }
    }
    setRunning('');
  };

  return (
    <div className={`card${bicepBanner ? ' mb-3 border-warning' : ''}`}>
      <div className="card-header">
        <h3 className="card-title">{bicepBanner ? 'Bicep CLI is not installed' : 'Prerequisites'}</h3>
        <div className="flex gap-2">
          {!bicepBanner && missingRequired.length > 0 && (
            <button className="btn btn-sm btn-primary" type="button" disabled={!!running} onClick={() => setConfirm(missingRequired)}>
              Install all required
            </button>
          )}
          <button className="btn btn-sm" type="button" disabled={!!running} onClick={refresh}>
            Check again
          </button>
        </div>
      </div>
      {bicepBanner && (
        <div className="card-body pb-0 text-muted">
          Without it, builds stay Draft: the compiler never checks them. Install it here, then check the build again.
        </div>
      )}
      {!items ? (
        <div className="card-body text-muted">Checking…</div>
      ) : (
        <div className="table-responsive">
          <table className="table table-vcenter card-table">
            <thead>
              <tr>
                <th>Tool</th>
                <th>Status</th>
                <th>Needed for</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {shown.map((p) => (
                <tr key={p.id}>
                  <td>
                    <div className="fw-semibold">{p.name}</div>
                    <div className="text-muted small">{p.required ? 'Required' : 'Optional'}</div>
                  </td>
                  <td>
                    {p.found ? (
                      <span className="badge badge-green">Found{p.version ? ` ${p.version}` : ''}</span>
                    ) : (
                      <span className={p.required ? 'badge badge-red' : 'badge badge-yellow'}>Missing</span>
                    )}
                    <div className="text-muted small" style={{ wordBreak: 'break-all' }}>
                      {p.detail}
                    </div>
                  </td>
                  <td className="small">{p.neededFor}</td>
                  <td className="text-end">
                    {!p.found && (
                      <button className="btn btn-sm btn-primary" type="button" disabled={!!running} onClick={() => setConfirm([p])}>
                        Install
                      </button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      {confirm.length > 0 && (
        <div className="card-body">
          <div className="alert alert-info mb-0">
            <div className="fw-semibold mb-2">Install with winget?</div>
            {confirm.map((p) => (
              <div key={p.id} className="mb-2">
                <strong>{p.name}</strong> ({p.wingetId}) by {p.publisher}
                {p.checkedVersion ? `, latest version (${p.checkedVersion} when checked)` : ', latest version'}. Licence:{' '}
                <button className="btn btn-link p-0 align-baseline" type="button" onClick={() => openExternal(p.licenceUrl)}>
                  {p.licence}
                </button>
                {p.id === 'azure-cli' && <div className="small">Installs for all users: Windows will ask for admin rights.</div>}
              </div>
            ))}
            <div className="small mb-2">
              Confirming accepts the package licence and the winget source agreement on your behalf.
            </div>
            <div className="flex gap-2">
              <button className="btn btn-sm btn-primary" type="button" onClick={() => install(confirm)}>
                Accept and install
              </button>
              <button className="btn btn-sm" type="button" onClick={() => setConfirm([])}>
                Cancel
              </button>
            </div>
          </div>
        </div>
      )}

      {(running || log.length > 0 || result) && (
        <div className="card-body">
          {running && <div className="mb-2">Installing {running}…</div>}
          {log.length > 0 && (
            <pre ref={logRef} style={{ maxHeight: 220, overflow: 'auto', fontSize: 12, whiteSpace: 'pre-wrap' }}>
              {log.join('\n')}
            </pre>
          )}
          {result && <div className={`alert ${result.ok ? 'alert-success' : 'alert-danger'} mb-0`}>{result.text}</div>}
        </div>
      )}
    </div>
  );
}
