// Writes scenes as a Visio drawing (.vsdx), one page per scene. No Visio is needed to write it.
// A .vsdx is a zip of XML parts (https://learn.microsoft.com/office/client-developer/visio/introduction-to-the-visio-file-formatvsdx).

import { Scene, SEdge, Shape } from './scene';

const PX = 100; // scene pixels in an inch
const MAIN = 'http://schemas.microsoft.com/office/visio/2012/main';
const REL = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships';
const VREL = 'http://schemas.microsoft.com/visio/2010/relationships';
const HEAD = '<?xml version="1.0" encoding="utf-8"?>\n';

const BEGIN = '_WALKGLUE(BegTrigger,EndTrigger,WalkPreference)';
const END = '_WALKGLUE(EndTrigger,BegTrigger,WalkPreference)';

/** Text for XML. Characters XML cannot hold are dropped. */
function esc(s: string): string {
  return s
    .replace(/[^\t\n\r\u0020-\uD7FF\uE000-\uFFFD\u{10000}-\u{10FFFF}]/gu, '')
    .replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]!);
}

const cell = (n: string, v: string | number, f?: string) =>
  `<Cell N="${n}" V="${v}"${f ? ` F="${f}"` : ''}/>`;
const inch = (px: number) => +(px / PX).toFixed(4);

/** Position of a box whose top left is (x, y) inside a container `height` pixels tall. */
function xform(x: number, y: number, w: number, h: number, height: number): string {
  return (
    cell('PinX', inch(x + w / 2)) + cell('PinY', inch(height - y - h / 2)) + cell('Width', inch(w)) +
    cell('Height', inch(h)) + cell('LocPinX', inch(w / 2)) + cell('LocPinY', inch(h / 2))
  );
}

function outline(): string {
  const rows = [[0, 0], [1, 0], [1, 1], [0, 1], [0, 0]]
    .map(([x, y], i) => `<Row T="${i ? 'RelLineTo' : 'RelMoveTo'}" IX="${i + 1}">${cell('X', x)}${cell('Y', y)}</Row>`)
    .join('');
  return `<Section N="Geometry" IX="0">${rows}</Section>`;
}

function paint(fill?: string, stroke?: string, weight = 1, dashed = false): string {
  return (
    (fill ? cell('FillForegnd', fill) + cell('FillPattern', 1) : cell('FillPattern', 0)) +
    (stroke ? cell('LineColor', stroke) + cell('LineWeight', +(weight / 72).toFixed(5)) + cell('LinePattern', dashed ? 2 : 1) : cell('LinePattern', 0))
  );
}

function textFormat(size: number, align: 'left' | 'center' | 'right', bold = false, color = '#000000', valign = 1): string {
  return (
    cell('VerticalAlign', valign) +
    `<Section N="Character"><Row IX="0">${cell('Font', 'Segoe UI')}${cell('Color', color)}${cell('Style', bold ? 1 : 0)}${cell('Size', +(size / 72).toFixed(5))}</Row></Section>` +
    `<Section N="Paragraph"><Row IX="0">${cell('HorzAlign', { left: 0, center: 1, right: 2 }[align])}</Row></Section>`
  );
}

interface Page {
  xml: string;
  images: string[];
}

