import { useEffect, useState } from 'react';
import { MenuPrefs } from '../types';

const LS_UI = 'azprice.ui';
// Approved primary colours only.
const PRIMARY_COLORS = [
  { id: 'blue', hex: '#066fd1' },
  { id: 'indigo', hex: '#4263eb' },
  { id: 'purple', hex: '#ae3ec9' },
  { id: 'pink', hex: '#d6336c' },
  { id: 'red', hex: '#d63939' },
  { id: 'inverted', hex: '#374151' }
];

function getStored(key: string, fallback: string): string {
  try {
    return localStorage.getItem(`tabler-${key}`) || fallback;
  } catch {
    return fallback;
  }
}

function setTablerAttr(key: string, val: string, defaultVal: string): void {
  try {
    localStorage.setItem(`tabler-${key}`, val);
  } catch {}
  let applied = val;
  if (key === 'theme' && val === 'auto') {
    applied = window.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
  }
  if (applied !== defaultVal) {
    document.documentElement.setAttribute(`data-bs-${key}`, applied);
  } else {
    document.documentElement.removeAttribute(`data-bs-${key}`);
  }
}

function loadMenuPrefs(): MenuPrefs {
  try {
    const raw = localStorage.getItem(LS_UI);
    return raw ? (JSON.parse(raw) as MenuPrefs) : { menuLayout: 'left', menuStyle: 'default' };
  } catch {
    return { menuLayout: 'left', menuStyle: 'default' };
  }
}

function applyMenuPrefs(prefs: MenuPrefs): void {
  document.documentElement.setAttribute('data-wb-menu-layout', prefs.menuLayout || 'left');
  document.documentElement.setAttribute('data-wb-menu-style', prefs.menuStyle || 'default');
  try {
    localStorage.setItem(LS_UI, JSON.stringify(prefs));
  } catch {}
}

interface ThemeOffcanvasProps {
  open: boolean;
  onClose: () => void;
}

