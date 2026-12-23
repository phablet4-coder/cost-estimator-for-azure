import { useCallback, useEffect, useRef, useState } from 'react';
import {
  appInfo,
  bicepList,
  clearPriceCache,
  deleteEstimate,
  errText,
  getCatalog,
  getEstimate,
  listEstimates,
  priceEstimate,
  saveEstimate,
  setConsentAsker
} from './lib/api';
import { newId, nowIso, shortDate } from './lib/format';
import {
  ActiveView,
  AppInfo,
  BicepBuildMeta,
  ConsentChoice,
  ConsentRequest,
  Estimate,
  EstimateSummary,
  KindDef,
  PricedEstimate
} from './types';
import { Sidebar } from './components/Sidebar';
import { ThemeOffcanvas } from './components/ThemeOffcanvas';
import { AiSetupCard } from './components/AiSetupCard';
import { ConsentDialog } from './components/ConsentDialog';
import { ImportPage } from './components/ImportPage';
import { EstimatePage } from './components/EstimatePage';
import { DiagramPage } from './components/DiagramPage';
import { PriceExplorerPage } from './components/PriceExplorerPage';
import { LibraryPage } from './components/LibraryPage';
import { HelpPage } from './components/HelpPage';
import { ComparePage } from './components/ComparePage';
import { BicepWizardPage } from './components/BicepWizardPage';
import { BicepLibraryPage } from './components/BicepLibraryPage';

const LS_DRAFT = 'azprice.draft';

function blankEstimate(): Estimate {
  const t = nowIso();
  return {
    id: newId('est'),
    name: 'New estimate',
    description: '',
    sourceDocument: '',
    createdAt: t,
    updatedAt: t,
    resources: [],
    questions: []
  };
}

function loadDraft(): { est: Estimate; dirty: boolean } {
  try {
    const raw = localStorage.getItem(LS_DRAFT);
    if (raw) return JSON.parse(raw) as { est: Estimate; dirty: boolean };
  } catch {}
  return { est: blankEstimate(), dirty: false };
}

const HEADERS: Record<ActiveView, { pre: string; title: string; desc: string }> = {
  import: {
    pre: 'Estimate · AI extraction',
    title: 'Import Design',
    desc: 'Turn an Azure design into a priced resource list.'
  },
  estimate: {
    pre: 'Estimate · Azure Retail Prices API',
    title: 'Estimate',
    desc: 'Every resource, every meter it bills, and the monthly total.'
  },
  diagram: {
    pre: 'Estimate · Network',
    title: 'Network Diagram',
    desc: 'Regions, VNets, subnets and connections from the estimate.'
  },
  bicep: {
    pre: 'Estimate · Azure Verified Modules',
    title: 'Bicep Builder',
    desc: 'Turn a saved estimate into a deployable Bicep file, checked by the compiler.'
  },
  bicepLibrary: {
    pre: 'Library · Saved on this PC',
    title: 'Bicep Library',
    desc: 'Open, export and delete saved Bicep builds.'
  },
  explorer: {
    pre: 'Tools · Retail Prices API',
    title: 'Price Explorer',
    desc: 'Look up raw price rows and exact meter names.'
  },
  library: {
    pre: 'Library · Saved on this PC',
    title: 'Saved Estimates',
    desc: 'Open, duplicate, import and delete estimates.'
  },
  compare: {
    pre: 'Library · Saved on this PC',
    title: 'Compare Estimates',
    desc: 'Two saved estimates side by side: what changed and what it costs.'
  },
  help: { pre: 'Support', title: 'Help & Accuracy', desc: 'How it works and what the numbers include.' },
  setup: { pre: 'Customize · AI provider', title: 'AI Setup', desc: 'Pick the AI that reads your designs.' }
};

