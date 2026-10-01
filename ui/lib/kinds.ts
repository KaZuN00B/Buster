import { KIND, type SearchFilters } from './api';
import type { Parsed } from './tokens';

/** Type filter id (the Type dropdown, and `kind:` in the search box) to the file kinds it covers. */
export const FILTER_KINDS = {
  folders: [KIND.folder],
  photos: [KIND.image],
  videos: [KIND.video],
  audio: [KIND.audio],
  pdf: [KIND.pdf],
  word: [KIND.word],
  excel: [KIND.excel],
  ppt: [KIND.powerpoint],
  code: [KIND.text],
  archives: [KIND.archive],
  apps: [KIND.app],
} as const;

/** Bit mask of kinds for a list of type filter ids; unknown ids are ignored. */
export const kindMask = (ids: Iterable<string>): number => {
  let m = 0;
  for (const id of ids) for (const k of FILTER_KINDS[id as keyof typeof FILTER_KINDS] ?? []) m |= 1 << k;
  return m;
};

const lower = (a?: number, b?: number) => (a === undefined ? b : b === undefined ? a : Math.max(a, b));
const upper = (a?: number, b?: number) => (a === undefined ? b : b === undefined ? a : Math.min(a, b));

/**
 * The filters the typed tokens ask for, combined with `base` (what the dropdowns already chose): types add up,
 * every other limit must hold at once.
 */
export function tokenFilters(p: Parsed, base: Partial<SearchFilters> = {}): SearchFilters {
  return {
    kinds: (base.kinds ?? 0) | kindMask(p.kinds),
    exts: [...new Set([...(base.exts ?? []), ...p.exts])],
    minSize: lower(base.minSize, p.minSize),
    maxSize: upper(base.maxSize, p.maxSize),
    afterMs: lower(base.afterMs, p.afterMs),
    beforeMs: upper(base.beforeMs, p.beforeMs),
    createdAfterMs: p.createdAfterMs,
    createdBeforeMs: p.createdBeforeMs,
    attrAll: p.attrAll || undefined,
    attrAny: p.attrAny || undefined,
    attrNone: p.attrNone || undefined,
    hideHidden: base.hideHidden,
    content: p.content.length ? p.content : undefined,
  };
}
