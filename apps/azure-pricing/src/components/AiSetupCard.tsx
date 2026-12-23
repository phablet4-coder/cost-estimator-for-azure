import { useEffect, useState } from 'react';
import {
  AI_SETUP_CHANGED,
  aiClearKey,
  aiGetSetup,
  aiKeyHint,
  aiResetConsent,
  aiSetKey,
  aiTest,
  errText,
  listModels,
  saveAiConfig
} from '../lib/api';
import { AiSetup, ProviderId } from '../types';

interface AiSetupCardProps {
  /** Called after Save with what the header badge should show. */
  onSaved: (providerLabel: string, model: string) => void;
  /** Title of the page AI Setup was opened from. */
  backLabel: string;
  onBack: () => void;
}

const LOCAL_HOSTS = ['localhost', '127.0.0.1', '[::1]'];

function looksLocal(url: string): boolean {
  try {
    return LOCAL_HOSTS.includes(new URL(url).hostname);
  } catch {
    return false;
  }
}

export function AiSetupCard({ onSaved, backLabel, onBack }: AiSetupCardProps) {
  const [setup, setSetup] = useState<AiSetup | null>(null);
  const [provider, setProvider] = useState<ProviderId>('anthropic');
  const [baseUrl, setBaseUrl] = useState('');
  const [model, setModel] = useState('');
  const [models, setModels] = useState<string[]>([]);
  const [keyInput, setKeyInput] = useState('');
  const [busy, setBusy] = useState('');
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);

  const load = async () => {
    try {
      const s = await aiGetSetup();
      setSetup(s);
      return s;
    } catch (err) {
      setMsg({ ok: false, text: errText(err) });
      return null;
    }
  };

  useEffect(() => {
    load().then((s) => {
      if (!s) return;
      setProvider(s.provider);
      setBaseUrl(s.baseUrl);
      setModel(s.model);
    });
    const reload = () => void load();
    window.addEventListener(AI_SETUP_CHANGED, reload);
    return () => window.removeEventListener(AI_SETUP_CHANGED, reload);
  }, []);

  const info = setup?.providers.find((p) => p.id === provider);
  const isCompatible = provider === 'openai-compatible';
  const cloud = !isCompatible || !looksLocal(baseUrl);

  // A compatible provider's key belongs to one server, so the hint follows the address field.
  const [serverHint, setServerHint] = useState('');
  useEffect(() => {
    if (!isCompatible) return;
    let current = true;
    aiKeyHint(provider, baseUrl)
      .then((h) => current && setServerHint(h))
      .catch(() => current && setServerHint(''));
    return () => {
      current = false;
    };
  }, [provider, baseUrl, isCompatible, setup]);
  const keyHint = isCompatible ? serverHint : info?.keyHint;

  const run = async (label: string, f: () => Promise<void>) => {
    setBusy(label);
    setMsg(null);
    try {
      await f();
    } catch (err) {
      setMsg({ ok: false, text: errText(err) });
    } finally {
      setBusy('');
    }
  };

  const changeProvider = (p: ProviderId) => {
    setProvider(p);
    setModels([]);
    setModel(setup?.providers.find((x) => x.id === p)?.defaultModel ?? '');
    setKeyInput('');
    setMsg(null);
  };

  const save = () =>
    run('Saving…', async () => {
      await saveAiConfig(provider, baseUrl, model);
      await load();
      onSaved(info?.label ?? provider, model);
      setMsg({ ok: true, text: 'Saved.' });
    });

  return (
    <div className="card">
      <div className="card-header">
        <h2 className="card-title">AI Setup</h2>
        <button className="btn btn-sm" type="button" onClick={onBack}>
          Back to {backLabel}
        </button>
      </div>
      <div className="card-body d-flex flex-column gap-3">
        <div className="text-muted">
          The AI only reads a design to list its resources. Prices, totals and Bicep files are always worked out on this
          PC. Use your own API key; it is stored in Windows Credential Manager, never in a file.
        </div>

        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(320px, 1fr))', gap: 16 }}>
          <div>
            <label className="form-label" htmlFor="aiProvider">
              Provider
            </label>
            <select
              id="aiProvider"
              className="form-select"
              style={{ width: '100%' }}
              value={provider}
              onChange={(e) => changeProvider(e.target.value as ProviderId)}
            >
              {(setup?.providers ?? []).map((p) => (
                <option key={p.id} value={p.id}>
                  {p.label}
                </option>
              ))}
            </select>
          </div>
          {isCompatible && (
            <div>
              <label className="form-label" htmlFor="aiBaseUrl">
                Server address
              </label>
              <input id="aiBaseUrl" className="form-control" value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} />
              <div className="form-hint">LM Studio: http://127.0.0.1:1234/v1 · Ollama: http://127.0.0.1:11434/v1</div>
            </div>
          )}
        </div>

        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(320px, 1fr))', gap: 16 }}>
          <div>
            <label className="form-label" htmlFor="aiKey">
              API key{info && !info.needsKey ? ' (optional)' : ''}
            </label>
            <div className="flex gap-2">
              <input
                id="aiKey"
                className="form-control"
                style={{ flex: 1, minWidth: 0 }}
                type="password"
                autoComplete="off"
                placeholder={keyHint ? `Saved: ••••${keyHint}` : 'Paste your key'}
                value={keyInput}
                onChange={(e) => setKeyInput(e.target.value)}
              />
              <button
                className="btn"
                type="button"
                disabled={!keyInput.trim() || !!busy}
                onClick={() =>
                  run('Saving key…', async () => {
                    await aiSetKey(provider, baseUrl, keyInput);
                    setKeyInput('');
                    await load();
                    setMsg({ ok: true, text: 'Key saved in Windows Credential Manager.' });
                  })
                }
              >
                Save key
              </button>
              {keyHint && (
                <button
                  className="btn btn-ghost-danger"
                  type="button"
                  disabled={!!busy}
                  onClick={() =>
                    run('Removing key…', async () => {
                      await aiClearKey(provider, baseUrl);
                      await load();
                      setMsg({ ok: true, text: 'Key removed.' });
                    })
                  }
                >
                  Remove
                </button>
              )}
            </div>
            <div className="form-hint">
              {keyHint
                ? `A key ending in ${keyHint} is saved.`
                : `No key saved for this ${isCompatible ? 'server address' : 'provider'}.`}
            </div>
          </div>
          <div>
            <label className="form-label" htmlFor="aiModel">
              Model
            </label>
            <div className="flex gap-2">
              <input
                id="aiModel"
                className="form-control"
                style={{ flex: 1, minWidth: 0 }}
                list="aiModelList"
                placeholder="Pick from the list or type a model name"
                value={model}
                onChange={(e) => setModel(e.target.value)}
              />
              <datalist id="aiModelList">
                {models.map((m) => (
                  <option key={m} value={m} />
                ))}
              </datalist>
              <button
                className="btn"
                type="button"
                disabled={!!busy}
                onClick={() =>
                  run('Loading models…', async () => {
                    const found = await listModels(provider, baseUrl);
                    setModels(found);
                    if (!model && found.length) setModel(found[0]);
                    setMsg({ ok: true, text: `${found.length} model(s) found.` });
                  })
                }
              >
                List models
              </button>
            </div>
          </div>
        </div>

        <div className={`alert ${cloud ? 'alert-warning' : 'alert-info'} mb-0`}>
          {cloud
            ? `Cloud provider: before a design is sent to ${info?.label ?? 'it'}, the app asks you first.`
            : 'Local server: designs stay on this PC, so the app does not ask before sending.'}
        </div>

        <div className="flex gap-2 flex-wrap items-center">
          <button className="btn btn-primary" type="button" disabled={!!busy || !model.trim()} onClick={save}>
            Save
          </button>
          <button
            className="btn"
            type="button"
            disabled={!!busy || !model.trim()}
            title="Saves, then sends a one-word prompt with no design data"
            onClick={() =>
              run('Testing…', async () => {
                await saveAiConfig(provider, baseUrl, model);
                onSaved(info?.label ?? provider, model);
                const reply = await aiTest();
                setMsg({ ok: true, text: `Connected. ${info?.label} replied: ${reply}` });
              })
            }
          >
            Test connection
          </button>
          {busy && <span className="text-muted small">{busy}</span>}
        </div>
        {msg && <div className={`alert ${msg.ok ? 'alert-success' : 'alert-danger'} mb-0`}>{msg.text}</div>}

        <div>
          <div className="fw-semibold mb-1">Remembered answers</div>
          {setup && Object.keys(setup.consent).length ? (
            <table className="table table-sm mb-0">
              <tbody>
                {Object.entries(setup.consent).map(([id, choice]) => (
                  <tr key={id}>
                    <td>{setup.providers.find((p) => p.id === id)?.label ?? id}</td>
                    <td>
                      <span className={choice === 'always' ? 'badge badge-green' : 'badge badge-red'}>
                        {choice === 'always' ? 'Always allow' : 'Never'}
                      </span>
                    </td>
                    <td className="text-end">
                      <button
                        className="btn btn-sm"
                        type="button"
                        onClick={() =>
                          run('Resetting…', async () => {
                            await aiResetConsent(id as ProviderId);
                            await load();
                          })
                        }
                      >
                        Reset
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          ) : (
            <div className="text-muted small">None. The app asks each time before sending a design to a cloud provider.</div>
          )}
        </div>
      </div>
    </div>
  );
}
