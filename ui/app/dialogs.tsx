'use client';
import { Plus, Search, Trash2, X } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { api, on, type AppInfo, type ExtStat, type SettingsInfo, type VolumeInfo } from '../lib/api';
import { formatInt, formatSize } from '../lib/format';
import { useSettings, type CustomAction, type CustomType } from '../lib/settings';
import { Row } from './controls';
import { AppearancePanel, DrivesPanel, GeneralPanel, IndexingPanel, ViewPanel, WeightMap } from './prefs';

export const BUILTIN_FILTERS = [
  ['folders', 'Folders'],
  ['photos', 'Photos'],
  ['videos', 'Videos'],
  ['audio', 'Audio'],
  ['pdf', 'PDF'],
  ['word', 'Word'],
  ['excel', 'Excel'],
  ['ppt', 'PowerPoint'],
  ['code', 'Text & code'],
  ['archives', 'Archives'],
  ['apps', 'Apps'],
] as const;

export function Modal({ title, onClose, children, wide, tall }: { title: string; onClose: () => void; children: React.ReactNode; wide?: boolean; tall?: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose; // parents pass a fresh closure every render; never re-run the effect (it would steal focus)
  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === 'Escape' && (e.stopPropagation(), close.current());
    window.addEventListener('keydown', k, true);
    if (!ref.current?.contains(document.activeElement)) ref.current?.focus();
    return () => window.removeEventListener('keydown', k, true);
  }, []);
  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className={'modal glass' + (wide ? ' wide' : '') + (tall ? ' tall' : '')} role="dialog" aria-modal="true" aria-label={title} ref={ref} tabIndex={-1}>
        <div className="mhead">
          <h2>{title}</h2>
          <button className="iconbtn" onClick={onClose} aria-label="Close">
            <X size={16} />
          </button>
        </div>
        <div className="mbody">{children}</div>
      </div>
    </div>
  );
}

export type Tab = 'appearance' | 'view' | 'types' | 'actions' | 'indexing' | 'drives' | 'general' | 'data';

