'use client';
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { api, on, type SortKey } from './api';

export type CustomType = { id: string; name: string; extensions: string[] };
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
  drives: { removable: boolean; network: boolean; excluded: string[] };
};

export const DEFAULT_ACCENT = '#4f46e5';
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
  drives: { removable: true, network: false, excluded: [] },
};

export const ROW_HEIGHT = { compact: 26, comfortable: 32, spacious: 40 } as const;

type Update = Partial<Settings> | ((s: Settings) => Partial<Settings>);
type Ctx = { settings: Settings; update: (u: Update) => void; reset: () => void };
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
  const reset = useCallback(() => save({ ...DEFAULT_SETTINGS, customTypes: latest.current.customTypes }), [save]);
  const value = useMemo(() => (settings ? { settings, update, reset } : null), [settings, update, reset]);

  if (!value) return null;
  return <SettingsContext.Provider value={value}>{children}</SettingsContext.Provider>;
}
