import { useMemo, useState } from 'react';
import { diagramToMermaid, layoutDiagram } from '../lib/diagram';
import { buildScene, stackScenes, Scene, SNode, Shape } from '../lib/scene';
import { buildVsdx } from '../lib/vsdx';
import { iconPng, iconUrl } from '../lib/icons';
import { downloadBlob, downloadText, money, slugify } from '../lib/format';
import { regionName } from '../data/regions';
import { Estimate, KindDef, PricedEstimate } from '../types';

interface DiagramPageProps {
  estimate: Estimate;
  priced: PricedEstimate | null;
  catalog: KindDef[];
  onEdit: () => void;
}

const NODE_ICON = 52;

function draw(s: Shape, i: number, hover: (n: SNode | null) => void) {
  switch (s.kind) {
    case 'rect':
      return (
        <rect key={i} x={s.x} y={s.y} width={s.w} height={s.h} fill={s.fill ?? 'none'} stroke={s.stroke ?? 'none'}
          strokeWidth={(s.weight ?? 1) * 1.33} strokeDasharray={s.dashed ? '10 6' : undefined} />
      );
    case 'text': {
      const size = s.size * 1.39; // points to scene pixels
      const lines = s.text.split('\n');
      const x = s.align === 'left' ? s.x : s.align === 'right' ? s.x + s.w : s.x + s.w / 2;
      const y = s.y + s.h / 2 - ((lines.length - 1) * size * 1.2) / 2 + size * 0.35;
      return (
        <text key={i} x={x} y={y} fontSize={size} fontWeight={s.bold ? 600 : 400} fill={s.color ?? '#000000'}
          textAnchor={s.align === 'left' ? 'start' : s.align === 'right' ? 'end' : 'middle'}>
          {lines.map((line, n) => (
            <tspan key={n} x={x} dy={n ? size * 1.2 : 0}>{line}</tspan>
          ))}
        </text>
      );
    }
    case 'icon':
      return <image key={i} x={s.x} y={s.y} width={s.w} height={s.h} href={iconUrl(s.icon)} />;
    case 'node':
      return (
        <g key={i} onMouseEnter={() => hover(s)} onMouseLeave={() => hover(null)}>
          <rect x={s.x} y={s.y} width={s.w} height={s.h} fill="#ffffff"
            stroke={s.status === 'needs-input' ? '#d63939' : '#d6d6d6'} strokeWidth={s.status === 'needs-input' ? 2 : 1}
            strokeDasharray={s.status === 'assumed' ? '5 4' : undefined} />
          <image x={s.x + (s.w - NODE_ICON) / 2} y={s.y + 14} width={NODE_ICON} height={NODE_ICON} href={iconUrl(s.icon)} />
          {s.lines.map((line, n) => (
            <text key={n} x={s.x + s.w / 2} y={s.y + s.h - 10 - (s.lines.length - 1 - n) * 16} fontSize={12.5} textAnchor="middle" fill="#000000">
              {line}
            </text>
          ))}
        </g>
      );
    case 'edge': {
      let at = 1;
      let length = -1;
      for (let n = 1; n < s.points.length; n++) {
        const l = Math.abs(s.points[n][0] - s.points[n - 1][0]) + Math.abs(s.points[n][1] - s.points[n - 1][1]);
        if (l > length) [at, length] = [n, l];
      }
      return (
        <g key={i}>
          <polyline points={s.points.map((p) => p.join(',')).join(' ')} fill="none" stroke="#000000" strokeWidth={1.3}
            strokeDasharray={s.dashed ? '8 5' : undefined} markerEnd="url(#arrow)" markerStart={s.bothEnds ? 'url(#arrow)' : undefined} />
          {s.label && (
            <text x={(s.points[at][0] + s.points[at - 1][0]) / 2} y={(s.points[at][1] + s.points[at - 1][1]) / 2 - 5}
              fontSize={12} textAnchor="middle" fill="#000000">
              {s.label}
            </text>
          )}
        </g>
      );
    }
  }
}

