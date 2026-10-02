const UNITS = ['B', 'KB', 'MB', 'GB', 'TB'];
const UNITS_DECIMAL = ['B', 'kB', 'MB', 'GB', 'TB'];

/** How sizes and dates are shown: set from the settings, read while rendering. */
let display = { sizeUnits: 'binary', dateStyle: 'full' };
export function setDisplay(d: { sizeUnits?: string; dateStyle?: string }) {
  display = { sizeUnits: d.sizeUnits ?? display.sizeUnits, dateStyle: d.dateStyle ?? display.dateStyle };
}

export function formatSize(n: number): string {
  const base = display.sizeUnits === 'decimal' ? 1000 : 1024;
  const units = display.sizeUnits === 'decimal' ? UNITS_DECIMAL : UNITS;
  if (n < base) return `${n} B`;
  let i = 0;
  let v = n;
  while (v >= base && i < units.length - 1) {
    v /= base;
    i++;
  }
  return `${v >= 100 ? v.toFixed(0) : v.toFixed(1)} ${units[i]}`;
}

const dateFmt = new Intl.DateTimeFormat(undefined, { year: 'numeric', month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });

const dayFmt = new Intl.DateTimeFormat(undefined, { year: 'numeric', month: 'short', day: 'numeric' });

/** The full date and time, whatever the setting says. */
const formatFull = (ms: number) => (ms > 0 ? dateFmt.format(new Date(ms)) : '');

/** A date as the settings ask: full, date only, or relative. */
export function formatDate(ms: number): string {
  if (ms <= 0) return '';
  if (display.dateStyle === 'short') return dayFmt.format(new Date(ms));
  if (display.dateStyle === 'relative') return formatAgo(ms);
  return formatFull(ms);
}

export const formatInt = (n: number) => n.toLocaleString();

/** "just now", "5 min ago", "3 hours ago", "2 days ago"; the full date once it is more than 30 days old. */
export function formatAgo(ms: number, now = Date.now()): string {
  if (ms <= 0) return '';
  const s = (now - ms) / 1000;
  if (s < 0 || s >= 30 * 86400) return formatFull(ms);
  if (s < 60) return 'just now';
  const [n, unit] = s < 3600 ? [Math.floor(s / 60), 'min'] : s < 86400 ? [Math.floor(s / 3600), 'hour'] : [Math.floor(s / 86400), 'day'];
  return `${n} ${unit}${unit !== 'min' && n !== 1 ? 's' : ''} ago`;
}

/** A long path with the middle left out, keeping the drive and the last folders, which is what people recognise. */
export function elidePath(path: string, max: number): string {
  if (path.length <= max) return path;
  const parts = path.split('\\');
  if (parts.length < 3) return path;
  let tail = '';
  for (let i = parts.length - 1; i > 0; i--) {
    const next = tail ? `${parts[i]}\\${tail}` : parts[i];
    if (parts[0].length + 3 + next.length > max && tail) break;
    tail = next;
  }
  return `${parts[0]}\\…\\${tail}`;
}

/** Cut `text` into pieces and mark the parts that equal one of `terms`, ignoring case. */
export function highlight(text: string, terms: string[]): { t: string; hit: boolean }[] {
  const ts = terms.filter(Boolean).map((t) => t.toLowerCase());
  const lower = text.toLowerCase();
  const marks = new Array<boolean>(text.length).fill(false);
  for (const t of ts) {
    for (let i = lower.indexOf(t); i >= 0; i = lower.indexOf(t, i + t.length)) marks.fill(true, i, i + t.length);
  }
  const out: { t: string; hit: boolean }[] = [];
  for (let i = 0; i < text.length; i++) {
    if (out.length && out[out.length - 1].hit === marks[i]) out[out.length - 1].t += text[i];
    else out.push({ t: text[i], hit: marks[i] });
  }
  return out;
}
