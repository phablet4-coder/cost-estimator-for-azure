// UI smoke check for the Cost Estimator for Azure desktop app.
//
// Start a DEBUG build with the DevTools port, then run this from any folder:
//   cd apps/azure-pricing
//   AZPRICE_DEVTOOLS_PORT=9333 ./src-tauri/target/debug/azure-pricing.exe &
//   node ../../scripts/ui-smoke.mjs [port] [screenshot-folder]
//
// It prices docs/examples/sample-hub-spoke.json through the app's own backend (live API plus cache),
// checks every line is priced except the one the sample leaves blank on purpose, and saves a
// screenshot of each page. Release builds never open the port, so this only works on debug builds.
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const port = Number(process.argv[2] || 9333);
const outDir = process.argv[3] || '.';
const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const sample = JSON.parse(readFileSync(join(root, 'docs/examples/sample-hub-spoke.json'), 'utf8'));

async function connect() {
  for (let i = 0; i < 60; i++) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      const page = list.find((t) => t.type === 'page');
      if (page) return page.webSocketDebuggerUrl;
    } catch {}
    await new Promise((r) => setTimeout(r, 500));
  }
  throw new Error(`No app page on port ${port}. Start a debug build with AZPRICE_DEVTOOLS_PORT=${port}.`);
}

const ws = new WebSocket(await connect());
await new Promise((r, j) => ((ws.onopen = r), (ws.onerror = j)));
let seq = 0;
const waiting = new Map();
ws.onmessage = (m) => {
  const d = JSON.parse(m.data);
  if (d.id && waiting.has(d.id)) waiting.get(d.id)(d), waiting.delete(d.id);
};
const send = (method, params = {}) =>
  new Promise((r) => {
    const id = ++seq;
    waiting.set(id, r);
    ws.send(JSON.stringify({ id, method, params }));
  });
const evaluate = async (expression) => {
  const d = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
  if (d.result?.exceptionDetails) throw new Error(JSON.stringify(d.result.exceptionDetails).slice(0, 500));
  return d.result?.result?.value;
};
const shot = async (name) => {
  await send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 1000, deviceScaleFactor: 1, mobile: false });
  const d = await send('Page.captureScreenshot', { format: 'png' });
  writeFileSync(join(outDir, name), Buffer.from(d.result.data, 'base64'));
};

let failed = 0;
const check = (ok, msg) => {
  console.log(`${ok ? 'PASS' : 'FAIL'}  ${msg}`);
  if (!ok) failed++;
};

const priced = await evaluate(
  `window.__TAURI_INTERNALS__.invoke('price', { estimate: ${JSON.stringify(sample)}, refresh: false })`
);
const t = priced.result.totals;
const errors = priced.result.lines.filter((l) => l.error);
check(priced.result.lines.length > 30, `sample expands to ${priced.result.lines.length} lines`);
check(errors.length === 1 && /GB ingested/.test(errors[0].error), `only the intentional blank is unpriced (${errors.length} error lines)`);
check(Number(t.monthly) > 5000 && Number(t.monthly) < 12000, `monthly total ${t.monthly} is in the expected range`);
check(Object.keys(t.byEnvironment).sort().join() === 'Nonprod,Prod', 'totals split into Prod and Nonprod');
const fw = priced.result.lines.find((l) => l.environment === 'Prod' && l.region === 'eastus2' && l.label === 'Firewall Premium deployment');
check(fw && Number(fw.monthly) === 1277.5, `Prod firewall Premium = 1.75 x 730 = 1277.50 (got ${fw?.monthly})`);

// Cheapest Log Analytics tier (task 020), live API: 4,500 GB a month is 148 GB a day, so the
// 100 GB/day commitment tier wins: 4500 / 100 = 45 units x 196 = 8,820.00 (official calculator: $8,820.00).
const la = await evaluate(
  `window.__TAURI_INTERNALS__.invoke('price', { estimate: ${JSON.stringify({ ...sample, resources: [{ ...sample.resources.find((r) => r.kind === 'log-analytics'), params: { gbPerMonth: '4500' } }] })}, refresh: false })`
);
check(la.result.lines.length === 1 && /100 GB\/day/.test(la.result.lines[0].label) && Number(la.result.totals.monthly) === 8820, `Log Analytics 4,500 GB picks the 100 GB/day tier = 8820 (got ${la.result.lines[0]?.label}: ${la.result.totals.monthly})`);

// Retention (task 025), live API: 3,000 GB a month kept 90 days, 365 in total.
// 72000 x 59 / 730 GB x 0.12 = 698.30 analytics; 72000 x 275 / 730 GB x 0.02 = 542.47 long-term.
const ret = await evaluate(
  `window.__TAURI_INTERNALS__.invoke('price', { estimate: ${JSON.stringify({ ...sample, resources: [{ ...sample.resources.find((r) => r.kind === 'log-analytics'), params: { gbPerMonth: '3000', pricingTier: 'Pay-as-you-go', retentionDays: '90', totalRetentionDays: '365' } }] })}, refresh: false })`
);
const retLines = ret.result.lines.slice(1).map((l) => Number(l.monthly).toFixed(2));
check(ret.result.totals.errorCount === 0 && retLines.join() === '698.30,542.47', `Log Analytics retention 90 / 365 days = 698.30 + 542.47 (got ${retLines.join(' + ')}, ${ret.result.totals.errorCount} errors)`);