function pageXml(scene: Scene): Page {
  let nextId = 1;
  const images: string[] = [];
  const connects: string[] = [];
  const nodeIds = new Map<string, number>();
  const out: string[] = [];

  const rid = (icon: string) => {
    if (!images.includes(icon)) images.push(icon);
    return `rId${images.indexOf(icon) + 1}`;
  };
  const box = (x: number, y: number, w: number, h: number, height: number, style: string, text = '') =>
    `<Shape ID="${nextId++}" Type="Shape">${xform(x, y, w, h, height)}${style}${outline()}${text ? `<Text>${esc(text)}</Text>` : ''}</Shape>`;
  const picture = (x: number, y: number, w: number, h: number, height: number, icon: string) =>
    `<Shape ID="${nextId++}" Type="Foreign">${xform(x, y, w, h, height)}${cell('ImgOffsetX', 0)}${cell('ImgOffsetY', 0)}${cell('ImgWidth', inch(w))}${cell('ImgHeight', inch(h))}${cell('LinePattern', 0)}${cell('FillPattern', 0)}` +
    `<ForeignData ForeignType="Bitmap" CompressionType="PNG"><Rel r:id="${rid(icon)}"/></ForeignData></Shape>`;

  const edge = (e: SEdge) => {
    const id = nextId++;
    const pts = e.points.map(([x, y]) => [inch(x), inch(scene.height - y)]);
    const [bx, by] = pts[0];
    const [ex, ey] = pts[pts.length - 1];
    const rows = pts
      .map(([x, y], i) => `<Row T="${i ? 'LineTo' : 'MoveTo'}" IX="${i + 1}">${cell('X', +(x - bx).toFixed(4))}${cell('Y', +(y - by).toFixed(4))}</Row>`)
      .join('');
    const from = e.from === undefined ? undefined : nodeIds.get(e.from);
    const to = e.to === undefined ? undefined : nodeIds.get(e.to);
    let glue = '';
    if (from && to) {
      glue = cell('BegTrigger', 2, `_XFTRIGGER(Sheet.${from}!EventXFMod)`) + cell('EndTrigger', 2, `_XFTRIGGER(Sheet.${to}!EventXFMod)`);
      connects.push(
        `<Connect FromSheet="${id}" FromCell="BeginX" FromPart="9" ToSheet="${from}" ToCell="PinX" ToPart="3"/>`,
        `<Connect FromSheet="${id}" FromCell="EndX" FromPart="12" ToSheet="${to}" ToCell="PinX" ToPart="3"/>`
      );
    }
    let label = '';
    if (e.label) {
      // Centre the label on the longest part of the line.
      let best = 0;
      let length = -1;
      for (let i = 1; i < pts.length; i++) {
        const l = Math.abs(pts[i][0] - pts[i - 1][0]) + Math.abs(pts[i][1] - pts[i - 1][1]);
        if (l > length) [best, length] = [i, l];
      }
      label =
        cell('TxtPinX', +((pts[best][0] + pts[best - 1][0]) / 2 - bx).toFixed(4)) +
        cell('TxtPinY', +((pts[best][1] + pts[best - 1][1]) / 2 - by).toFixed(4)) +
        cell('TxtWidth', 0.7) + cell('TxtHeight', 0.2) + cell('TxtLocPinX', 0.35) + cell('TxtLocPinY', 0.1) +
        cell('TextBkgnd', 2);
    }
    const w = +(ex - bx).toFixed(4);
    const h = +(ey - by).toFixed(4);
    return (
      `<Shape ID="${id}" Type="Shape">` +
      cell('PinX', +((bx + ex) / 2).toFixed(4), 'GUARD((BeginX+EndX)/2)') + cell('PinY', +((by + ey) / 2).toFixed(4), 'GUARD((BeginY+EndY)/2)') +
      cell('Width', w, 'GUARD(EndX-BeginX)') + cell('Height', h, 'GUARD(EndY-BeginY)') +
      cell('LocPinX', +(w / 2).toFixed(4), 'GUARD(Width*0.5)') + cell('LocPinY', +(h / 2).toFixed(4), 'GUARD(Height*0.5)') +
      // _WALKGLUE is what keeps an end on its shape when the shape moves.
      cell('BeginX', bx, glue && BEGIN) + cell('BeginY', by, glue && BEGIN) + cell('EndX', ex, glue && END) + cell('EndY', ey, glue && END) +
      cell('ObjType', 2) + cell('ShapeRouteStyle', 1) + cell('ConLineRouteExt', 1) + glue +
      paint(undefined, '#000000', 1, e.dashed) + cell('EndArrow', 4) + (e.bothEnds ? cell('BeginArrow', 4) : '') + label +
      (e.label ? textFormat(9, 'center') : '') +
      `<Section N="Geometry" IX="0">${cell('NoFill', 1)}${rows}</Section>` +
      (e.label ? `<Text>${esc(e.label)}</Text>` : '') +
      '</Shape>'
    );
  };

  const draw = (s: Shape): string => {
    const H = scene.height;
    switch (s.kind) {
      case 'rect':
        return box(s.x, s.y, s.w, s.h, H, paint(s.fill, s.stroke, s.weight, s.dashed));
      case 'text':
        return box(s.x, s.y, s.w, s.h, H, paint() + textFormat(s.size, s.align, s.bold, s.color), s.text);
      case 'icon':
        return picture(s.x, s.y, s.w, s.h, H, s.icon);
      case 'node': {
        const id = nextId++;
        nodeIds.set(s.id, id);
        const line = s.status === 'needs-input' ? '#d63939' : '#d6d6d6';
        const card = box(0, 0, s.w, s.h, s.h, paint('#ffffff', line, 0.75, s.status === 'assumed') + textFormat(9, 'center', false, '#000000', 2), s.lines.join('\n'));
        const icon = picture((s.w - 52) / 2, 14, 52, 52, s.h, s.icon);
        return `<Shape ID="${id}" Type="Group">${xform(s.x, s.y, s.w, s.h, H)}<Shapes>${card}${icon}</Shapes></Shape>`;
      }
      case 'edge':
        return edge(s);
    }
  };

  for (const s of scene.shapes) out.push(draw(s));
  return {
    images,
    xml:
      `${HEAD}<PageContents xmlns="${MAIN}" xmlns:r="${REL}" xml:space="preserve"><Shapes>${out.join('')}</Shapes>` +
      `${connects.length ? `<Connects>${connects.join('')}</Connects>` : ''}</PageContents>`
  };
}

const rels = (items: [string, string, string][]) =>
  `${HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">` +
  items.map(([id, type, target]) => `<Relationship Id="${id}" Type="${type}" Target="${target}"/>`).join('') +
  '</Relationships>';

