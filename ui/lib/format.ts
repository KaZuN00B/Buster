const UNITS = ['B', 'KB', 'MB', 'GB', 'TB'];

export function formatSize(n: number): string {
  if (n < 1024) return `${n} B`;
  let i = 0;
  let v = n;
  while (v >= 1024 && i < UNITS.length - 1) {
    v /= 1024;
    i++;
  }
  return `${v >= 100 ? v.toFixed(0) : v.toFixed(1)} ${UNITS[i]}`;
}

const dateFmt = new Intl.DateTimeFormat(undefined, { year: 'numeric', month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });

export function formatDate(ms: number): string {
  return ms > 0 ? dateFmt.format(new Date(ms)) : '';
}

export const formatInt = (n: number) => n.toLocaleString();
