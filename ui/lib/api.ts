import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { mock, MOCK } from './mock';
import type { Settings } from './settings';

export type Status =
  | { state: 'starting' }
  | { state: 'needsElevation' }
  | { state: 'scanning'; volume: string; done: number; total: number; volumesDone: number; volumesTotal: number }
  | { state: 'ready'; records: number; indexMb: number; scanSecs: number; volumes: string[] }
  | { state: 'rebaselining'; reason: string }
  | { state: 'error'; message: string };

export type Row = { name: string; path: string; size: number; modified: number; isDir: boolean; kind: number };
export type SortKey = 'none' | 'name' | 'path' | 'size' | 'modified';
export type SearchReply = { seq: number; rows: Row[]; known: number; complete: boolean; elapsedMs: number };
export type AppInfo = { name: string; version: string; elevated: boolean };
export type SearchArgs = {
  query: string;
  kinds: number;
  exts: string[];
  sort: SortKey;
  desc: boolean;
  minSize?: number;
  maxSize?: number;
  afterMs?: number;
  beforeMs?: number;
};
export type DupFile = { path: string; size: number; modified: number; newest: boolean };
export type DupGroup = { name: string; wasted: number; files: DupFile[] };
export type DupReply = { seq: number; groups: DupGroup[]; totalGroups: number; totalFiles: number; totalWasted: number; elapsedMs: number };
export type TrashReply = { trashed: number; freed: number; failed: { group: number; file: number; error: string }[] };
export type VerifyReply = { hashes: (string | null)[]; identical: boolean };
export type ExtStat = { ext: string; count: number; bytes: number };
export type SettingsInfo = { path: string; portable: boolean };
export type VolumeInfo = {
  letter: string;
  label: string;
  fs: string;
  kind: 'fixed' | 'removable' | 'network';
  method: 'mft' | 'walk';
  state: 'pending' | 'scanning' | 'ready' | 'error' | 'off';
  files: number;
  message: string;
};

export const PAGE = 100;

/** Must match buster_core::kind. */
export const KIND = { other: 0, folder: 1, image: 2, video: 3, audio: 4, pdf: 5, word: 6, excel: 7, powerpoint: 8, text: 9, archive: 10, app: 11 } as const;

const real = {
  appInfo: () => invoke<AppInfo>('app_info'),
  status: () => invoke<Status>('get_status'),
  search: (a: SearchArgs) =>
    invoke<SearchReply>('search', {
      query: a.query,
      filters: { kinds: a.kinds, exts: a.exts, minSize: a.minSize, maxSize: a.maxSize, afterMs: a.afterMs, beforeMs: a.beforeMs },
      sort: a.sort,
      desc: a.desc,
      limit: PAGE,
    }),
  findDuplicates: (bySize: boolean, minSize: number, includeAll: boolean) => invoke<DupReply>('find_duplicates', { bySize, minSize, includeAll }),
  verifyDuplicates: (seq: number, group: number) => invoke<VerifyReply>('verify_duplicates', { seq, group }),
  trashDuplicates: (seq: number, items: { group: number; file: number }[]) => invoke<TrashReply>('trash_duplicates', { seq, items }),
  dupReveal: (seq: number, group: number, file: number) => invoke<void>('dup_reveal', { seq, group, file }),
  dupOpen: (seq: number, group: number, file: number) => invoke<void>('dup_open', { seq, group, file }),
  page: (seq: number, offset: number) => invoke<Row[]>('search_page', { seq, offset, limit: PAGE }),
  reveal: (seq: number, pos: number) => invoke<void>('reveal', { seq, pos }),
  open: (seq: number, pos: number) => invoke<void>('open_item', { seq, pos }),
  relaunchElevated: () => invoke<void>('relaunch_elevated'),
  extensionStats: () => invoke<ExtStat[]>('extension_stats'),
  getVolumes: () => invoke<VolumeInfo[]>('get_volumes'),
  getSettings: () => invoke<Settings>('get_settings'),
  setSettings: (settings: Settings) => invoke<Settings>('set_settings', { settings }),
  settingsInfo: () => invoke<SettingsInfo>('settings_info'),
  openSettingsFolder: () => invoke<void>('open_settings_folder'),
  reindex: () => invoke<void>('reindex'),
  openLink: (id: 'docs' | 'issue' | 'releases') => invoke<void>('open_link', { id }),
};

export const api: typeof real = MOCK ? mock.api : real;

/** Push channels from the backend; no polling anywhere in the UI. */
export const on = MOCK
  ? mock.on
  : {
      status: (f: (s: Status) => void): Promise<UnlistenFn> => listen<Status>('engine-status', (e) => f(e.payload)),
      count: (f: (c: { seq: number; total: number }) => void): Promise<UnlistenFn> => listen<{ seq: number; total: number }>('search-count', (e) => f(e.payload)),
      indexChanged: (f: () => void): Promise<UnlistenFn> => listen('index-changed', () => f()),
      volumes: (f: (v: VolumeInfo[]) => void): Promise<UnlistenFn> => listen<VolumeInfo[]>('volumes-changed', (e) => f(e.payload)),
      menu: (f: (id: string) => void): Promise<UnlistenFn> => listen<string>('menu', (e) => f(e.payload)),
      settings: (f: (s: Settings) => void): Promise<UnlistenFn> => listen<Settings>('settings-changed', (e) => f(e.payload)),
    };

const BUCKETS = [48, 96, 128, 192, 256, 384, 512];

/** Thumbnail URL for a row of the current search. Sizes snap to buckets so Ctrl+scroll does not refetch on every step. */
export function thumbUrl(seq: number, pos: number, cssPx: number): string {
  const want = cssPx * (typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1);
  const px = BUCKETS.find((b) => b >= want) ?? 512;
  if (MOCK) return mock.thumb(seq, pos, px);
  return `http://bthumb.localhost/${seq}/${pos}/${px}`;
}
