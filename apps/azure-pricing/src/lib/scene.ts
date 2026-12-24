// The architecture diagram as a list of shapes. The screen, the PNG and the Visio file are all
// drawn from this one list. Units are pixels, 100 to the inch, with y going down.
//
// It draws only what the estimate says: regions, VNets, subnets, peerings and "connects to".
// The one addition is the people: "Users" in front of a Front Door, and "Remote users" when a
// VPN gateway has point-to-site connections.

import { Resource } from '../types';

export interface SRect {
  kind: 'rect';
  x: number;
  y: number;
  w: number;
  h: number;
  fill?: string;
  stroke?: string;
  weight?: number;
  dashed?: boolean;
}

export interface SText {
  kind: 'text';
  x: number;
  y: number;
  w: number;
  h: number;
  text: string;
  size: number;
  align: 'left' | 'center' | 'right';
  bold?: boolean;
  color?: string;
}

export interface SIcon {
  kind: 'icon';
  x: number;
  y: number;
  w: number;
  h: number;
  icon: string;
}

/** A card with an icon and up to three lines of text; one group in Visio. */
export interface SNode {
  kind: 'node';
  id: string;
  x: number;
  y: number;
  w: number;
  h: number;
  icon: string;
  lines: string[];
  status: string;
}

export interface SEdge {
  kind: 'edge';
  /** Node ids, so the line stays attached when a shape is moved in Visio. */
  from?: string;
  to?: string;
  points: [number, number][];
  label?: string;
  dashed?: boolean;
  bothEnds?: boolean;
}

export type Shape = SRect | SText | SIcon | SNode | SEdge;

export interface Scene {
  name: string;
  width: number;
  height: number;
  shapes: Shape[];
}

const CARD_W = 150;
const CARD_H = 118;
const GAP = 16;
const PAD = 12;
const SUBNET_HEAD = 34;
const VNET_HEAD = 44;
const REGION_TOP = 40;
const REGION_BOTTOM = 40;
const LEFT_X = 30;
const REGION_X = 280;

const HIDDEN = new Set(['note', 'bandwidth', 'vnet-peering', 'vnet']);
const GLOBAL = new Set(['front-door', 'dns-zone', 'ddos-ip-protection', 'ddos-network-protection']);
const ICONS: Record<string, string> = {
  'ddos-ip-protection': 'ddos',
  'ddos-network-protection': 'ddos',
  'defender-servers': 'defender',
  'defender-plan': 'defender'
};
const OWN_ICON = new Set([
  'vm', 'vmss', 'managed-disk', 'public-ip', 'load-balancer', 'nat-gateway', 'vpn-gateway', 'bastion', 'firewall',
  'front-door', 'private-endpoint', 'dns-zone', 'private-dns-resolver', 'sql-database', 'storage-blob', 'key-vault',
  'log-analytics', 'backup-vm', 'app-configuration', 'email'
]);

export const iconFor = (kind: string): string => (Object.hasOwn(ICONS, kind) ? ICONS[kind] : OWN_ICON.has(kind) ? kind : 'other');

// Cuts by character, not by UTF-16 unit, so an emoji is never halved.
const clip = (s: string, n: number) => {
  const chars = Array.from(s);
  return chars.length > n ? `${chars.slice(0, n - 1).join('')}…` : s;
};

/** Imported text without control characters or half characters, which SVG and XML cannot hold. */
const clean = (s: string) => String(s ?? '').replace(/[\u0000-\u001f\u007f\ud800-\udfff\ufffe\uffff]/gu, ' ');

function cleaned(r: Resource): Resource {
  return {
    ...r,
    name: clean(r.name),
    region: clean(r.region),
    vnet: clean(r.vnet),
    subnet: clean(r.subnet),
    params: Object.fromEntries(Object.entries(r.params).map(([k, v]) => [k, clean(v)]))
  };
}

function nodeLines(r: Resource): string[] {
  const p = r.params;
  const detail = [p.sku, p.tier, p.plan, p.vcores ? `${p.vcores} vCore` : '', r.quantity > 1 ? `× ${r.quantity}` : '']
    .filter(Boolean)
    .join(' ');
  return [clip(r.name, 24), ...(detail ? [clip(detail, 26)] : [])];
}

/** Subnets in an order that puts a connection's target next to its source. */
function orderSubnets(names: string[], inside: Resource[]): string[] {
  const subnetOf = new Map(inside.map((r) => [r.id, r.subnet || '']));
  const next = new Map<string, Set<string>>(names.map((n) => [n, new Set()]));
  const targeted = new Set<string>();
  for (const r of inside) {
    for (const t of r.connectsTo) {
      const to = subnetOf.get(t);
      if (to === undefined || to === (r.subnet || '')) continue;
      next.get(r.subnet || '')!.add(to);
      targeted.add(to);
    }
  }
  const out: string[] = [];
  const visit = (n: string) => {
    if (out.includes(n)) return;
    out.push(n);
    next.get(n)!.forEach(visit);
  };
  names.filter((n) => next.get(n)!.size && !targeted.has(n)).forEach(visit);
  names.forEach(visit);
  return out;
}

