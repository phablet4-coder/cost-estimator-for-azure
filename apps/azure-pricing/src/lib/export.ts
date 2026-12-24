import { Estimate, EstimateResult } from '../types';
import { money, unitMoney, num } from './format';
import { regionName } from '../data/regions';

function csvCell(v: string | number | null | undefined): string {
  // One line per cell. Excel with a ";" list separator splits at ; or tab, so guard there too.
  const s = (v === null || v === undefined ? '' : String(v)).replace(/[\r\n]+/g, ' ').replace(/([;\t])(?=[\s"]*[=+\-@])/g, "$1'");
  // Guard against spreadsheet formula injection while preserving plain negative numbers (e.g. -42.50).
  const isPlainNumber = /^-?\d+(?:\.\d+)?$/.test(s.trim());
  const safe = !isPlainNumber && /^\s*[=+\-@]|^[\t\r]/.test(s) ? `'${s}` : s;
  return /[",\r\n]/.test(safe) ? `"${safe.replace(/"/g, '""')}"` : safe;
}

function mdCell(v: string | number | null | undefined): string {
  // Imported text must show as text: no links, images, HTML or extra table cells.
  return String(v ?? '')
    .replace(/[\r\n]+/g, ' ')
    .replace(/[\\`*_\[\]<>|#]/g, '\\$&');
}

export function estimateCsv(result: EstimateResult): string {
  const head = [
    'Environment',
    'Region',
    'Resource',
    'Kind',
    'Line',
    'Service',
    'Product',
    'SKU',
    'Meter',
    'Meter ID',
    'Unit',
    'Unit price (USD)',
    'Usage',
    'Quantity',
    'Commitment',
    'Monthly (USD)',
    'Price effective',
    'Note',
    'Error'
  ];
  const rows = result.lines.map((l) =>
    [
      l.environment,
      l.region,
      l.resourceName,
      l.kind,
      l.label,
      l.serviceName,
      l.productName,
      l.skuName,
      l.meterName,
      l.meterId,
      l.unitOfMeasure,
      l.unitPrice ?? '',
      l.usage,
      l.multiplier,
      l.commitment,
      l.monthly,
      l.effectiveDate,
      l.note,
      l.error ?? ''
    ]
      .map(csvCell)
      .join(',')
  );
  // UTF-8 BOM ensures Excel on Windows opens symbols and currency cleanly.
  return '\uFEFF' + [head.join(','), ...rows].join('\r\n');
}

export function estimateMarkdown(est: Estimate, result: EstimateResult | null): string {
  const out: string[] = [`# ${mdCell(est.name)}`, ''];
  if (est.description) out.push(mdCell(est.description), '');
  out.push(
    `Prices: Azure Retail Prices API, list prices in USD, 730 hours a month. Generated ${new Date().toLocaleString()}.`,
    ''
  );
  if (result) {
    out.push(`**Total: ${money(result.totals.monthly)} a month**`, '');
    out.push('| Environment | Region | Monthly |', '| --- | --- | ---: |');
    for (const [env, regions] of Object.entries(result.totals.byEnvironmentRegion)) {
      for (const [reg, v] of Object.entries(regions)) out.push(`| ${mdCell(env)} | ${mdCell(regionName(reg))} | ${money(v)} |`);
    }
    out.push('');
    const envs = Array.from(new Set(result.lines.map((l) => l.environment || '(none)')));
    for (const env of envs) {
      out.push(
        `## ${mdCell(env)}`,
        '',
        '| Resource | Line | Region | Unit price | Usage | Qty | Monthly |',
        '| --- | --- | --- | ---: | ---: | ---: | ---: |'
      );
      for (const l of result.lines.filter((x) => (x.environment || '(none)') === env)) {
        const cost = l.error ? `⚠ ${mdCell(l.error)}` : money(l.monthly);
        out.push(
          `| ${mdCell(l.resourceName)} | ${mdCell(l.label)} | ${mdCell(regionName(l.region))} | ${unitMoney(l.unitPrice)} / ${mdCell(l.unitOfMeasure)} | ${num(l.usage)} | ${num(l.multiplier)} | ${cost} |`
        );
      }
      out.push('');
    }
  }
  const open = est.questions.filter((q) => !q.answer);
  if (open.length) {
    out.push('## Open questions', '');
    for (const q of open) out.push(`- ${mdCell(q.text)}`);
    out.push('');
  }
  const refs = est.resources.flatMap((r) => r.learnRefs);
  if (refs.length) {
    out.push('## Microsoft Learn references', '');
    const seen = new Set<string>();
    for (const r of refs) {
      if (!/^https:\/\//i.test(r.url) || /[\s<>()]/.test(r.url) || seen.has(r.url)) continue;
      seen.add(r.url);
      out.push(`- [${mdCell(r.title)}](${r.url})`);
    }
  }
  return out.join('\n');
}

function esc(s: string): string {
  return s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!);
}

export function printEstimate(est: Estimate, result: EstimateResult): void {
  const sheet = document.getElementById('printSheet');
  if (!sheet) return;
  const rows = result.lines
    .map(
      (l) =>
        `<tr><td>${esc(l.environment)}</td><td>${esc(regionName(l.region))}</td><td>${esc(l.resourceName)}</td><td>${esc(
          l.label
        )}</td><td>${esc(unitMoney(l.unitPrice))} / ${esc(l.unitOfMeasure)}</td><td style="text-align:right">${esc(
          num(l.usage)
        )}</td><td style="text-align:right">${esc(num(l.multiplier))}</td><td style="text-align:right">${
          l.error ? `⚠ ${esc(l.error)}` : esc(money(l.monthly))
        }</td></tr>`
    )
    .join('');
  const envRows = Object.entries(result.totals.byEnvironmentRegion)
    .flatMap(([env, regs]) =>
      Object.entries(regs).map(
        ([reg, v]) =>
          `<tr><td>${esc(env)}</td><td>${esc(regionName(reg))}</td><td style="text-align:right">${esc(money(v))}</td></tr>`
      )
    )
    .join('');
  sheet.innerHTML = `<h1>${esc(est.name)}</h1>
    <div class="print-meta">Azure Retail Prices API list prices (USD), 730 hours a month. Printed ${esc(new Date().toLocaleString())}.
    Total <strong>${esc(money(result.totals.monthly))}</strong> a month.</div>
    <table><thead><tr><th>Environment</th><th>Region</th><th>Monthly</th></tr></thead><tbody>${envRows}</tbody></table>
    <table><thead><tr><th>Env</th><th>Region</th><th>Resource</th><th>Line</th><th>Unit price</th><th>Usage</th><th>Qty</th><th>Monthly</th></tr></thead><tbody>${rows}</tbody></table>`;
  window.print();
}
