import type { VolumeInfo } from './api';
import type { Settings } from './settings';

/**
 * What the user's folder rules and drive choices leave out, as short phrases. Used where "why is my file not here?"
 * matters: the status bar and the empty search result. Network drives count only when one is connected.
 */
export function describeRules(s: Settings, vols: VolumeInfo[] = []): string[] {
  const i = s.indexing;
  const n = (k: number, what: string) => `${k} ${what}${k === 1 ? '' : 's'}`;
  const out: string[] = [];
  if (i.mode === 'folders') out.push(`everything outside ${n(i.include.length, 'chosen folder')}`);
  if (i.skipSystem) out.push('Windows and program files');
  if (i.skipAppData) out.push('AppData');
  if (i.skipDev) out.push('developer folders (node_modules, .git ...)');
  if (i.exclude.length) out.push(n(i.exclude.length, 'excluded folder'));
  if (s.drives.excluded.length) out.push(`drive${s.drives.excluded.length === 1 ? '' : 's'} ${s.drives.excluded.map((l) => `${l}:`).join(' ')}`);
  if (!s.drives.removable && vols.some((v) => v.kind === 'removable')) out.push('removable drives');
  if (!s.drives.network && vols.some((v) => v.kind === 'network')) out.push('network drives');
  return out;
}