interface Placed {
  x: number;
  y: number;
  w: number;
  h: number;
  region: number;
}

/** One environment's resources as one drawing. */
export function buildScene(title: string, input: Resource[], regionLabel: (r: string) => string): Scene {
  const name = clean(title);
  const resources = input.map(cleaned);
  const back: Shape[] = [];
  const nodes: SNode[] = [];
  const edges: SEdge[] = [];
  const placed = new Map<string, Placed>();
  const vnetBoxes = new Map<string, Placed>();

  const addNode = (id: string, x: number, y: number, icon: string, lines: string[], status: string, region: number) => {
    nodes.push({ kind: 'node', id, x, y, w: CARD_W, h: CARD_H, icon, lines, status });
    placed.set(id, { x, y, w: CARD_W, h: CARD_H, region });
  };
  const addResource = (r: Resource, x: number, y: number, region: number) =>
    addNode(r.id, x, y, iconFor(r.kind), nodeLines(r), r.status, region);

  const drawn = resources.filter((r) => !HIDDEN.has(r.kind));
  const local = drawn.filter((r) => !GLOBAL.has(r.kind));
  const vnetRes = resources.filter((r) => r.kind === 'vnet');
  // The region with the most in it comes first.
  const inRegion = (region: string) => local.filter((r) => r.region === region).length;
  const regions = Array.from(new Set([...local, ...vnetRes].map((r) => r.region))).sort(
    (a, b) => inRegion(b) - inRegion(a) || a.localeCompare(b)
  );
  const regionTop: number[] = [];
  const regionBoxes: SRect[] = [];
  const regionTexts: SText[] = [];
  let top = 70;
  let right = REGION_X + 400;

  regions.forEach((region, ri) => {
    const here = local.filter((r) => r.region === region);
    const vnetsHere = vnetRes.filter((v) => v.region === region);
    const names = Array.from(new Set([...vnetsHere.map((v) => v.name), ...here.map((r) => r.vnet).filter(Boolean)]));
    const resourceOf = (n: string) => vnetsHere.find((v) => v.name === n);
    const vnetIds = new Set(vnetRes.map((v) => v.id));
    const hub =
      names.find((n) => resourceOf(n)?.connectsTo.some((t) => vnetIds.has(t))) ??
      (names.length > 1 ? names.find((n) => /hub/i.test(n)) : undefined);
    regionTop[ri] = top;

    const nameLine = (vnet: string) => `${vnet === hub ? 'Hub virtual network' : 'Virtual network'} '${clip(vnet, 30)}'`;
    const title = (vnet: string, x: number, y: number, w: number) => {
      const space = resourceOf(vnet)?.params.addressSpace ?? '';
      back.push({ kind: 'icon', x, y: y + 6, w: 30, h: 30, icon: 'vnet' });
      back.push({
        kind: 'text', x: x + 36, y: y + 2, w: w - 36, h: VNET_HEAD - 4, size: 10, align: 'left',
        text: `${nameLine(vnet)}${space ? `\n${space}` : ''}`
      });
    };

    /** Draws a VNet and returns its size. The hub stacks its subnets; others put them side by side. */
    const vnet = (vn: string, x: number, y: number, stacked: boolean): { w: number; h: number } => {
      const inside = here.filter((r) => r.vnet === vn);
      // The gateway subnet first: it is the way in from outside.
      const subnets = orderSubnets(Array.from(new Set(inside.map((r) => r.subnet || ''))), inside).sort(
        (a, b) => Number(b === 'GatewaySubnet') - Number(a === 'GatewaySubnet')
      );
      const perRow = stacked ? 1 : 3;
      const sizes = subnets.map((sn) => {
        const count = inside.filter((r) => (r.subnet || '') === sn).length;
        const cols = stacked ? Math.min(count, 2) : 1;
        const rows = Math.ceil(count / cols);
        return { cols, w: cols * (CARD_W + PAD) + PAD + 20, h: SUBNET_HEAD + rows * (CARD_H + PAD) };
      });
      const stackW = Math.max(0, ...sizes.map((s) => s.w));
      let cx = x + PAD;
      let cy = y + VNET_HEAD + PAD;
      let rowH = 0;
      // Wide enough for the name on one line; Visio wraps text that does not fit its box.
      let w = Math.max(260, Math.ceil(52 + nameLine(vn).length * 7.3));
      subnets.forEach((sn, i) => {
        if (i && i % perRow === 0) {
          cx = x + PAD;
          cy += rowH + PAD;
          rowH = 0;
        }
        const s = sizes[i];
        const sw = stacked ? stackW : s.w;
        back.push({ kind: 'rect', x: cx, y: cy, w: sw, h: s.h, fill: '#f6f6f6' });
        back.push({ kind: 'icon', x: cx + 8, y: cy + 8, w: 20, h: 20, icon: 'subnet' });
        back.push({ kind: 'text', x: cx + 32, y: cy + 4, w: sw - 36, h: 28, size: 8, align: 'left', text: clip(sn || '(no subnet)', 24) });
        const x0 = cx + (sw - s.cols * (CARD_W + PAD) + PAD) / 2;
        inside
          .filter((r) => (r.subnet || '') === sn)
          .forEach((r, j) => addResource(r, x0 + (j % s.cols) * (CARD_W + PAD), cy + SUBNET_HEAD + Math.floor(j / s.cols) * (CARD_H + PAD), ri));
        cx += sw + PAD;
        rowH = Math.max(rowH, s.h);
        w = Math.max(w, cx - x);
      });
      const h = subnets.length ? cy + rowH + PAD - y : VNET_HEAD + 90;
      back.push({ kind: 'rect', x, y: y + VNET_HEAD, w, h: h - VNET_HEAD, stroke: '#9cc3f5', weight: 3 });
      title(vn, x, y, w);
      const box = { x, y: y + VNET_HEAD, w, h: h - VNET_HEAD, region: ri };
      const res = resourceOf(vn);
      if (res) vnetBoxes.set(res.id, box);
      return { w, h };
    };

    let x = REGION_X + 30;
    const y = top + REGION_TOP;
    let bottom = y + CARD_H;
    if (hub) {
      const size = vnet(hub, x, y, true);
      bottom = Math.max(bottom, y + size.h);
      x += size.w + 110;
    }
    const others = names.filter((n) => n !== hub);
    let vy = y;
    let columnW = 0;
    for (const n of others) {
      const size = vnet(n, x, vy, false);
      vy += size.h + GAP;
      columnW = Math.max(columnW, size.w);
      bottom = Math.max(bottom, vy - GAP);
    }
    if (others.length) x += columnW + 40;

    const outside = here.filter((r) => !r.vnet);
    if (outside.length) {
      const cols = Math.min(outside.length, outside.length > 8 ? 3 : 2);
      const rows = Math.ceil(outside.length / cols);
      const w = cols * (CARD_W + PAD) + PAD;
      const h = rows * (CARD_H + PAD) + PAD;
      back.push({ kind: 'rect', x, y: y + VNET_HEAD, w, h, fill: '#f2f2f2', stroke: '#bfbfbf' });
      back.push({ kind: 'text', x, y: y + VNET_HEAD + h, w, h: 26, size: 10, align: 'center', text: 'Regional services' });
      outside.forEach((r, i) => addResource(r, x + PAD + (i % cols) * (CARD_W + PAD), y + VNET_HEAD + PAD + Math.floor(i / cols) * (CARD_H + PAD), ri));
      bottom = Math.max(bottom, y + VNET_HEAD + h + 26);
      x += w + 30;
    }

    const height = bottom + REGION_BOTTOM - top;
    regionBoxes.push({ kind: 'rect', x: REGION_X, y: top, w: 0, h: height, stroke: '#5b9bd5', weight: 1.25, dashed: true });
    regionTexts.push({
      kind: 'text', x: 0, y: top + height - 32, w: 260, h: 28, size: 11, align: 'right', bold: true, color: '#2e75b6',
      text: region ? regionLabel(region) : 'Region not set'
    });
    right = Math.max(right, x);
    top += height + 30;
  });

  regionBoxes.forEach((b, i) => {
    b.w = right - REGION_X;
    regionTexts[i].x = right - 270;
  });

  // The left column: who uses the system, the way in, then services with no traffic path.
  const levelWith = (kind: string, fallback: number) => {
    const r = drawn.find((d) => d.kind === kind);
    return (r && placed.get(r.id)?.y) || fallback;
  };
  let ly = 80;
  const vpns = local.filter((r) => r.kind === 'vpn-gateway' && Number(r.params.p2sConnections) > 0);
  if (vpns.length) {
    ly = levelWith('vpn-gateway', ly);
    addNode('remote-users', LEFT_X, ly, 'users', ['Remote users', 'point-to-site VPN'], 'known', -1);
    for (const v of vpns) edges.push({ kind: 'edge', from: 'remote-users', to: v.id, points: [] });
    ly += CARD_H + 60;
  }
  const doors = drawn.filter((r) => r.kind === 'front-door');
  if (doors.length) {
    addNode('users', LEFT_X, ly, 'users', ['Users'], 'known', -1);
    ly += CARD_H + 40;
    for (const d of doors) {
      addResource(d, LEFT_X, ly, -1);
      edges.push({ kind: 'edge', from: 'users', to: d.id, points: [] });
      ly += CARD_H + 40;
    }
  }
  ly += 20;
  for (const r of drawn.filter((d) => GLOBAL.has(d.kind) && d.kind !== 'front-door')) {
    addResource(r, LEFT_X, ly, -1);
    ly += CARD_H + GAP;
  }

  // Lines between cards.
  for (const r of drawn) {
    for (const t of r.connectsTo) {
      if (placed.has(r.id) && placed.has(t) && r.id !== t) edges.push({ kind: 'edge', from: r.id, to: t, points: [] });
    }
  }
  let channel = 0;
  for (const e of edges) {
    const a = placed.get(e.from!)!;
    const b = placed.get(e.to!)!;
    const acy = a.y + a.h / 2;
    const bcy = b.y + b.h / 2;
    if (Math.abs(acy - bcy) < 6) {
      const ltr = a.x < b.x;
      e.points = [[ltr ? a.x + a.w : a.x, acy], [ltr ? b.x : b.x + b.w, bcy]];
    } else if (Math.abs(a.x - b.x) < 6) {
      const down = a.y < b.y;
      e.points = [[a.x + a.w / 2, down ? a.y + a.h : a.y], [b.x + b.w / 2, down ? b.y : b.y + b.h]];
    } else if (a.region !== b.region && b.region >= 0) {
      // From outside the region: run above its VNets, then drop onto the target.
      const lane = REGION_X - 30 - (channel % 4) * 8;
      const over = regionTop[b.region] + 12 + (channel++ % 3) * 8;
      const sx = a.x < lane ? a.x + a.w : a.x;
      const tx = b.x + b.w - 12;
      e.points = [[sx, acy], [lane, acy], [lane, over], [tx, over], [tx, b.y]];
    } else {
      const ltr = a.x < b.x;
      const sx = ltr ? a.x + a.w : a.x;
      const tx = ltr ? b.x : b.x + b.w;
      const mid = (sx + tx) / 2;
      e.points = [[sx, acy], [mid, acy], [mid, bcy], [tx, bcy]];
    }
  }

  // VNet peerings join the VNet boxes.
  for (const v of vnetRes) {
    for (const t of v.connectsTo) {
      const a = vnetBoxes.get(v.id);
      const b = vnetBoxes.get(t);
      if (!a || !b) continue;
      const ltr = a.x < b.x;
      const sx = ltr ? a.x + a.w : a.x;
      const tx = ltr ? b.x : b.x + b.w;
      // One straight line where the two boxes are level with each other, else a line with a step.
      const low = Math.max(a.y, b.y) + 20;
      const high = Math.min(a.y + a.h, b.y + b.h) - 20;
      let by = b.y + Math.min(b.h / 2, 120);
      let ay = Math.min(Math.max(by, a.y + 20), a.y + a.h - 20);
      if (low <= high) ay = by = Math.min(Math.max(by, low), high);
      let points: [number, number][];
      if (Math.abs(a.x - b.x) < 6) {
        const down = a.y < b.y;
        points = [[a.x + 30, down ? a.y + a.h : a.y], [b.x + 30, down ? b.y : b.y + b.h]];
      } else {
        const mid = ltr ? tx - 55 : tx + 55;
        points = ay === by ? [[sx, ay], [tx, by]] : [[sx, ay], [mid, ay], [mid, by], [tx, by]];
      }
      edges.push({ kind: 'edge', points, label: 'peering', dashed: true, bothEnds: true });
    }
  }

  const heading: SText = { kind: 'text', x: 30, y: 16, w: Math.max(700, right - 60), h: 40, size: 18, align: 'left', bold: true, text: name };
  return {
    name,
    width: right + 30,
    height: Math.max(top, ly) + 10,
    shapes: [heading, ...regionBoxes, ...back, ...regionTexts, ...nodes, ...edges]
  };
}

/** Draws several scenes one under the other (the "All environments" view). */
export function stackScenes(scenes: Scene[]): Scene {
  let y = 0;
  const shapes: Shape[] = [];
  for (const s of scenes) {
    for (const sh of s.shapes) {
      shapes.push(
        sh.kind === 'edge'
          ? { ...sh, points: sh.points.map(([px, py]) => [px, py + y] as [number, number]) }
          : { ...sh, y: sh.y + y }
      );
    }
    y += s.height + 20;
  }
  return { name: 'All environments', width: Math.max(0, ...scenes.map((s) => s.width)), height: y, shapes };
}
