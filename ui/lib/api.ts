import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { mock, MOCK } from './mock';
import type { Settings } from './settings';

export type Status =
  | { state: 'starting' }
  /** First run: the engine waits until the setup wizard is finished. */
  | { state: 'setup' }
  | { state: 'needsElevation' }
  | { state: 'scanning'; volume: string; done: number; total: number; volumesDone: number; volumesTotal: number }
  | { state: 'ready'; records: number; indexMb: number; scanSecs: number; volumes: string[]; fromCache: boolean }
  | { state: 'rebaselining'; reason: string }
  | { state: 'error'; message: string };

export type Row = { name: string; path: string; size: number; modified: number; isDir: boolean; kind: number; /** search inside files: the line where the text was found */ snippet?: string; /** the line number of that line, and how often the first text occurs in the file */ snippetLine?: number; matchCount?: number };
export type SortKey = 'none' | 'name' | 'path' | 'size' | 'modified' | 'relevance';
export type SearchReply = { seq: number; rows: Row[]; known: number; complete: boolean; elapsedMs: number; problem?: string | null };
export type AppInfo = { name: string; version: string; elevated: boolean };
/** Everything that restricts a search besides its text. Attribute fields are raw file attribute bits. */
export type SearchFilters = {
  kinds: number;
  exts: string[];
  minSize?: number;
  maxSize?: number;
  /** Modified and created bounds, Unix milliseconds. */
  afterMs?: number;
  beforeMs?: number;
  createdAfterMs?: number;
  createdBeforeMs?: number;
  attrAll?: number;
  attrAny?: number;
  attrNone?: number;
  /** Texts a file must contain (search inside files). */
  content?: string[];
  hideHidden?: boolean;
};
export type SearchArgs = SearchFilters & { query: string; sort: SortKey; desc: boolean };
export type ExportReply = { count: number; truncated: boolean; file: string | null };
export type QuickReply = { seq: number; rows: Row[]; known: number; complete: boolean };
/** Where the matches of a search are: biggest folders (full path, count), kinds (see KIND) and years of the last change. */
export type FacetsReply = { total: number; folders: [string, number][]; kinds: [number, number][]; years: [number, number][] };
export type DupFile = { path: string; size: number; modified: number; newest: boolean };
export type DupGroup = { name: string; wasted: number; files: DupFile[] };
export type DupReply = { seq: number; groups: DupGroup[]; totalGroups: number; totalFiles: number; totalWasted: number; elapsedMs: number };
export type TrashReply = { trashed: number; freed: number; failed: { group: number; file: number; error: string }[] };
export type VerifyReply = { hashes: (string | null)[]; identical: boolean };
export type Explain = { state: 'indexed' | 'skipped' | 'missing' | 'pending' | 'unknown' | 'invalid'; message: string };
export type ContentProgress = { seq: number; searched: number; total: number; matches: number; finished: boolean };
export type LogEntry = { atMs: number; text: string };
/** The background service that lets the window run without administrator rights. */
export type ServiceInfo = { installed: boolean; running: boolean; path: string; elevated: boolean; thisCopy: boolean };
export type LibItem = { name: string; path: string; isDir: boolean; exists: boolean };
export type Library = { pinned: LibItem[]; recent: LibItem[] };
export type ExtStat = { ext: string; count: number; bytes: number };
export type SettingsInfo = { path: string; portable: boolean; cache: string };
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

export type DriveInfo = Pick<VolumeInfo, 'letter' | 'label' | 'fs' | 'kind'>;

export const PAGE = 100;

/** Must match buster_core::kind. */
export const KIND = { other: 0, folder: 1, image: 2, video: 3, audio: 4, pdf: 5, word: 6, excel: 7, powerpoint: 8, text: 9, archive: 10, app: 11 } as const;

const wire = (a: SearchFilters) => ({
  kinds: a.kinds,
  exts: a.exts,
  minSize: a.minSize,
  maxSize: a.maxSize,
  afterMs: a.afterMs,
  beforeMs: a.beforeMs,
  createdAfterMs: a.createdAfterMs,
  createdBeforeMs: a.createdBeforeMs,
  attrAll: a.attrAll,
  attrAny: a.attrAny,
  attrNone: a.attrNone,
  hideHidden: a.hideHidden,
  content: a.content,
});

