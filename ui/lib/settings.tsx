'use client';
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { api, on, type SortKey } from './api';
import { setDisplay } from './format';

export type CustomType = { id: string; name: string; extensions: string[] };
/** A program to run on chosen results; `args` is a template with {path}, {name} and {dir}. */
export type CustomAction = { id: string; name: string; program: string; args: string };
/** What gets indexed. `include` only counts in `folders` mode; the skip flags map to fixed folder-name rules in the backend. */
export type Indexing = { mode: 'all' | 'folders'; include: string[]; exclude: string[]; skipSystem: boolean; skipAppData: boolean; skipDev: boolean; /** more folder or file names to leave out wherever they are */ skipNames: string[] };
/** `hotkeyTarget`: what the global shortcut opens, the small quick search bar or the main window. */
export type General = { startWithWindows: boolean; startMinimized: boolean; closeToTray: boolean; hotkey: string; hotkeyTarget: 'quick' | 'window'; showHidden: boolean; rememberSearches: boolean; nativeChanges: boolean; contentSearch: boolean; /** largest file a search inside files reads, in MB */ contentMaxMb: number; /** extra extensions read as text */ contentExts: string[]; /** also search inside caches, package folders and system folders */ contentNoise: boolean };
/** A saved search is one piece of text: the words and the filters (`report kind:pdf modified:7d`). */
export type SavedSearch = { name: string; query: string };
export type Settings = {
  version: number;
  theme: 'system' | 'light' | 'dark';
  accent: string;
  density: 'compact' | 'comfortable' | 'spacious';
  thumb: number;
  showPreview: boolean;
  columns: { path: boolean; size: boolean; modified: boolean };
  sort: { key: SortKey; desc: boolean };
  hiddenFilters: string[];
  customTypes: CustomType[];
  actions: CustomAction[];
  /** `binary`: 1 KB is 1024 bytes; `decimal`: 1 kB is 1000 bytes */
  sizeUnits: 'binary' | 'decimal';
  /** `full`: date and time; `short`: date only; `relative`: "3 days ago" */
  dateStyle: 'full' | 'short' | 'relative';
  /** size of everything in the main window, in percent */
  uiScale: number;
  /** what a double click on a result does */
  doubleClick: 'open' | 'reveal';
  drives: { removable: boolean; network: boolean; excluded: string[] };
  indexing: Indexing;
  general: General;
  /** The first-run setup was completed; false shows the setup wizard instead of indexing. */
  setupDone: boolean;
  /** Searches that were run, newest first (kept on this PC only, and only while `general.rememberSearches`). */
  history: string[];
  saved: SavedSearch[];
};

export const DEFAULT_ACCENT = '#4f46e5';
export const DEFAULT_INDEXING: Indexing = { mode: 'all', include: [], exclude: [], skipSystem: false, skipAppData: false, skipDev: false, skipNames: [] };
export const DEFAULT_GENERAL: General = { startWithWindows: false, startMinimized: false, closeToTray: false, hotkey: '', hotkeyTarget: 'quick', showHidden: true, rememberSearches: true, nativeChanges: false, contentSearch: false, contentMaxMb: 2, contentExts: [], contentNoise: false };
export const DEFAULT_SETTINGS: Settings = {
  version: 1,
  theme: 'system',
  accent: DEFAULT_ACCENT,
  density: 'comfortable',
  thumb: 20,
  showPreview: false,
  columns: { path: true, size: true, modified: true },
  sort: { key: 'none', desc: false },
  hiddenFilters: [],
  customTypes: [],
  actions: [],
  sizeUnits: 'binary',
  dateStyle: 'full',
  uiScale: 100,
  doubleClick: 'open',
  drives: { removable: true, network: false, excluded: [] },
  indexing: DEFAULT_INDEXING,
  general: DEFAULT_GENERAL,
  setupDone: false,
  history: [],
  saved: [],
};

export const ROW_HEIGHT = { compact: 26, comfortable: 32, spacious: 40 } as const;

type Update = Partial<Settings> | ((s: Settings) => Partial<Settings>);
export type Updater = (u: Update) => void;
/** `adopt` replaces everything with a value the backend produced and drops any save still waiting. */
type Ctx = { settings: Settings; update: Updater; reset: () => void; adopt: (s: Settings) => void };
const SettingsContext = createContext<Ctx | null>(null);

