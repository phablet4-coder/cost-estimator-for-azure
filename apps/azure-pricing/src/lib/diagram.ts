// Network diagram layout, drawn from the same resource list the estimate prices.
// Regions are columns; inside each, VNets are boxes holding subnets; resources outside a VNet
// sit in a "regional services" box; global services get their own column.

import { KindDef, Resource } from '../types';

export interface DNode {
  id: string;
  label: string;
  sub: string;
  kind: string;
  category: string;
  status: string;
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface DBox {
  id: string;
  label: string;
  sub: string;
  type: 'region' | 'vnet' | 'subnet' | 'paas';
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface DEdge {
  from: string;
  to: string;
  dashed: boolean;
}

export interface Layout {
  width: number;
  height: number;
  boxes: DBox[];
  nodes: DNode[];
  edges: DEdge[];
}

const NODE_W = 150;
const NODE_H = 46;
const GAP = 12;
const PAD = 14;
const HEADER = 28;
const PER_ROW = 3;
const COL_W = PAD * 2 + PER_ROW * NODE_W + (PER_ROW - 1) * GAP + PAD * 2;

const GLOBAL_KINDS = new Set(['front-door', 'dns-zone']);
const HIDDEN_KINDS = new Set(['note', 'bandwidth', 'vnet-peering']);

function nodeLabel(r: Resource): { label: string; sub: string } {
  const sku = r.params.vcores ? `${r.params.vcores} vCore` : r.params.sku || r.params.tier || '';
  const qty = r.quantity > 1 ? `× ${r.quantity}` : '';
  return { label: r.name, sub: [sku, qty].filter(Boolean).join(' ') };
}

function gridHeight(n: number): number {
  const rows = Math.max(1, Math.ceil(n / PER_ROW));
  return rows * NODE_H + (rows - 1) * GAP;
}

export function layoutDiagram(resources: Resource[], catalog: KindDef[]): Layout {
  const cat = (kind: string) => catalog.find((k) => k.id === kind);
  const drawn = resources.filter((r) => !HIDDEN_KINDS.has(r.kind));
  const vnetResources = drawn.filter((r) => r.kind === 'vnet');
  const items = drawn.filter((r) => r.kind !== 'vnet');

  const columns = new Map<string, Resource[]>();
  for (const r of items) {
    const col = GLOBAL_KINDS.has(r.kind) || !r.region ? 'global' : r.region;
    if (!columns.has(col)) columns.set(col, []);
    columns.get(col)!.push(r);
  }
  for (const v of vnetResources) {
    const col = v.region || 'global';
    if (!columns.has(col)) columns.set(col, []);
  }
  const colKeys = Array.from(columns.keys()).sort((a, b) =>
    a === 'global' ? -1 : b === 'global' ? 1 : a.localeCompare(b)
  );

  const boxes: DBox[] = [];
  const nodes: DNode[] = [];
  const vnetBoxIds = new Map<string, string>();
  let maxH = 0;

  colKeys.forEach((col, ci) => {
    const x0 = 20 + ci * (COL_W + 30);
    let y = 20 + HEADER + PAD;
    const list = columns.get(col)!;

    // VNets in this region, from resource.vnet values and vnet resources.
    const vnetNames = Array.from(
      new Set([
        ...vnetResources.filter((v) => (v.region || 'global') === col).map((v) => v.name),
        ...list.filter((r) => r.vnet).map((r) => r.vnet)
      ])
    );

    const place = (rs: Resource[], bx: number, by: number) => {
      rs.forEach((r, i) => {
        const { label, sub } = nodeLabel(r);
        nodes.push({
          id: r.id,
          label,
          sub,
          kind: r.kind,
          category: cat(r.kind)?.category || 'Other',
          status: r.status,
          x: bx + (i % PER_ROW) * (NODE_W + GAP),
          y: by + Math.floor(i / PER_ROW) * (NODE_H + GAP),
          w: NODE_W,
          h: NODE_H
        });
      });
    };

    for (const vn of vnetNames) {
      const inVnet = list.filter((r) => r.vnet === vn);
      const subnets = Array.from(new Set(inVnet.map((r) => r.subnet || '(no subnet)')));
      const vx = x0 + PAD;
      const vy = y;
      let sy = vy + HEADER;
      for (const sn of subnets) {
        const rs = inVnet.filter((r) => (r.subnet || '(no subnet)') === sn);
        const h = HEADER + gridHeight(rs.length) + PAD;
        boxes.push({
          id: `sn-${col}-${vn}-${sn}`,
          label: sn,
          sub: '',
          type: 'subnet',
          x: vx + PAD,
          y: sy,
          w: COL_W - PAD * 4,
          h
        });
        place(rs, vx + PAD * 2, sy + HEADER);
        sy += h + GAP;
      }
      if (!subnets.length) sy += NODE_H;
      const vres = vnetResources.find((v) => v.name === vn && (v.region || 'global') === col);
      const id = `vn-${col}-${vn}`;
      vnetBoxIds.set(`${col}::${vn}`, id);
      if (vres) vnetBoxIds.set(vres.id, id);
      boxes.push({
        id,
        label: `VNet: ${vn}`,
        sub: vres?.params.addressSpace || '',
        type: 'vnet',
        x: vx,
        y: vy,
        w: COL_W - PAD * 2,
        h: sy - vy + PAD - GAP
      });
      y = sy + PAD;
    }

    const paas = list.filter((r) => !r.vnet);
    if (paas.length) {
      const h = HEADER + gridHeight(paas.length) + PAD;
      boxes.push({
        id: `paas-${col}`,
        label: col === 'global' ? 'Global services' : 'Regional services (no VNet)',
        sub: '',
        type: 'paas',
        x: x0 + PAD,
        y,
        w: COL_W - PAD * 2,
        h
      });
      place(paas, x0 + PAD * 2, y + HEADER);
      y += h + PAD;
    }

    const colH = y - 20;
    boxes.unshift({
      id: `rg-${col}`,
      label: col === 'global' ? 'Global' : col,
      sub: '',
      type: 'region',
      x: x0,
      y: 20,
      w: COL_W,
      h: colH
    });
    maxH = Math.max(maxH, colH);
  });

  const ids = new Set(nodes.map((n) => n.id));
  const edges: DEdge[] = [];
  for (const r of items) {
    for (const t of r.connectsTo) if (ids.has(t) && ids.has(r.id)) edges.push({ from: r.id, to: t, dashed: false });
  }
  // VNet peering: vnet resources that connect to other vnets.
  for (const v of vnetResources) {
    for (const t of v.connectsTo) {
      const a = vnetBoxIds.get(v.id);
      const b = vnetBoxIds.get(t);
      if (a && b) edges.push({ from: a, to: b, dashed: true });
    }
  }

  // Draw containers before their contents.
  const rank = { region: 0, vnet: 1, subnet: 2, paas: 1 } as const;
  boxes.sort((a, b) => rank[a.type] - rank[b.type]);
  return { width: 40 + colKeys.length * (COL_W + 30), height: maxH + 60, boxes, nodes, edges };
}

function mmdLabel(s: string): string {
  return s.replace(/"/g, "'").replace(/\r?\n/g, ' ');
}

/** Exports the current diagram as a Mermaid flowchart (.mmd) for docs and wikis. */
export function diagramToMermaid(layout: Layout): string {
  const idMap = new Map<string, string>();
  const usedIds = new Set<string>();
  const mmdId = (raw: string): string => {
    const existing = idMap.get(raw);
    if (existing) return existing;
    const base = 'n_' + raw.replace(/[^a-zA-Z0-9_]/g, '_');
    let candidate = base;
    let suffix = 2;
    while (usedIds.has(candidate)) {
      candidate = `${base}_${suffix++}`;
    }
    usedIds.add(candidate);
    idMap.set(raw, candidate);
    return candidate;
  };

  const lines: string[] = ['flowchart LR'];
  const nodeById = new Map(layout.nodes.map((n) => [n.id, n]));
  const boxById = new Map(layout.boxes.map((b) => [b.id, b]));
  const regions = layout.boxes.filter((b) => b.type === 'region');

  for (const reg of regions) {
    lines.push(`  subgraph ${mmdId(reg.id)}["${mmdLabel(reg.label)}"]`);
    const vnets = layout.boxes.filter(
      (b) => b.type === 'vnet' && b.x >= reg.x && b.x + b.w <= reg.x + reg.w && b.y >= reg.y && b.y + b.h <= reg.y + reg.h
    );
    for (const vn of vnets) {
      const vnTitle = vn.sub ? `${vn.label} (${vn.sub})` : vn.label;
      lines.push(`    subgraph ${mmdId(vn.id)}["${mmdLabel(vnTitle)}"]`);
      const vNodes = layout.nodes.filter(
        (n) => n.x >= vn.x && n.x + n.w <= vn.x + vn.w && n.y >= vn.y && n.y + n.h <= vn.y + vn.h
      );
      for (const n of vNodes) {
        const lbl = n.sub ? `${n.label} (${n.sub})` : n.label;
        lines.push(`      ${mmdId(n.id)}["${mmdLabel(lbl)}"]`);
      }
      lines.push('    end');
    }
    const paas = layout.boxes.filter(
      (b) => b.type === 'paas' && b.x >= reg.x && b.x + b.w <= reg.x + reg.w && b.y >= reg.y && b.y + b.h <= reg.y + reg.h
    );
    for (const p of paas) {
      const pNodes = layout.nodes.filter(
        (n) => n.x >= p.x && n.x + n.w <= p.x + p.w && n.y >= p.y && n.y + n.h <= p.y + p.h
      );
      for (const n of pNodes) {
        const lbl = n.sub ? `${n.label} (${n.sub})` : n.label;
        lines.push(`    ${mmdId(n.id)}["${mmdLabel(lbl)}"]`);
      }
    }
    lines.push('  end');
  }

  for (const e of layout.edges) {
    if ((nodeById.has(e.from) || boxById.has(e.from)) && (nodeById.has(e.to) || boxById.has(e.to))) {
      lines.push(`  ${mmdId(e.from)} ${e.dashed ? '-.->' : '-->'} ${mmdId(e.to)}`);
    }
  }
  return lines.join('\n') + '\n';
}