const real = {
  appInfo: () => invoke<AppInfo>('app_info'),
  status: () => invoke<Status>('get_status'),
  search: (a: SearchArgs) => invoke<SearchReply>('search', { query: a.query, filters: wire(a), sort: a.sort, desc: a.desc, limit: PAGE }),
  /** How many files each query would match, without changing the current search. */
  probe: (variants: { query: string; filters: SearchFilters }[]) => invoke<number[]>('probe', { variants: variants.map((v) => ({ query: v.query, filters: wire(v.filters) })) }),
  /** Copy chosen rows of the current search: the files themselves, their paths or their names. */
  copySelection: (seq: number, positions: number[], kind: 'files' | 'paths' | 'names') => invoke<number>('copy_selection', { seq, positions, kind }),
  /** Every result (up to 200,000) as paths or CSV, to the clipboard or to a file chosen in a save dialog. */
  exportResults: (seq: number, format: 'paths' | 'csv', target: 'clipboard' | 'file') => invoke<ExportReply>('export_results', { seq, format, target }),
  facets: (query: string, f: SearchFilters) => invoke<FacetsReply>('facets', { query, filters: wire(f) }),
  quickSearch: (query: string, f: SearchFilters) => invoke<QuickReply>('quick_search', { query, filters: wire(f) }),
  quickAct: (seq: number, pos: number, action: 'open' | 'reveal') => invoke<void>('quick_act', { seq, pos, action }),
  quickTake: () => invoke<string | null>('quick_take'),
  quickHide: () => invoke<void>('quick_hide'),
  quickResize: (height: number) => invoke<void>('quick_resize', { height }),
  quickToMain: (query: string) => invoke<void>('quick_to_main', { query }),
  findDuplicates: (bySize: boolean, minSize: number, includeAll: boolean) => invoke<DupReply>('find_duplicates', { bySize, minSize, includeAll }),
  verifyDuplicates: (seq: number, group: number) => invoke<VerifyReply>('verify_duplicates', { seq, group }),
  trashDuplicates: (seq: number, items: { group: number; file: number }[]) => invoke<TrashReply>('trash_duplicates', { seq, items }),
  dupReveal: (seq: number, group: number, file: number) => invoke<void>('dup_reveal', { seq, group, file }),
  dupOpen: (seq: number, group: number, file: number) => invoke<void>('dup_open', { seq, group, file }),
  page: (seq: number, offset: number) => invoke<Row[]>('search_page', { seq, offset, limit: PAGE }),
  reveal: (seq: number, pos: number) => invoke<void>('reveal', { seq, pos }),
  open: (seq: number, pos: number) => invoke<void>('open_item', { seq, pos }),
  relaunchElevated: () => invoke<void>('relaunch_elevated'),
  serviceInfo: () => invoke<ServiceInfo>('service_info'),
  /** Install or remove the background service (one Windows permission prompt). */
  serviceSetup: (install: boolean) => invoke<ServiceInfo>('service_setup', { install }),
  extensionStats: () => invoke<ExtStat[]>('extension_stats'),
  getVolumes: () => invoke<VolumeInfo[]>('get_volumes'),
  listDrives: () => invoke<DriveInfo[]>('list_drives'),
  knownFolders: () => invoke<[string, string][]>('known_folders'),
  pickFolder: (title: string) => invoke<string | null>('pick_folder', { title }),
  finishSetup: (settings: Settings) => invoke<Settings>('finish_setup', { settings }),
  applyAutostart: (enable: boolean, minimized: boolean) => invoke<void>('apply_autostart', { enable, minimized }),
  applyHotkey: (hotkey: string) => invoke<void>('apply_hotkey', { hotkey }),
  getSettings: () => invoke<Settings>('get_settings'),
  setSettings: (settings: Settings) => invoke<Settings>('set_settings', { settings }),
  settingsInfo: () => invoke<SettingsInfo>('settings_info'),
  openSettingsFolder: () => invoke<void>('open_settings_folder'),
  reindex: () => invoke<void>('reindex'),
  /** Why a path is or is not found. */
  explainPath: (path: string) => invoke<Explain>('explain_path', { path }),
  activityLog: () => invoke<LogEntry[]>('activity_log'),
  pinSelection: (seq: number, positions: number[]) => invoke<number>('pin_selection', { seq, positions }),
  shellMenu: (seq: number, positions: number[], extended = false) => invoke<void>('shell_menu', { seq, positions, extended }),
  stopContent: () => invoke<void>('stop_content'),
  /** The start of a text file for the preview pane; null for folders, binary files and files that are not on this PC. */
  previewText: (seq: number, pos: number) => invoke<{ text: string; truncated: boolean } | null>('preview_text', { seq, pos }),
  /** Run a custom action on the chosen rows; resolves with how many programs were started. */
  /** Rename the row; resolves with the new path. Needs Settings, General, Rename and delete files. */
  renameItem: (seq: number, pos: number, name: string) => invoke<string>('rename_item', { seq, pos, name }),
  /** Move the rows to the Recycle Bin. */
  trashItems: (seq: number, positions: number[]) => invoke<{ trashed: number; failed: string[] }>('trash_items', { seq, positions }),
  /** Drag the rows out of the window (the shell's own drag; resolves when the button is released). */
  dragOut: (seq: number, positions: number[]) => invoke<boolean>('drag_out', { seq, positions }),
  runAction: (seq: number, positions: number[], id: string) => invoke<number>('run_action', { seq, positions, id }),
  libraryList: () => invoke<Library>('library_list'),
  libraryOpen: (kind: 'pinned' | 'recent', index: number, action: 'open' | 'reveal') => invoke<void>('library_open', { kind, index, action }),
  libraryUnpin: (index: number) => invoke<void>('library_unpin', { index }),
  libraryClearRecent: () => invoke<void>('library_clear_recent'),
  /** The folders that hold the most indexed files: [path, count]. */
  folderWeights: () => invoke<[string, number][]>('folder_weights'),
  getPaused: () => invoke<boolean>('get_paused'),
  setPaused: (paused: boolean) => invoke<void>('set_paused', { paused }),
  openLink: (id: 'docs' | 'issue' | 'releases') => invoke<void>('open_link', { id }),
};