export function ThemeOffcanvas({ open, onClose }: ThemeOffcanvasProps) {
  const [mode, setMode] = useState(() => getStored('theme', 'dark'));
  const [base, setBase] = useState(() => getStored('theme-base', 'neutral'));
  const [font, setFont] = useState(() => getStored('theme-font', 'sans-serif'));
  const [radius, setRadius] = useState(() => getStored('theme-radius', '1'));
  const [primary, setPrimary] = useState(() => getStored('theme-primary', 'blue'));
  const [menuPrefs, setMenuPrefs] = useState<MenuPrefs>(() => loadMenuPrefs());

  useEffect(() => {
    applyMenuPrefs(menuPrefs);
  }, [menuPrefs]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  const handleReset = () => {
    setMode('dark');
    setBase('neutral');
    setFont('sans-serif');
    setRadius('1');
    setPrimary('blue');
    setTablerAttr('theme', 'dark', 'auto');
    setTablerAttr('theme-base', 'neutral', 'neutral');
    setTablerAttr('theme-font', 'sans-serif', 'sans-serif');
    setTablerAttr('theme-radius', '1', '1');
    setTablerAttr('theme-primary', 'blue', 'blue');
    setMenuPrefs({ menuLayout: 'left', menuStyle: 'default' });
  };

  return (
    <div
      className={`offcanvas offcanvas-end${open ? ' show' : ''}`}
      tabIndex={-1}
      style={{ visibility: open ? 'visible' : undefined }}
      aria-modal={open ? 'true' : undefined}
      role={open ? 'dialog' : undefined}
    >
      <div className="offcanvas-header">
        <h2 className="offcanvas-title">Appearance &amp; Theme</h2>
        <button type="button" className="btn-close" aria-label="Close" onClick={onClose} />
      </div>
      <div className="offcanvas-body d-flex flex-column gap-3">
        <div>
          <label className="form-label" htmlFor="themeModeSelect">
            Color Mode
          </label>
          <select
            className="form-select"
            id="themeModeSelect"
            value={mode}
            onChange={(e) => {
              setMode(e.target.value);
              setTablerAttr('theme', e.target.value, 'auto');
            }}
          >
            <option value="dark">Dark</option>
            <option value="light">Light</option>
            <option value="auto">Auto (System)</option>
          </select>
        </div>

        <div>
          <div className="form-label">Primary Color</div>
          <div className="d-flex flex-wrap gap-2">
            {PRIMARY_COLORS.map((c) => (
              <button
                key={c.id}
                type="button"
                className={`theme-swatch${c.id === primary ? ' active' : ''}`}
                style={{ backgroundColor: c.hex }}
                title={c.id}
                aria-label={`Primary color ${c.id}`}
                onClick={() => {
                  setPrimary(c.id);
                  setTablerAttr('theme-primary', c.id, 'blue');
                }}
              />
            ))}
          </div>
        </div>

        <div>
          <label className="form-label" htmlFor="themeBaseSelect">
            Gray / Base Palette
          </label>
          <select
            className="form-select"
            id="themeBaseSelect"
            value={base}
            onChange={(e) => {
              setBase(e.target.value);
              setTablerAttr('theme-base', e.target.value, 'neutral');
            }}
          >
            <option value="neutral">Neutral</option>
            <option value="slate">Slate</option>
            <option value="gray">Gray</option>
            <option value="zinc">Zinc</option>
            <option value="stone">Stone</option>
            <option value="mist">Mist</option>
          </select>
        </div>

        <div>
          <label className="form-label" htmlFor="themeFontSelect">
            Font Family
          </label>
          <select
            className="form-select"
            id="themeFontSelect"
            value={font}
            onChange={(e) => {
              setFont(e.target.value);
              setTablerAttr('theme-font', e.target.value, 'sans-serif');
            }}
          >
            <option value="sans-serif">Sans-serif (Default)</option>
            <option value="ibm-plex">IBM Plex Sans (Bundled)</option>
            <option value="segoe">Segoe UI (Windows Native)</option>
            <option value="frutiger">Frutiger (Humanist / Segoe fallback)</option>
            <option value="calibri">Calibri</option>
            <option value="serif">Serif</option>
            <option value="monospace">Monospace</option>
            <option value="jetbrains-mono">JetBrains Mono (Bundled)</option>
            <option value="cascadia">Cascadia Code / Consolas</option>
            <option value="comic">Comic</option>
          </select>
        </div>

        <div>
          <label className="form-label" htmlFor="themeRadiusSelect">
            Corner Radius
          </label>
          <select
            className="form-select"
            id="themeRadiusSelect"
            value={radius}
            onChange={(e) => {
              setRadius(e.target.value);
              setTablerAttr('theme-radius', e.target.value, '1');
            }}
          >
            <option value="0">0 — Sharp</option>
            <option value="0.5">0.5 — Subtle</option>
            <option value="1">1 — Default</option>
            <option value="1.5">1.5 — Rounded</option>
            <option value="2">2 — Pill</option>
          </select>
        </div>

        <div>
          <label className="form-label" htmlFor="themeMenuLayoutSelect">
            Menu Layout
          </label>
          <select
            className="form-select"
            id="themeMenuLayoutSelect"
            value={menuPrefs.menuLayout}
            onChange={(e) => setMenuPrefs({ ...menuPrefs, menuLayout: e.target.value as MenuPrefs['menuLayout'] })}
          >
            <option value="left">Left Sidebar (Default)</option>
            <option value="right">Right Sidebar</option>
            <option value="compact">Compact Sidebar</option>
            <option value="top">Top Horizontal Menu</option>
          </select>
        </div>

        <div>
          <label className="form-label" htmlFor="themeMenuStyleSelect">
            Menu Style
          </label>
          <select
            className="form-select"
            id="themeMenuStyleSelect"
            value={menuPrefs.menuStyle}
            onChange={(e) => setMenuPrefs({ ...menuPrefs, menuStyle: e.target.value as MenuPrefs['menuStyle'] })}
          >
            <option value="default">Surface (Matches Theme)</option>
            <option value="dark">Always Dark</option>
            <option value="accent">Primary Tinted</option>
          </select>
        </div>

        <div className="mt-2">
          <button className="btn w-100" type="button" onClick={handleReset}>
            Reset to Defaults
          </button>
        </div>
      </div>
    </div>
  );
}