// Compare (task 019): two temporary saved copies of the sample, B with the Prod East US 2
// firewall on Standard. Premium 1.75/h vs Standard 1.25/h x 730 = -365. Both are deleted afterwards.
const copyA = { ...sample, id: 'smoke-compare-a', name: 'Smoke compare A' };
const copyB = JSON.parse(JSON.stringify({ ...sample, id: 'smoke-compare-b', name: 'Smoke compare B' }));
const fwB = copyB.resources.find((r) => r.kind === 'firewall' && r.environment === 'Prod' && r.region === 'eastus2');
fwB.params.tier = 'Standard';
const inv = (cmd, args) => evaluate(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)})`);
await inv('save_estimate', { estimate: copyA, lastTotal: '' });
await inv('save_estimate', { estimate: copyB, lastTotal: '' });
try {
  const cmp = await inv('compare_estimates', { aId: copyA.id, bId: copyB.id });
  check(Number(cmp.delta) === -365, `compare: Premium to Standard saves 365.00 a month (got ${cmp.delta})`);
  check(cmp.resources.length === 1 && cmp.resources[0].changes.join() === 'tier: Premium -> Standard', `compare: only the firewall differs (${cmp.resources.length} resource(s))`);
} finally {
  await inv('delete_estimate', { id: copyA.id });
  await inv('delete_estimate', { id: copyB.id });
}

// Template import (task 022): the test ARM template, and a one-file Bicep compiled by the local CLI.
const armText = readFileSync(new URL('../crates/azprice-core/tests/templates/handwritten.json', import.meta.url), 'utf8');
const arm = await inv('import_template', { name: 'Smoke ARM', text: armText, format: 'arm', params: '{"parameters": {"vmCount": {"value": 2}}}', region: 'eastus2', idSeed: 'smoke-arm' });
const armVm = arm.estimate.resources.find((r) => r.kind === 'vm');
check(armVm?.quantity === 2 && armVm.params.sku === 'Standard_D4s_v5', `template import: ARM copy loop, parameters file sets 2 D4s v5 VMs (got ${armVm?.quantity} ${armVm?.params.sku})`);
const bicepText = "param location string = resourceGroup().location\nresource fw 'Microsoft.Network/azureFirewalls@2023-09-01' = {\n  name: 'fw'\n  location: location\n  properties: { sku: { name: 'AZFW_VNet', tier: 'Standard' } }\n}\n";
const bic = await inv('import_template', { name: 'Smoke Bicep', text: bicepText, format: 'bicep', params: '', region: 'eastus2', idSeed: 'smoke-bicep' }).catch((e) => ({ error: String(e?.message || e) }));
if (bic.error?.includes('Bicep CLI not found')) {
  console.log('SKIP  template import: Bicep (no Bicep CLI on this PC; the Docker tests compile Bicep)');
} else {
  const bicFw = bic.estimate?.resources.find((r) => r.kind === 'firewall');
  check(bicFw?.params.tier === 'Standard' && bicFw.region === 'eastus2', `template import: Bicep compiled and read (got ${bicFw?.params.tier} in ${bicFw?.region} ${bic.error || ''})`);
}

mkdirSync(outDir, { recursive: true });
await evaluate(`localStorage.setItem('azprice.draft', JSON.stringify({ est: ${JSON.stringify(sample)}, dirty: true })); location.reload(); true`);
await new Promise((r) => setTimeout(r, 4000));
for (const [label, file, pageTitle = label] of [
  ['Estimate', 'ui-estimate.png'],
  ['Network Diagram', 'ui-diagram.png'],
  ['Import Design', 'ui-import.png'],
  ['Price Explorer', 'ui-explorer.png'],
  ['Saved Estimates', 'ui-library.png'],
  ['Compare', 'ui-compare.png', 'Compare Estimates'],
  ['Help & Accuracy', 'ui-help.png']
]) {
  const found = await evaluate(
    `(() => { const b = Array.from(document.querySelectorAll('.nav-link')).find(x => x.textContent.trim().startsWith(${JSON.stringify(label)})); if (b) b.click(); return !!b; })()`
  );
  await new Promise((r) => setTimeout(r, 1500));
  const title = await evaluate(`document.querySelector('.page-title')?.textContent`);
  check(found && title === pageTitle, `page "${label}" opens`);
  await shot(file);
}
ws.close();
console.log(failed ? `${failed} check(s) failed` : 'All checks passed');
process.exit(failed ? 1 : 0);
