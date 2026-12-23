import { useMemo, useRef, useState } from 'react';
import { diagramToMermaid, layoutDiagram, DNode } from '../lib/diagram';
import { downloadText, money, slugify } from '../lib/format';
import { regionName } from '../data/regions';
import { Estimate, KindDef, PricedEstimate } from '../types';

interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Clips a line segment from center(a) to center(b) so it stops at the perimeter of box b. */
function clipToRect(ax: number, ay: number, b: Rect): { x: number; y: number } {
  const bx = b.x + b.w / 2;
  const by = b.y + b.h / 2;
  const dx = bx - ax;
  const dy = by - ay;
  if (Math.abs(dx) < 0.001 && Math.abs(dy) < 0.001) return { x: bx, y: by };
  const hw = b.w / 2 + 2;
  const hh = b.h / 2 + 2;
  const t = Math.min(
    Math.abs(dx) > 0.001 ? hw / Math.abs(dx) : Infinity,
    Math.abs(dy) > 0.001 ? hh / Math.abs(dy) : Infinity
  );
  return { x: bx - dx * Math.min(1, t), y: by - dy * Math.min(1, t) };
}

const STANDALONE_SVG_CSS = `
  .dg-box { fill: #f8fafc; stroke: #cbd5e1; stroke-width: 1.2; }
  .dg-region { fill: #f1f5f9; stroke: #94a3b8; }
  .dg-vnet { fill: #eff6ff; stroke: #3b82f6; stroke-dasharray: 5 3; }
  .dg-subnet { fill: #ffffff; stroke: #93c5fd; }
  .dg-paas { fill: #faf5ff; stroke: #c084fc; }
  .dg-box-label { font-size: 12px; font-weight: 600; fill: #0f172a; }
  .dg-node-label { font-size: 12px; font-weight: 600; fill: #111827; }
  .dg-node-sub { font-size: 10.5px; fill: #475569; }
  .dg-edge { stroke: #475569; stroke-width: 1.5; fill: none; color: #475569; }
  .dg-edge-dashed { stroke: #2563eb; stroke-dasharray: 5 4; }
`;

interface DiagramPageProps {
  estimate: Estimate;
  priced: PricedEstimate | null;
  catalog: KindDef[];
  onEdit: () => void;
}

// One hue per category, with text that stays readable on both themes.
const CATEGORY_STYLE: Record<string, { fill: string; stroke: string }> = {
  Compute: { fill: 'rgba(6,111,209,0.16)', stroke: '#066fd1' },
  Networking: { fill: 'rgba(66,99,235,0.14)', stroke: '#4263eb' },
  Storage: { fill: 'rgba(174,62,201,0.14)', stroke: '#ae3ec9' },
  Data: { fill: 'rgba(214,51,108,0.14)', stroke: '#d6336c' },
  Security: { fill: 'rgba(214,57,57,0.14)', stroke: '#d63939' },
  Monitoring: { fill: 'rgba(55,65,81,0.22)', stroke: '#6b7280' },
  Other: { fill: 'rgba(55,65,81,0.16)', stroke: '#6b7280' }
};