export function DiagramPage({ estimate, priced, catalog, onEdit }: DiagramPageProps) {
  const environments = useMemo(
    () => Array.from(new Set(estimate.resources.map((r) => r.environment).filter(Boolean))),
    [estimate.resources]
  );
  const [env, setEnv] = useState('');
  const [zoom, setZoom] = useState(0.7);
  const [hover, setHover] = useState<SNode | null>(null);
  const [error, setError] = useState('');
  const activeEnv = env === '__all__' ? '__all__' : env || environments[0] || '';
  const resources =
    activeEnv === '__all__' || !activeEnv
      ? estimate.resources
      : estimate.resources.filter((r) => r.environment === activeEnv);

  // One drawing for each environment; resources with none get their own.
  const pages = useMemo(() => {
    const names = Array.from(new Set(estimate.resources.map((r) => r.environment || '')));
    return names.map((name) => ({
      env: name,
      scene: buildScene(
        `${estimate.name} - ${name || 'No environment'}`,
        estimate.resources.filter((r) => (r.environment || '') === name),
        regionName
      )
    }));
  }, [estimate]);
  const scene: Scene = useMemo(() => {
    const shown = pages.filter((p) => activeEnv === '__all__' || p.env === activeEnv).map((p) => p.scene);
    return shown.length === 1 ? shown[0] : stackScenes(shown);
  }, [pages, activeEnv]);

  const fileName = (part: string, ext: string) => `${slugify(estimate.name)}-${slugify(part || 'all')}-diagram.${ext}`;
  const viewName = activeEnv === '__all__' ? 'all' : activeEnv;

  const buildStandaloneSvg = (): string | null => {
    const shown = document.getElementById('diagramSvg');
    if (!shown) return null;
    const clone = shown.cloneNode(true) as SVGSVGElement;
    clone.setAttribute('width', String(scene.width));
    clone.setAttribute('height', String(scene.height));
    return new XMLSerializer().serializeToString(clone);
  };

  const exportSvg = () => {
    const svg = buildStandaloneSvg();
    if (svg) downloadText(fileName(viewName, 'svg'), svg, 'image/svg+xml');
  };

  const exportPng = () => {
    const svg = buildStandaloneSvg();
    if (!svg) return;
    setError('');
    const img = new Image();
    img.onload = () => {
      // Twice the size for sharp print, less for a very large drawing (canvas limit).
      const scale = Math.min(2, 12000 / Math.max(scene.width, scene.height));
      const canvas = document.createElement('canvas');
      canvas.width = scene.width * scale;
      canvas.height = scene.height * scale;
      const ctx = canvas.getContext('2d')!;
      ctx.scale(scale, scale);
      ctx.drawImage(img, 0, 0);
      canvas.toBlob((blob) => (blob ? downloadBlob(fileName(viewName, 'png'), blob) : setError('The picture is too large.')), 'image/png');
    };
    img.onerror = () => setError('Could not draw the picture.');
    img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  };

  // The Visio file has one page for each environment, whatever the screen shows.
  const exportVisio = async () => {
    setError('');
    try {
      const names = new Set(pages.flatMap((p) => p.scene.shapes).flatMap((s) => (s.kind === 'node' || s.kind === 'icon' ? [s.icon] : [])));
      const icons = new Map(await Promise.all(Array.from(names, async (n) => [n, await iconPng(n)] as const)));
      // A page is named by its environment, the drawing's heading has the full name.
      const scenes = pages.map((p) => ({ ...p.scene, name: p.env || 'No environment' }));
      const bytes = buildVsdx(scenes, icons);
      downloadBlob(`${slugify(estimate.name)}-diagram.vsdx`, new Blob([bytes as BlobPart], { type: 'application/vnd.ms-visio.drawing' }));
    } catch (e) {
      setError(`Could not write the Visio file: ${e instanceof Error ? e.message : String(e)}`);
    }
  };

  const exportMermaid = () => {
    downloadText(
      `${slugify(estimate.name)}-${slugify(viewName || 'all')}-network.mmd`,
      diagramToMermaid(layoutDiagram(resources, catalog)),
      'text/plain;charset=utf-8'
    );
  };

  const cost = (id: string) => priced?.result.totals.byResource[id];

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
            Drawn from the estimate's VNet, subnet and "connects to" settings. Visio gets one editable page per environment.
          </span>
        </div>
        <div className="flex gap-2 items-center flex-wrap">
          <div className="btn-group btn-group-sm" role="group" aria-label="Zoom">
            <button className="btn btn-sm" type="button" onClick={() => setZoom((z) => Math.max(0.25, +(z - 0.15).toFixed(2)))}>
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
          <button className="btn btn-sm" type="button" onClick={exportSvg}>
            SVG
          </button>
          <button className="btn btn-sm btn-primary" type="button" onClick={exportVisio}>
            Export Visio
          </button>
        </div>
      </div>
      {error && <div className="card-body text-danger">{error}</div>}
      <div className="card-body diagram-wrap">
        <svg
          id="diagramSvg"
          xmlns="http://www.w3.org/2000/svg"
          width={Math.round(scene.width * zoom)}
          height={Math.round(scene.height * zoom)}
          viewBox={`0 0 ${scene.width} ${scene.height}`}
          fontFamily="Segoe UI, Arial, sans-serif"
          role="img"
          aria-label="Architecture diagram"
        >
          <defs>
            <marker id="arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
              <path d="M 0 0 L 10 5 L 0 10 z" fill="#000000" />
            </marker>
          </defs>
          {/* White under everything, so exports and the dark theme read the same. */}
          <rect x={0} y={0} width={scene.width} height={scene.height} fill="#ffffff" />
          {scene.shapes.map((sh, i) => draw(sh, i, setHover))}
        </svg>
      </div>
      <div className="card-footer small text-muted flex gap-3 flex-wrap">
        <span>Red outline: needs input · Dashed outline: assumed</span>
        {hover && (
          <span className="ms-auto">
            <strong>{hover.lines.join(' · ')}</strong>
            {cost(hover.id) ? ` · ${money(cost(hover.id)!)} a month` : ''}
          </span>
        )}
      </div>
    </div>
  );
}