/** `icons` holds the PNG of every icon the scenes use. */
export function buildVsdx(scenes: Scene[], icons: Map<string, Uint8Array>): Uint8Array {
  const files: [string, Uint8Array][] = [];
  const add = (name: string, text: string) => files.push([name, new TextEncoder().encode(text)]);
  const pages = scenes.map(pageXml);
  const media = Array.from(new Set(pages.flatMap((p) => p.images)));

  add(
    '[Content_Types].xml',
    `${HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">` +
      '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' +
      '<Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/>' +
      '<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>' +
      '<Override PartName="/visio/windows.xml" ContentType="application/vnd.ms-visio.windows+xml"/>' +
      '<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>' +
      pages.map((_, i) => `<Override PartName="/visio/pages/page${i + 1}.xml" ContentType="application/vnd.ms-visio.page+xml"/>`).join('') +
      '</Types>'
  );
  add('_rels/.rels', rels([['rId1', `${VREL}/document`, 'visio/document.xml']]));
  add('visio/document.xml', `${HEAD}<VisioDocument xmlns="${MAIN}" xmlns:r="${REL}"/>`);
  add('visio/_rels/document.xml.rels', rels([['rId1', `${VREL}/pages`, 'pages/pages.xml'], ['rId2', `${VREL}/windows`, 'windows.xml']]));
  // Visio refuses a file without this part, even empty.
  add('visio/windows.xml', `${HEAD}<Windows xmlns="${MAIN}" xmlns:r="${REL}"/>`);
  const used = new Set<string>();
  add(
    'visio/pages/pages.xml',
    `${HEAD}<Pages xmlns="${MAIN}" xmlns:r="${REL}">` +
      scenes
        .map((s, i) => {
          // Visio page names are short and must differ.
          let name = s.name.slice(0, 28) || `Page ${i + 1}`;
          while (used.has(name.toLowerCase())) name = `${name} ${i + 1}`;
          used.add(name.toLowerCase());
          return (
            `<Page ID="${i}" Name="${esc(name)}" NameU="${esc(name)}"><PageSheet>${cell('PageWidth', inch(s.width))}${cell('PageHeight', inch(s.height))}` +
            // Print the whole drawing on one sheet.
            `${cell('OnPage', 1)}${cell('PagesX', 1)}${cell('PagesY', 1)}${cell('PrintPageOrientation', s.width > s.height ? 2 : 1)}</PageSheet>` +
            `<Rel r:id="rId${i + 1}"/></Page>`
          );
        })
        .join('') +
      '</Pages>'
  );
  add('visio/pages/_rels/pages.xml.rels', rels(scenes.map((_, i) => [`rId${i + 1}`, `${VREL}/page`, `page${i + 1}.xml`])));
  pages.forEach((p, i) => {
    add(`visio/pages/page${i + 1}.xml`, p.xml);
    add(
      `visio/pages/_rels/page${i + 1}.xml.rels`,
      rels(p.images.map((icon, j) => [`rId${j + 1}`, `${REL}/image`, `../media/${icon}.png`]))
    );
  });
  for (const icon of media) files.push([`visio/media/${icon}.png`, icons.get(icon)!]);
  return zip(files);
}

const CRC = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});

function crc32(data: Uint8Array): number {
  let c = 0xffffffff;
  for (const b of data) c = CRC[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

/** A zip with stored (not compressed) entries. */
function zip(files: [string, Uint8Array][]): Uint8Array {
  const parts: Uint8Array[] = [];
  const directory: Uint8Array[] = [];
  let offset = 0;
  const record = (size: number, fill: (v: DataView) => void, tail: Uint8Array) => {
    const bytes = new Uint8Array(size + tail.length);
    fill(new DataView(bytes.buffer));
    bytes.set(tail, size);
    return bytes;
  };
  for (const [name, data] of files) {
    const n = new TextEncoder().encode(name);
    const crc = crc32(data);
    // Version 20, UTF-8 names, stored, dated 1980-01-01.
    const common = (v: DataView, at: number) => {
      v.setUint16(at, 20, true);
      v.setUint16(at + 2, 0x0800, true);
      v.setUint16(at + 8, 0x21, true);
      v.setUint32(at + 10, crc, true);
      v.setUint32(at + 14, data.length, true);
      v.setUint32(at + 18, data.length, true);
      v.setUint16(at + 22, n.length, true);
    };
    const local = record(30, (v) => { v.setUint32(0, 0x04034b50, true); common(v, 4); }, n);
    directory.push(record(46, (v) => { v.setUint32(0, 0x02014b50, true); v.setUint16(4, 20, true); common(v, 6); v.setUint32(42, offset, true); }, n));
    parts.push(local, data);
    offset += local.length + data.length;
  }
  const size = directory.reduce((a, d) => a + d.length, 0);
  const end = record(22, (v) => {
    v.setUint32(0, 0x06054b50, true);
    v.setUint16(8, files.length, true);
    v.setUint16(10, files.length, true);
    v.setUint32(12, size, true);
    v.setUint32(16, offset, true);
  }, new Uint8Array());
  const all = [...parts, ...directory, end];
  const out = new Uint8Array(all.reduce((a, p) => a + p.length, 0));
  let at = 0;
  for (const p of all) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}