export function useSettings(): Ctx {
  const c = useContext(SettingsContext);
  if (!c) throw new Error('useSettings outside SettingsProvider');
  return c;
}

function hexToRgb(h: string): [number, number, number] {
  const n = parseInt(h.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

/** Apply theme, accent and density to the document. Dark backgrounds get a lightened accent so it stays readable. */
export function applyAppearance(s: Settings) {
  const r = document.documentElement;
  if (s.theme === 'system') delete r.dataset.theme;
  else r.dataset.theme = s.theme;
  r.dataset.density = s.density;
  const dark = s.theme === 'dark' || (s.theme === 'system' && window.matchMedia('(prefers-color-scheme: dark)').matches);
  const [R, G, B] = hexToRgb(s.accent);
  const mix = (c: number) => (dark ? Math.round(c + (255 - c) * 0.3) : c);
  const accent = `rgb(${mix(R)} ${mix(G)} ${mix(B)})`;
  const lum = (0.299 * mix(R) + 0.587 * mix(G) + 0.114 * mix(B)) / 255;
  const st = r.style;
  st.setProperty('--accent', accent);
  st.setProperty('--accent-text', lum > 0.6 ? '#10101a' : '#ffffff');
  st.setProperty('--accent-soft', `color-mix(in srgb, ${accent} ${dark ? 22 : 14}%, transparent)`);
  st.setProperty('--row-hover', `color-mix(in srgb, ${accent} ${dark ? 12 : 7}%, transparent)`);
  st.setProperty('--row-selected', `color-mix(in srgb, ${accent} ${dark ? 26 : 16}%, transparent)`);
  st.setProperty('--row-h', `${ROW_HEIGHT[s.density]}px`);
}

/** Loads settings before rendering children, keeps them in sync with the backend file, saves edits debounced. */
export function SettingsProvider({ children }: { children: React.ReactNode }) {
  const [settings, setSettings] = useState<Settings | null>(null);
  const latest = useRef<Settings>(DEFAULT_SETTINGS);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);

  useEffect(() => {
    let alive = true;
    api.getSettings().then((s) => alive && ((latest.current = s), setSettings(s))).catch(() => alive && setSettings(DEFAULT_SETTINGS));
    const sub = on.settings((s) => {
      // the backend echoes our own saves; only adopt it when nothing newer is waiting to be saved
      if (timer.current === undefined) {
        latest.current = s;
        setSettings(s);
      }
    });
    return () => {
      alive = false;
      void sub.then((u) => u());
    };
  }, []);

  // sizes and dates are formatted while rendering, so the choice has to be in place before the children render
  if (settings) setDisplay(settings);

  useEffect(() => {
    if (!settings) return;
    applyAppearance(settings);
    if (settings.theme !== 'system') return;
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const f = () => applyAppearance(latest.current);
    mq.addEventListener('change', f);
    return () => mq.removeEventListener('change', f);
  }, [settings]);

  const save = useCallback((next: Settings) => {
    clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      timer.current = undefined;
      api.setSettings(latest.current).catch(() => {});
    }, 350);
    latest.current = next;
    setSettings(next);
  }, []);

  const update = useCallback(
    (u: Update) => save({ ...latest.current, ...(typeof u === 'function' ? u(latest.current) : u) }),
    [save],
  );
  // appearance and view go back to defaults; what the user chose to index, their drives, file types and behavior stay
  const reset = useCallback(() => {
    const { customTypes, actions, drives, indexing, general, setupDone, history, saved } = latest.current;
    save({ ...DEFAULT_SETTINGS, customTypes, actions, drives, indexing, general, setupDone, history, saved });
  }, [save]);
  const adopt = useCallback((s: Settings) => {
    clearTimeout(timer.current);
    timer.current = undefined;
    latest.current = s;
    setSettings(s);
  }, []);
  const value = useMemo(() => (settings ? { settings, update, reset, adopt } : null), [settings, update, reset, adopt]);

  if (!value) return null;
  return <SettingsContext.Provider value={value}>{children}</SettingsContext.Provider>;
}
