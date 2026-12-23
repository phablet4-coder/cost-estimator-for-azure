import { BookOpen, Calculator, Cpu, FileCode, FileInput, GitCompare, HelpCircle, Library, Network, Palette, Search } from 'lucide-react';
import type { ReactNode } from 'react';
import { ActiveView } from '../types';

interface SidebarProps {
  activeView: ActiveView;
  savedCount: number;
  buildCount: number;
  resourceCount: number;
  questionCount: number;
  appVersion: string;
  cacheText: string;
  onSelectView: (view: ActiveView) => void;
  onOpenTheme: () => void;
  onOpenSetup: () => void;
}

export function Sidebar({
  activeView,
  savedCount,
  buildCount,
  resourceCount,
  questionCount,
  appVersion,
  cacheText,
  onSelectView,
  onOpenTheme,
  onOpenSetup
}: SidebarProps) {
  const item = (view: ActiveView, icon: ReactNode, label: string, badge?: string | number) => (
    <li>
      <button
        type="button"
        className={`nav-link${activeView === view ? ' active' : ''}`}
        onClick={() => onSelectView(view)}
      >
        <span className="flex items-center gap-2">
          {icon} {label}
        </span>
        {badge !== undefined && badge !== '' && <span className="badge">{badge}</span>}
      </button>
    </li>
  );

  return (
    <aside className="navbar-vertical" aria-label="Main menu">
      <div className="navbar-brand">
        <span className="brand-mark">CE</span>
        <div>
          <div>Cost Estimator for Azure</div>
          <div className="text-muted" style={{ fontSize: 11 }}>
            Tauri + Retail Prices API
          </div>
        </div>
      </div>

      <div>
        <div className="nav-section-title">Estimate</div>
        <ul className="nav-pills">
          {item('import', <FileInput size={15} />, 'Import Design')}
          {item('estimate', <Calculator size={15} />, 'Estimate', resourceCount || '')}
          {item('diagram', <Network size={15} />, 'Network Diagram')}
          {item('bicep', <FileCode size={15} />, 'Bicep Builder')}
        </ul>
      </div>

      <div className="mt-2">
        <div className="nav-section-title">Tools</div>
        <ul className="nav-pills">{item('explorer', <Search size={15} />, 'Price Explorer')}</ul>
      </div>

      <div className="mt-2">
        <div className="nav-section-title">Library</div>
        <ul className="nav-pills">
          {item('library', <BookOpen size={15} />, 'Saved Estimates', savedCount)}
          {item('compare', <GitCompare size={15} />, 'Compare')}
          {item('bicepLibrary', <Library size={15} />, 'Bicep Library', buildCount)}
        </ul>
      </div>

      <div className="mt-2">
        <div className="nav-section-title">Customize</div>
        <ul className="nav-pills">
          <li>
            <button
              type="button"
              className={`nav-link${activeView === 'setup' ? ' active' : ''}`}
              onClick={onOpenSetup}
            >
              <span className="flex items-center gap-2">
                <Cpu size={15} /> AI Setup
              </span>
            </button>
          </li>
          <li>
            <button type="button" className="nav-link" onClick={onOpenTheme}>
              <span className="flex items-center gap-2">
                <Palette size={15} /> Theme &amp; Layout
              </span>
            </button>
          </li>
        </ul>
      </div>

      <div className="mt-2">
        <div className="nav-section-title">Support</div>
        <ul className="nav-pills">{item('help', <HelpCircle size={15} />, 'Help & Accuracy')}</ul>
      </div>

      <div className="sidebar-footer text-muted">
        <div>Version {appVersion}</div>
        <div>Cost Estimator for Azure</div>
        {questionCount > 0 && <div className="text-warning">{questionCount} open question(s)</div>}
        <div style={{ fontSize: 11 }}>{cacheText}</div>
      </div>
    </aside>
  );
}