export function SettingsDialog({ onClose, onTypes, onSetup, initial = 'appearance' }: { onClose: () => void; onTypes: () => void; onSetup: () => void; initial?: Tab }) {
  const { settings: s, update, reset } = useSettings();
  const [tab, setTab] = useState<Tab>(initial);
  const [vols, setVols] = useState<VolumeInfo[]>([]);
  useEffect(() => {
    void api.getVolumes().then(setVols);
    const sub = on.volumes(setVols);
    return () => void sub.then((u) => u());
  }, []);
  const [info, setInfo] = useState<SettingsInfo | null>(null);
  useEffect(() => void api.settingsInfo().then(setInfo), []);
  // Folder rules rescan every drive, so they are applied with a button instead of on every click.
  const [idraft, setIdraft] = useState(s.indexing);
  const idirty = JSON.stringify(idraft) !== JSON.stringify(s.indexing);
  const noFolders = idraft.mode === 'folders' && idraft.include.length === 0;

  const setType = (id: string, p: Partial<CustomType>) => update((c) => ({ customTypes: c.customTypes.map((t) => (t.id === id ? { ...t, ...p } : t)) }));
  const addType = () => update((c) => ({ customTypes: [...c.customTypes, { id: `c${Date.now().toString(36)}`, name: 'My type', extensions: ['ext'] }] }));

  const setAction = (id: string, p: Partial<CustomAction>) => update((c) => ({ actions: c.actions.map((a) => (a.id === id ? { ...a, ...p } : a)) }));
  const addAction = () => update((c) => ({ actions: [...c.actions, { id: `a${Date.now().toString(36)}`, name: 'My action', program: '', args: '{path}' }] }));

  return (
    <Modal title="Settings" onClose={onClose} wide tall>
      <div className="tabs" role="tablist">
        {(
          [
            ['appearance', 'Appearance'],
            ['view', 'View'],
            ['types', 'File types'],
            ['actions', 'Actions'],
            ['indexing', 'Indexing'],
            ['drives', 'Drives'],
            ['general', 'General'],
            ['data', 'Data'],
          ] as const
        ).map(([id, text]) => (
          <button key={id} role="tab" aria-selected={tab === id} className={tab === id ? 'on' : ''} onClick={() => setTab(id)}>
            {text}
            {id === 'indexing' && idirty && ' •'}
          </button>
        ))}
      </div>

      {tab === 'appearance' && <AppearancePanel s={s} update={update} />}
      {tab === 'view' && <ViewPanel s={s} update={update} />}

      {tab === 'types' && (
        <>
          <Row label="Built-in filters" hint="Untick the ones you do not want as buttons. Files of every type are always listed.">
            <div className="checks wrap">
              {BUILTIN_FILTERS.map(([id, text]) => (
                <label key={id}>
                  <input
                    type="checkbox"
                    checked={!s.hiddenFilters.includes(id)}
                    onChange={(e) => update({ hiddenFilters: e.target.checked ? s.hiddenFilters.filter((x) => x !== id) : [...s.hiddenFilters, id] })}
                  />
                  {text}
                </label>
              ))}
            </div>
          </Row>
          <div className="shead">
            <div>
              <div className="slabel">Your file types</div>
              <div className="shint">A name and a list of extensions. Each becomes a filter button.</div>
            </div>
            <div className="sbtns">
              <button className="btn small ghost" onClick={onTypes}>
                Browse all file types…
              </button>
              <button className="btn small" onClick={addType}>
                <Plus size={14} /> New type
              </button>
            </div>
          </div>
          {s.customTypes.length === 0 && <p className="shint">No custom types yet. Try “Browse all file types” to pick extensions from your own files.</p>}
          {s.customTypes.map((t) => (
            <div key={t.id} className="trow">
              <input className="tin" value={t.name} maxLength={40} onChange={(e) => setType(t.id, { name: e.target.value })} aria-label="Type name" />
              <input
                className="tin grow"
                defaultValue={t.extensions.join(', ')}
                onBlur={(e) => setType(t.id, { extensions: e.target.value.split(/[\s,;]+/).filter(Boolean) })}
                placeholder="epub, mobi, azw3"
                aria-label="Extensions"
              />
              <button className="iconbtn" onClick={() => update((c) => ({ customTypes: c.customTypes.filter((x) => x.id !== t.id) }))} aria-label={`Delete ${t.name}`}>
                <Trash2 size={15} />
              </button>
            </div>
          ))}
        </>
      )}

      {tab === 'actions' && (
        <>
          <div className="shead">
            <div>
              <div className="slabel">Your actions</div>
              <div className="shint">
                A program Buster starts for the files you choose, from the right-click menu. In the arguments, {'{path}'} is the full path, {'{name}'} the file name, {'{dir}'} its folder and {'{line}'} the line a search inside files found its text on (1 otherwise); put quotes around words that belong together.
                It runs once per file, for up to 10 files at a time.
              </div>
            </div>
            <div className="sbtns">
              <button className="btn small" onClick={addAction}>
                <Plus size={14} /> New action
              </button>
            </div>
          </div>
          {s.actions.length === 0 && <p className="shint">No actions yet. Example: name “Edit in VS Code”, program code, arguments -g {'{path}'}:{'{line}'}.</p>}
          {s.actions.map((a) => (
            <div key={a.id} className="trow">
              <input className="tin" value={a.name} maxLength={40} onChange={(e) => setAction(a.id, { name: e.target.value })} aria-label="Action name" />
              <input className="tin grow" value={a.program} maxLength={260} onChange={(e) => setAction(a.id, { program: e.target.value })} placeholder="Program, such as code or C:\Tools\tool.exe" aria-label="Program" />
              <input className="tin grow" value={a.args} maxLength={500} onChange={(e) => setAction(a.id, { args: e.target.value })} placeholder="{path}" aria-label="Arguments" />
              <button className="iconbtn" onClick={() => update((c) => ({ actions: c.actions.filter((x) => x.id !== a.id) }))} aria-label={`Delete ${a.name}`}>
                <Trash2 size={15} />
              </button>
            </div>
          ))}
        </>
      )}

      {tab === 'indexing' && (
        <>
          <IndexingPanel value={idraft} onChange={setIdraft} />
          <WeightMap excluded={idraft.exclude} onExclude={(p) => setIdraft({ ...idraft, exclude: [...idraft.exclude, p] })} />
          <div className="applybar">
            <span className="shint">{idirty ? (noFolders ? 'Add at least one folder, or choose Everything.' : 'Buster re-indexes after you apply.') : 'These rules are in use.'}</span>
            <button className="btn small ghost" disabled={!idirty} onClick={() => setIdraft(s.indexing)}>
              Discard
            </button>
            <button className="btn small" disabled={!idirty || noFolders} onClick={() => update({ indexing: idraft })}>
              Apply and re-index
            </button>
          </div>
        </>
      )}

      {tab === 'drives' && <DrivesPanel s={s} update={update} vols={vols} />}
      {tab === 'general' && <GeneralPanel s={s} update={update} live />}

      {tab === 'data' && (
        <>
          <Row label="Settings file" hint={info?.portable ? 'Portable mode: stored next to Buster.exe.' : 'Plain JSON you can edit or back up. Create a file named portable.flag next to Buster.exe to keep settings there instead.'}>
            <code className="path">{info?.path ?? '…'}</code>
            <button className="btn small ghost" onClick={() => api.openSettingsFolder()}>
              Open folder
            </button>
          </Row>
          <Row label="Saved index" hint="Buster saves its index here when it closes, so the next start is instant.">
            <code className="path">{info?.cache ?? '…'}</code>
          </Row>
          <Row label="Setup wizard" hint="Choose again what to index, which drives, the look and the behavior.">
            <button className="btn small ghost" onClick={onSetup}>
              Run setup wizard…
            </button>
          </Row>
          <Row label="Index" hint="Rebuild the file index from scratch. Normally not needed; Buster updates itself live.">
            <button className="btn small ghost" onClick={() => api.reindex().then(onClose)}>
              Re-index now
            </button>
          </Row>
          <Row label="Reset" hint="Restores appearance and view options. Your file types, folders and drives are kept.">
            <button className="btn small ghost" onClick={reset}>
              Reset to defaults
            </button>
          </Row>
        </>
      )}
    </Modal>
  );
}