export function DiagramPage({ estimate, priced, catalog, onEdit }: DiagramPageProps) {
  const environments = useMemo(
    () => Array.from(new Set(estimate.resources.map((r) => r.environment).filter(Boolean))),
    [estimate.resources]
  );
  const [env, setEnv] = useState('');
  const [zoom, setZoom] = useState(1);
  const [hover, setHover] = useState<DNode | null>(null);
  const svgRef = useRef<SVGSVGElement>(null);
  const activeEnv = env === '__all__' ? '__all__' : env || environments[0] || '';
  const resources =
    activeEnv === '__all__' || !activeEnv
      ? estimate.resources
      : estimate.resources.filter((r) => r.environment === activeEnv);
  const layout = useMemo(() => layoutDiagram(resources, catalog), [resources, catalog]);
  const rects = new Map<string, Rect>();
  for (const n of layout.nodes) rects.set(n.id, { x: n.x, y: n.y, w: n.w, h: n.h });
  for (const b of layout.boxes) rects.set(b.id, { x: b.x, y: b.y, w: b.w, h: 28 });
  const cost = (id: string) => priced?.result.totals.byResource[id];

  const buildStandaloneSvg = (): string | null => {
    if (!svgRef.current) return null;
    const clone = svgRef.current.cloneNode(true) as SVGSVGElement;
    clone.setAttribute('xmlns', 'http://www.w3.org/2000/svg');
    clone.setAttribute('width', String(layout.width));
    clone.setAttribute('height', String(layout.height));
    clone.setAttribute('style', 'background:#ffffff;font-family:Segoe UI,Arial,sans-serif');
    const styleEl = document.createElementNS('http://www.w3.org/2000/svg', 'style');
    styleEl.textContent = STANDALONE_SVG_CSS;
    clone.insertBefore(styleEl, clone.firstChild);
    clone.querySelectorAll('[data-text]').forEach((el) => el.setAttribute('fill', '#111827'));
    return clone.outerHTML;
  };

  const exportSvg = () => {
    const svg = buildStandaloneSvg();
    if (!svg) return;
    downloadText(
      `${slugify(estimate.name)}-${slugify(activeEnv === '__all__' ? 'all' : activeEnv || 'all')}-network.svg`,
      svg,
      'image/svg+xml'
    );
  };

  const exportPng = () => {
    const svg = buildStandaloneSvg();
    if (!svg) return;
    const img = new Image();
    const url = URL.createObjectURL(new Blob([svg], { type: 'image/svg+xml;charset=utf-8' }));
    img.onload = () => {
      const scale = 2;
      const canvas = document.createElement('canvas');
      canvas.width = layout.width * scale;
      canvas.height = layout.height * scale;
      const ctx = canvas.getContext('2d');
      if (ctx) {
        ctx.fillStyle = '#ffffff';
        ctx.fillRect(0, 0, canvas.width, canvas.height);
        ctx.scale(scale, scale);
        ctx.drawImage(img, 0, 0);
        const a = document.createElement('a');
        a.href = canvas.toDataURL('image/png');
        a.download = `${slugify(estimate.name)}-${slugify(activeEnv === '__all__' ? 'all' : activeEnv || 'all')}-network.png`;
        a.click();
      }
      URL.revokeObjectURL(url);
    };
    img.onerror = () => URL.revokeObjectURL(url);
    img.src = url;
  };

  const exportMermaid = () => {
    downloadText(
      `${slugify(estimate.name)}-${slugify(activeEnv === '__all__' ? 'all' : activeEnv || 'all')}-network.mmd`,
      diagramToMermaid(layout),
      'text/plain;charset=utf-8'
    );
  };

  if (!estimate.resources.length) {
    return (
      <div className="card">
        <div className="card-body text-muted">Import a design or add resources to see the network diagram.</div>
      </div>
    );
  }

  return (
    <div className="card">
      <div className="card-header">
        <div className="flex gap-2 items-center flex-wrap">
          <select
            className="form-select form-select-sm"
            style={{ width: 'auto' }}
            value={activeEnv}
            onChange={(e) => setEnv(e.target.value)}
          >
            {environments.length > 1 && <option value="__all__">All environments</option>}
            {environments.map((e) => (
              <option key={e} value={e}>
                {e}
              </option>
            ))}
          </select>
          <span className="text-muted small">
            Drawn from the estimate's VNet, subnet and "connects to" settings. Dashed lines are VNet peerings.
          </span>
        </div>
        <div className="flex gap-2 items-center flex-wrap">
          <div className="btn-group btn-group-sm" role="group" aria-label="Zoom">
            <button className="btn btn-sm" type="button" onClick={() => setZoom((z) => Math.max(0.5, +(z - 0.15).toFixed(2)))}>
              −
            </button>
            <button className="btn btn-sm" type="button" onClick={() => setZoom(1)}>
              {Math.round(zoom * 100)}%
            </button>
            <button className="btn btn-sm" type="button" onClick={() => setZoom((z) => Math.min(2, +(z + 0.15).toFixed(2)))}>
              +
            </button>
          </div>
          <button className="btn btn-sm" type="button" onClick={onEdit}>
            Edit placement
          </button>
          <button className="btn btn-sm" type="button" onClick={exportMermaid}>
            Mermaid
          </button>
          <button className="btn btn-sm" type="button" onClick={exportPng}>
            PNG
          </button>
          <button className="btn btn-sm btn-primary" type="button" onClick={exportSvg}>
            Export SVG
          </button>
        </div>
      </div>
      <div className="card-body diagram-wrap">
        <svg
          ref={svgRef}
          width={Math.round(layout.width * zoom)}
          height={Math.round(layout.height * zoom)}
          viewBox={`0 0 ${layout.width} ${layout.height}`}
          role="img"
          aria-label="Network diagram"
        >
          <defs>
            <marker
              id="arrow"
              viewBox="0 0 10 10"
              refX="9"
              refY="5"
              markerWidth="7"
              markerHeight="7"
              orient="auto-start-reverse"
            >
              <path d="M 0 0 L 10 5 L 0 10 z" fill="currentColor" />
            </marker>
          </defs>
          {layout.boxes.map((b) => (
            <g key={b.id}>
              <rect x={b.x} y={b.y} width={b.w} height={b.h} rx={8} className={`dg-box dg-${b.type}`} />
              <text x={b.x + 10} y={b.y + 18} className="dg-box-label" data-text>
                {b.type === 'region' ? regionName(b.label) : b.label}
                {b.sub ? `  ${b.sub}` : ''}
              </text>
            </g>
          ))}
          {layout.edges.map((e, i) => {
            const ra = rects.get(e.from);
            const rb = rects.get(e.to);
            if (!ra || !rb) return null;
            const ax = ra.x + ra.w / 2;
            const ay = ra.y + ra.h / 2;
            const bx = rb.x + rb.w / 2;
            const by = rb.y + rb.h / 2;
            const start = clipToRect(bx, by, ra);
            const end = clipToRect(ax, ay, rb);
            return (
              <line
                key={i}
                x1={start.x}
                y1={start.y}
                x2={end.x}
                y2={end.y}
                className={`dg-edge${e.dashed ? ' dg-edge-dashed' : ''}`}
                markerEnd={e.dashed ? undefined : 'url(#arrow)'}
              />
            );
          })}
          {layout.nodes.map((n) => {
            const st = CATEGORY_STYLE[n.category] || CATEGORY_STYLE.Other;
            const c = cost(n.id);
            return (
              <g key={n.id} onMouseEnter={() => setHover(n)} onMouseLeave={() => setHover(null)}>
                <rect
                  x={n.x}
                  y={n.y}
                  width={n.w}
                  height={n.h}
                  rx={6}
                  fill={st.fill}
                  stroke={n.status === 'needs-input' ? '#d63939' : st.stroke}
                  strokeWidth={n.status === 'needs-input' ? 2 : 1.2}
                  strokeDasharray={n.status === 'assumed' ? '4 3' : undefined}
                />
                <text x={n.x + 8} y={n.y + 18} className="dg-node-label" data-text>
                  {n.label.length > 22 ? `${n.label.slice(0, 21)}…` : n.label}
                </text>
                <text x={n.x + 8} y={n.y + 35} className="dg-node-sub" data-text>
                  {[n.sub, c ? money(c) : ''].filter(Boolean).join(' · ').slice(0, 30)}
                </text>
              </g>
            );
          })}
        </svg>
      </div>
      <div className="card-footer small text-muted flex gap-3 flex-wrap">
        {Object.entries(CATEGORY_STYLE).map(([k, v]) => (
          <span key={k} className="flex items-center gap-2">
            <span className="legend-swatch" style={{ background: v.fill, borderColor: v.stroke }} /> {k}
          </span>
        ))}
        <span>Red outline: needs input · Dashed outline: assumed</span>
        {hover && (
          <span className="ms-auto">
            <strong>{hover.label}</strong> · {catalog.find((k) => k.id === hover.kind)?.label}{' '}
            {hover.sub && `· ${hover.sub}`}
          </span>
        )}
      </div>
    </div>
  );
}
