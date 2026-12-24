// Display only. Money is added up in Rust (Decimal); here it is only rounded for the screen.

const usd = new Intl.NumberFormat('en-US', { style: 'currency', currency: 'USD', minimumFractionDigits: 2 });
const usdPrecise = new Intl.NumberFormat('en-US', {
  style: 'currency',
  currency: 'USD',
  minimumFractionDigits: 2,
  maximumFractionDigits: 6
});

const DECIMAL_RE = /^-?\d+(?:\.\d+)?$/;

export function money(v: string | null | undefined): string {
  if (v === null || v === undefined || v === '') return '—';
  const s = v.trim();
  if (!DECIMAL_RE.test(s)) return v;
  // ES2023 Intl.NumberFormat accepts decimal strings directly without IEEE 754 float coercion.
  return usd.format(s as unknown as number);
}

export function unitMoney(v: string | null | undefined): string {
  if (v === null || v === undefined || v === '') return '—';
  const s = v.trim();
  if (!DECIMAL_RE.test(s)) return v;
  return usdPrecise.format(s as unknown as number);
}

export function num(v: string | number): string {
  const n = Number(v);
  return Number.isFinite(n) ? n.toLocaleString('en-US', { maximumFractionDigits: 4 }) : String(v);
}

export function newId(prefix: string): string {
  return `${prefix}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`;
}

export function nowIso(): string {
  return new Date().toISOString();
}

export function shortDate(iso: string): string {
  if (!iso) return '';
  const d = new Date(iso);
  return Number.isNaN(d.getTime())
    ? iso
    : d.toLocaleString(undefined, {
        month: 'short',
        day: 'numeric',
        year: 'numeric',
        hour: 'numeric',
        minute: '2-digit'
      });
}

export function slugify(s: string): string {
  return (
    String(s || 'estimate')
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-|-$/g, '')
      .slice(0, 60) || 'estimate'
  );
}

export function downloadText(filename: string, text: string, mime = 'text/plain;charset=utf-8'): void {
  downloadBlob(filename, new Blob([text], { type: mime }));
}

export function downloadBlob(filename: string, blob: Blob): void {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = filename;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}