export function FileTypesDialog({ onClose, onShow }: { onClose: () => void; onShow: (ext: string) => void }) {
  const { update } = useSettings();
  const [stats, setStats] = useState<ExtStat[] | null>(null);
  const [q, setQ] = useState('');
  const [by, setBy] = useState<'count' | 'bytes' | 'ext'>('count');
  const [picked, setPicked] = useState<string[]>([]);
  const [name, setName] = useState('');
  useEffect(() => void api.extensionStats().then(setStats), []);

  const rows = useMemo(() => {
    const f = (stats ?? []).filter((r) => r.ext.includes(q.trim().toLowerCase().replace(/^\./, '')));
    return [...f].sort((a, b) => (by === 'ext' ? a.ext.localeCompare(b.ext) : b[by] - a[by]));
  }, [stats, q, by]);
  const totals = useMemo(() => (stats ?? []).reduce((t, r) => ({ files: t.files + r.count, bytes: t.bytes + r.bytes }), { files: 0, bytes: 0 }), [stats]);

  const create = () => {
    if (!name.trim() || picked.length === 0) return;
    update((c) => ({ customTypes: [...c.customTypes, { id: `c${Date.now().toString(36)}`, name: name.trim(), extensions: picked }] }));
    onClose();
  };

  return (
    <Modal title="File types" onClose={onClose} wide>
      {!stats ? (
        <p className="shint">Reading your index…</p>
      ) : (
        <>
          <p className="shint">
            {formatInt(stats.length)} different types · {formatInt(totals.files)} files · {formatSize(totals.bytes)}. Tick several extensions to group them into your own type.
          </p>
          <div className="tsearch">
            <Search size={15} />
            <input placeholder="Filter extensions" value={q} onChange={(e) => setQ(e.target.value)} aria-label="Filter extensions" autoFocus />
          </div>
          <div className="ttable">
            <div className="thead">
              <span />
              <button onClick={() => setBy('ext')}>Type{by === 'ext' ? ' ▾' : ''}</button>
              <button className="num" onClick={() => setBy('count')}>
                Files{by === 'count' ? ' ▾' : ''}
              </button>
              <button className="num" onClick={() => setBy('bytes')}>
                Total size{by === 'bytes' ? ' ▾' : ''}
              </button>
              <span />
            </div>
            <div className="tbody">
              {rows.slice(0, 600).map((r) => (
                <div key={r.ext} className="tr">
                  <input
                    type="checkbox"
                    checked={picked.includes(r.ext)}
                    disabled={!r.ext}
                    onChange={(e) => setPicked((p) => (e.target.checked ? [...p, r.ext] : p.filter((x) => x !== r.ext)))}
                    aria-label={`Select ${r.ext || 'no extension'}`}
                  />
                  <span>{r.ext ? `.${r.ext}` : '(no extension)'}</span>
                  <span className="num">{formatInt(r.count)}</span>
                  <span className="num">{formatSize(r.bytes)}</span>
                  <button className="link" disabled={!r.ext} onClick={() => (onShow(r.ext), onClose())}>
                    Show
                  </button>
                </div>
              ))}
              {rows.length > 600 && <p className="shint">Showing the first 600 of {formatInt(rows.length)}. Use the filter to narrow down.</p>}
            </div>
          </div>
          <div className="tfoot">
            <input className="tin" placeholder="Name for a new type" value={name} maxLength={40} onChange={(e) => setName(e.target.value)} aria-label="New type name" />
            <button className="btn small" disabled={!name.trim() || picked.length === 0} onClick={create}>
              Create type from {picked.length} selected
            </button>
          </div>
        </>
      )}
    </Modal>
  );
}