export const api: typeof real = MOCK ? mock.api : real;

/** Push channels from the backend; no polling anywhere in the UI. */
export const on = MOCK
  ? mock.on
  : {
      status: (f: (s: Status) => void): Promise<UnlistenFn> => listen<Status>('engine-status', (e) => f(e.payload)),
      count: (f: (c: { seq: number; total: number }) => void): Promise<UnlistenFn> => listen<{ seq: number; total: number }>('search-count', (e) => f(e.payload)),
      /** A search inside files is reading: how far it is and how many files matched so far. */
      contentProgress: (f: (p: ContentProgress) => void): Promise<UnlistenFn> => listen<ContentProgress>('content-progress', (e) => f(e.payload)),
      indexChanged: (f: () => void): Promise<UnlistenFn> => listen('index-changed', () => f()),
      volumes: (f: (v: VolumeInfo[]) => void): Promise<UnlistenFn> => listen<VolumeInfo[]>('volumes-changed', (e) => f(e.payload)),
      menu: (f: (id: string) => void): Promise<UnlistenFn> => listen<string>('menu', (e) => f(e.payload)),
      settings: (f: (s: Settings) => void): Promise<UnlistenFn> => listen<Settings>('settings-changed', (e) => f(e.payload)),
      paused: (f: (p: boolean) => void): Promise<UnlistenFn> => listen<boolean>('paused', (e) => f(e.payload)),
      /** The quick search bar was shown (again). */
      quickShow: (f: () => void): Promise<UnlistenFn> => listen('quick-show', () => f()),
      /** The quick bar asked the main window to continue with this query. */
      runQuery: (f: (q: string) => void): Promise<UnlistenFn> => listen<string>('run-query', (e) => f(e.payload)),
    };

const BUCKETS = [48, 96, 128, 192, 256, 384, 512];

/** Thumbnail URL for a row of the current search. Sizes snap to buckets so Ctrl+scroll does not refetch on every step. */
export function thumbUrl(seq: number, pos: number, cssPx: number): string {
  const want = cssPx * (typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1);
  const px = BUCKETS.find((b) => b >= want) ?? 512;
  if (MOCK) return mock.thumb(seq, pos, px);
  return `http://bthumb.localhost/${seq}/${pos}/${px}`;
}