export function App() {
  const [view, setView] = useState<ActiveView>('estimate');
  const [themeOpen, setThemeOpen] = useState(false);
  // The page AI Setup was opened from. It stays mounted (hidden) so pasted text and form entries survive.
  const [returnView, setReturnView] = useState<ActiveView>('estimate');
  const [catalog, setCatalog] = useState<KindDef[]>([]);
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [library, setLibrary] = useState<EstimateSummary[]>([]);
  const [builds, setBuilds] = useState<BicepBuildMeta[]>([]);

  const initial = useRef(loadDraft());
  const [estimate, setEstimate] = useState<Estimate>(initial.current.est);
  const [dirty, setDirty] = useState(initial.current.dirty);
  const [priced, setPriced] = useState<PricedEstimate | null>(null);
  const [pricing, setPricing] = useState(false);
  const [pricedAt, setPricedAt] = useState('');
  const [priceError, setPriceError] = useState('');
  const [notice, setNotice] = useState('');

  const [model, setModel] = useState('');
  const [aiBadge, setAiBadge] = useState({ cls: 'badge badge-yellow', text: 'AI: checking…' });
  const [consent, setConsent] = useState<{ req: ConsentRequest; resolve: (c: ConsentChoice) => void } | null>(null);

  // The consent dialog (decision 17): api.ts asks through this when Rust says consent is needed.
  useEffect(() => {
    setConsentAsker((req) => new Promise<ConsentChoice>((resolve) => setConsent({ req, resolve })));
    return () => setConsentAsker(null);
  }, []);

  const showAi = useCallback((label: string, m: string) => {
    setModel(m);
    setAiBadge(
      m ? { cls: 'badge badge-green', text: `AI: ${label} · ${m}` } : { cls: 'badge badge-yellow', text: 'AI: not set up' }
    );
  }, []);

  const refreshInfo = useCallback(async () => {
    try {
      setInfo(await appInfo());
    } catch {}
  }, []);
  const refreshLibrary = useCallback(async () => {
    try {
      setLibrary(await listEstimates());
    } catch (err) {
      setNotice(`Library: ${errText(err)}`);
    }
  }, []);

  const refreshBuilds = useCallback(async () => {
    try {
      setBuilds(await bicepList());
    } catch (err) {
      setNotice(`Bicep Library: ${errText(err)}`);
    }
  }, []);

  useEffect(() => {
    (async () => {
      try {
        setCatalog(await getCatalog());
        const i = await appInfo();
        setInfo(i);
        showAi(i.aiProviderLabel, i.aiModel);
      } catch (err) {
        setNotice(`Start-up: ${errText(err)}`);
      }
      await refreshLibrary();
      await refreshBuilds();
    })();
  }, [refreshLibrary, refreshBuilds, showAi]);

  // Keep a draft so nothing is lost if the window closes before saving.
  useEffect(() => {
    try {
      localStorage.setItem(LS_DRAFT, JSON.stringify({ est: estimate, dirty }));
    } catch {}
  }, [estimate, dirty]);

  const priceReqId = useRef(0);

  const runPrice = useCallback(
    async (est: Estimate, refresh: boolean) => {
      const reqId = ++priceReqId.current;
      setPricing(true);
      setPriceError('');
      try {
        const p = await priceEstimate(est, refresh);
        if (reqId !== priceReqId.current) return;
        setPriced(p);
        setPricedAt(shortDate(nowIso()));
        refreshInfo();
      } catch (err) {
        if (reqId !== priceReqId.current) return;
        setPriceError(errText(err));
      } finally {
        if (reqId === priceReqId.current) setPricing(false);
      }
    },
    [refreshInfo]
  );

  // Re-price shortly after every edit (from the cache, so it is quick).
  useEffect(() => {
    if (!estimate.resources.length) {
      setPriced(null);
      return;
    }
    const t = window.setTimeout(() => runPrice(estimate, false), 500);
    return () => window.clearTimeout(t);
  }, [estimate, runPrice]);

  const changeEstimate = (est: Estimate) => {
    setEstimate(est);
    setDirty(true);
  };

  const save = async () => {
    const est = { ...estimate, updatedAt: nowIso() };
    try {
      await saveEstimate(est, priced?.result.estimateId === est.id ? priced.result.totals.monthly : '');
      setEstimate(est);
      setDirty(false);
      setNotice(`Saved "${est.name}".`);
      refreshLibrary();
    } catch (err) {
      setNotice(`Save failed: ${errText(err)}`);
    }
  };

  const openEstimate = async (id: string) => {
    try {
      const est = await getEstimate(id);
      if (!est) return;
      setEstimate(est);
      setDirty(false);
      setPriced(null);
      setView('estimate');
    } catch (err) {
      setNotice(errText(err));
    }
  };

  const duplicateEstimate = async (id: string) => {
    try {
      const est = await getEstimate(id);
      if (!est) return;
      const t = nowIso();
      await saveEstimate({ ...est, id: newId('est'), name: `${est.name} (copy)`, createdAt: t, updatedAt: t }, '');
      refreshLibrary();
    } catch (err) {
      setNotice(`Duplicate failed: ${errText(err)}`);
    }
  };

  const importJson = async (est: Estimate) => {
    const t = nowIso();
    const copy: Estimate = {
      ...est,
      id: library.some((x) => x.id === est.id) || !est.id ? newId('est') : est.id,
      questions: est.questions || [],
      updatedAt: t,
      createdAt: est.createdAt || t
    };
    await saveEstimate(copy, '');
    refreshLibrary();
  };

  const startBlank = () => {
    if (dirty && estimate.resources.length && !window.confirm('Discard unsaved changes to the current estimate?'))
      return;
    setEstimate(blankEstimate());
    setDirty(false);
    setPriced(null);
    setView('estimate');
  };

  const openSetup = () => {
    if (view === 'setup') return;
    setReturnView(view);
    setView('setup');
  };
  const pageView = view === 'setup' ? returnView : view;

  const h = HEADERS[view];
  const openQuestions = estimate.questions.filter((q) => !q.answer.trim()).length;
  const cacheText = info ? `Price cache: ${info.cache.rows.toLocaleString()} rows` : '';

  return (
    <>
      <div className="page">
        <Sidebar
          activeView={view}
          savedCount={library.length}
          buildCount={builds.length}
          resourceCount={estimate.resources.length}
          questionCount={openQuestions}
          appVersion={info?.version || '0.1.0'}
          cacheText={cacheText}
          onSelectView={setView}
          onOpenTheme={() => setThemeOpen(true)}
          onOpenSetup={openSetup}
        />
        <div className="page-wrapper">
          <header className="page-header">
            <div>
              <div className="page-pretitle">{h.pre}</div>
              <h1 className="page-title">{h.title}</h1>
              <div className="text-muted">{h.desc}</div>
            </div>
            <div className="flex items-center gap-2 flex-wrap">
              {view !== 'library' && view !== 'compare' && view !== 'bicepLibrary' && view !== 'help' && view !== 'explorer' && view !== 'setup' && (
                <span className="badge badge-blue" title="Current estimate">
                  {estimate.name}
                  {dirty ? ' · unsaved' : ''}
                </span>
              )}
              <span className={aiBadge.cls}>{aiBadge.text}</span>
            </div>
          </header>
          <main className="page-body">
            {notice && (
              <div className="alert alert-info mb-0 flex items-center justify-between gap-2">
                <span>{notice}</span>
                <button className="btn btn-sm" type="button" onClick={() => setNotice('')}>
                  Dismiss
                </button>
              </div>
            )}
            {view === 'setup' && (
              <AiSetupCard onSaved={showAi} backLabel={HEADERS[returnView].title} onBack={() => setView(returnView)} />
            )}

            <div style={{ display: view === 'setup' ? 'none' : 'contents' }}>
              {pageView === 'import' && (
                <ImportPage
                  catalog={catalog}
                  selectedModel={model}
                  onImported={(est) => {
                    setEstimate(est);
                    setDirty(true);
                    setPriced(null);
                    setView('estimate');
                  }}
                  onStartBlank={startBlank}
                  onOpenSetup={openSetup}
                />
              )}
              {pageView === 'estimate' && (
                <EstimatePage
                  estimate={estimate}
                  priced={priced?.result.estimateId === estimate.id ? priced : null}
                  pricing={pricing}
                  pricedAt={pricedAt}
                  priceError={priceError}
                  catalog={catalog}
                  dirty={dirty}
                  onChange={changeEstimate}
                  onPrice={(refresh) => runPrice(estimate, refresh)}
                  onSave={save}
                  onSaveVariant={async (variant, monthly) => {
                    const t = nowIso();
                    const copy: Estimate = { ...variant, id: newId('est'), createdAt: t, updatedAt: t };
                    await saveEstimate(copy, monthly);
                    await refreshLibrary();
                    setNotice(`Saved alternative "${copy.name}" to the library. Open Compare to inspect side-by-side.`);
                  }}
                />
              )}
              {pageView === 'diagram' && (
                <DiagramPage
                  estimate={estimate}
                  priced={priced?.result.estimateId === estimate.id ? priced : null}
                  catalog={catalog}
                  onEdit={() => setView('estimate')}
                />
              )}
              {pageView === 'bicep' && (
                <BicepWizardPage estimates={library} currentEstimateId={estimate.id} onSaved={refreshBuilds} />
              )}
              {pageView === 'bicepLibrary' && (
                <BicepLibraryPage
                  items={builds}
                  estimates={library}
                  onChanged={refreshBuilds}
                  onNewBuild={() => setView('bicep')}
                />
              )}
              {pageView === 'explorer' && <PriceExplorerPage />}
              {pageView === 'library' && (
                <LibraryPage
                  items={library}
                  currentId={estimate.id}
                  onOpen={openEstimate}
                  onDelete={async (id) => {
                    await deleteEstimate(id);
                    refreshLibrary();
                  }}
                  onDuplicate={duplicateEstimate}
                  onImportJson={importJson}
                />
              )}
              {pageView === 'compare' && <ComparePage items={library} currentId={estimate.id} />}
              {pageView === 'help' && (
                <HelpPage
                  info={info}
                  onClearCache={async () => {
                    await clearPriceCache();
                    refreshInfo();
                  }}
                />
              )}
            </div>
          </main>
        </div>
      </div>
      <ThemeOffcanvas open={themeOpen} onClose={() => setThemeOpen(false)} />
      <ConsentDialog
        request={consent?.req ?? null}
        onAnswer={(choice) => {
          consent?.resolve(choice);
          setConsent(null);
        }}
      />
      <div id="printSheet" className="print-sheet" />
    </>
  );
}