export function AboutDialog({ onClose }: { onClose: () => void }) {
  const [info, setInfo] = useState<AppInfo | null>(null);
  useEffect(() => void api.appInfo().then(setInfo), []);
  return (
    <Modal title="About Buster" onClose={onClose}>
      <div className="about">
        {/* eslint-disable-next-line @next/next/no-img-element */}
        <img src="/buster-mark.svg" alt="" width={64} height={64} />
        <h3>Buster {info?.version}</h3>
        <p>Instant file search for Windows. Reads the NTFS master file table directly and stays current from the change journal.</p>
        <p className="shint">MIT License · © 2026 KaZuN00B · Runs entirely on your computer.</p>
        <div className="sbtns">
          <button className="btn small ghost" onClick={() => api.openLink('docs')}>
            Documentation
          </button>
          <button className="btn small ghost" onClick={() => api.openLink('issue')}>
            Report an issue
          </button>
          <button className="btn small ghost" onClick={() => api.openLink('releases')}>
            Check for updates
          </button>
        </div>
      </div>
    </Modal>
  );
}

const SHORTCUTS: [string, string][] = [
  ['Type in the search box', 'Search as you type'],
  ['Enter', 'Open the selected file (first result if none)'],
  ['Ctrl + Enter', 'Show in Explorer'],
  ['Ctrl + Shift + C', 'Copy the path'],
  ['Arrow keys', 'Move the selection'],
  ['Esc', 'Clear the search'],
  ['Ctrl + F', 'Focus the search box'],
  ['Ctrl + mouse wheel', 'Resize thumbnails (Explorer style)'],
  ['Ctrl + + / Ctrl + - / Ctrl + 0', 'Larger / smaller / reset thumbnails'],
  ['Ctrl + P', 'Preview pane'],
  ['Ctrl + T', 'File types'],
  ['Ctrl + ,', 'Settings'],
  ['Ctrl + Shift + R', 'Re-index now'],
];

export function ShortcutsDialog({ onClose }: { onClose: () => void }) {
  return (
    <Modal title="Keyboard shortcuts" onClose={onClose}>
      <table className="keys">
        <tbody>
          {SHORTCUTS.map(([k, d]) => (
            <tr key={k}>
              <td>
                <kbd>{k}</kbd>
              </td>
              <td>{d}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </Modal>
  );
}
