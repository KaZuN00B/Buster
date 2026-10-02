'use client';
import { useEffect, useState } from 'react';
import { api, type DriveInfo, type ServiceInfo, type VolumeInfo } from '../lib/api';
import { formatInt } from '../lib/format';
import { DEFAULT_ACCENT, type General, type Indexing, type Settings, type Updater } from '../lib/settings';
import { Choice, FolderList, Row, Seg, Switch, Tick } from './controls';

/** The option panels behind the Settings dialog tabs and the setup wizard steps. Each edits a Settings value through `update`. */

type P = { s: Settings; update: Updater };

const ACCENTS = ['#4f46e5', '#2563eb', '#0891b2', '#059669', '#d97706', '#dc2626', '#c026d3', '#64748b'];

export function AppearancePanel({ s, update }: P) {
  return (
    <>
      <Row label="Theme" hint="System follows your Windows setting.">
        <Seg label="Theme" value={s.theme} onChange={(theme) => update({ theme })} options={[['system', 'System'], ['light', 'Light'], ['dark', 'Dark']]} />
      </Row>
      <Row label="Accent color">
        <div className="swatches">
          {ACCENTS.map((c) => (
            <button key={c} className={'swatch' + (s.accent === c ? ' on' : '')} style={{ background: c }} onClick={() => update({ accent: c })} aria-label={`Accent ${c}`} />
          ))}
          <input type="color" value={s.accent} onChange={(e) => update({ accent: e.target.value })} aria-label="Custom accent color" />
          {s.accent !== DEFAULT_ACCENT && (
            <button className="link" onClick={() => update({ accent: DEFAULT_ACCENT })}>
              Default
            </button>
          )}
        </div>
      </Row>
      <Row label="Density" hint="Row height in the details list.">
        <Seg label="Density" value={s.density} onChange={(density) => update({ density })} options={[['compact', 'Compact'], ['comfortable', 'Comfortable'], ['spacious', 'Spacious']]} />
      </Row>
    </>
  );
}

/** `brief` keeps only the two options a new user cares about. */
export function ViewPanel({ s, update, brief }: P & { brief?: boolean }) {
  return (
    <>
      <Row label="Default view">
        <Seg label="View" value={s.thumb > 40 ? 'grid' : 'list'} onChange={(v) => update({ thumb: v === 'grid' ? 128 : 20 })} options={[['list', 'Details'], ['grid', 'Thumbnails']]} />
      </Row>
      {!brief && s.thumb > 40 && (
        <Row label="Thumbnail size" hint={`${s.thumb} px. Ctrl + scroll also changes it.`}>
          <input type="range" min={48} max={320} value={s.thumb} onChange={(e) => update({ thumb: Number(e.target.value) })} aria-label="Thumbnail size" />
        </Row>
      )}
      <Row label="Preview pane" hint="Show a large preview of the selected file.">
        <Switch on={s.showPreview} onChange={(showPreview) => update({ showPreview })} label="Preview pane" />
      </Row>
      {!brief && (
        <>
          <Row label="Size of the text and buttons" hint="Scales the whole main window.">
            <select className="select" value={s.uiScale} onChange={(e) => update({ uiScale: Number(e.target.value) })} aria-label="Window scale">
              {[...new Set([80, 90, 100, 110, 125, 150, 175, 200, s.uiScale])].sort((a, b) => a - b).map((v) => (
                <option key={v} value={v}>
                  {v}%
                </option>
              ))}
            </select>
          </Row>
          <Row label="File sizes" hint="Binary counts 1 KB as 1024 bytes, like Explorer. Decimal counts 1 kB as 1000 bytes.">
            <Seg label="File sizes" value={s.sizeUnits} onChange={(sizeUnits) => update({ sizeUnits })} options={[['binary', 'Binary (KB)'], ['decimal', 'Decimal (kB)']]} />
          </Row>
          <Row label="Dates" hint="How the Modified column and the preview show a date.">
            <Seg label="Dates" value={s.dateStyle} onChange={(dateStyle) => update({ dateStyle })} options={[['full', 'Date and time'], ['short', 'Date'], ['relative', 'Relative']]} />
          </Row>
          <Row label="Double click on a result" hint="Enter always opens the file and Ctrl + Enter shows it in Explorer.">
            <Seg label="Double click" value={s.doubleClick} onChange={(doubleClick) => update({ doubleClick })} options={[['open', 'Open it'], ['reveal', 'Show in Explorer']]} />
          </Row>
          <Row label="Columns" hint="Name is always shown.">
            <div className="checks">
              {(['path', 'size', 'modified'] as const).map((c) => (
                <label key={c}>
                  <input type="checkbox" checked={s.columns[c]} onChange={(e) => update({ columns: { ...s.columns, [c]: e.target.checked } })} />
                  {c[0].toUpperCase() + c.slice(1)}
                </label>
              ))}
            </div>
          </Row>
          <Row label="Default sort">
            <select className="select" value={s.sort.key} onChange={(e) => update({ sort: { ...s.sort, key: e.target.value as Settings['sort']['key'] } })} aria-label="Default sort">
              <option value="none">Default (name)</option>
              <option value="name">Name</option>
              <option value="path">Path</option>
              <option value="size">Size</option>
              <option value="modified">Modified</option>
            </select>
            <label className="inline">
              <input type="checkbox" checked={s.sort.desc} disabled={s.sort.key === 'none'} onChange={(e) => update({ sort: { ...s.sort, desc: e.target.checked } })} />
              Descending
            </label>
          </Row>
        </>
      )}
    </>
  );
}

/** Documents, Desktop, Downloads, ... as [name, path] for one-click adding. */
export function useKnownFolders(): [string, string][] {
  const [f, setF] = useState<[string, string][]>([]);
  useEffect(() => void api.knownFolders().then(setF).catch(() => {}), []);
  return f;
}

/** Why leaving `path` out would hide most of what people search for (a whole drive, a user folder, or a folder that holds Documents, Downloads and so on), or null. */
export function riskyExclude(path: string, known: [string, string][]): string | null {
  const bs = String.fromCharCode(92);
  const norm = (p: string) => p.replace(/[\\/]+$/, '').toLowerCase();
  const p = norm(path);
  if (/^[a-z]:$/.test(p)) return 'a whole drive';
  const parts = p.split(bs);
  if (parts.length === 2 && parts[1] === 'users') return 'every user folder';
  if (parts.length === 3 && parts[1] === 'users') return 'a whole user folder';
  const hit = known.find(([, k]) => norm(k) === p || norm(k).startsWith(p + bs));
  return hit ? `a folder that holds ${hit[0]}` : null;
}

/** Asks before a folder that holds your own files is left out of the index (one careless click could hide all of them). */
function RiskyExcludeBox({ path, why, onYes, onNo }: { path: string; why: string; onYes: () => void; onNo: () => void }) {
  return (
    <div className="scrim" role="presentation">
      <div className="modal glass" role="alertdialog" aria-modal="true" aria-label="Leave this folder out?">
        <div className="mhead">
          <h2>Leave this folder out?</h2>
        </div>
        <div className="mbody">
          <p>
            <code>{path}</code> is {why}. If you leave it out, Buster will not find any file inside it: your videos, downloads and documents may be missing from every search.
          </p>
          <div className="sbtns end">
            <button className="btn small" autoFocus onClick={onNo}>
              Keep it indexed
            </button>
            <button className="btn small danger" onClick={onYes}>
              Leave it out anyway
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

/** What to index: everything or chosen folders, built-in skips, and folders to leave out. Edits a value, not Settings, so callers decide when to apply. */
export function IndexingPanel({ value, onChange }: { value: Indexing; onChange: (i: Indexing) => void }) {
  const set = (p: Partial<Indexing>) => onChange({ ...value, ...p });
  const known = useKnownFolders();
  const [ask, setAsk] = useState<{ path: string; why: string; next: string[] } | null>(null);
  const setExclude = (exclude: string[]) => {
    const added = exclude.find((p) => !value.exclude.includes(p));
    const why = added ? riskyExclude(added, known) : null;
    if (added && why) setAsk({ path: added, why, next: exclude });
    else set({ exclude });
  };
  return (
    <>
      {ask && (
        <RiskyExcludeBox
          path={ask.path}
          why={ask.why}
          onNo={() => setAsk(null)}
          onYes={() => (set({ exclude: ask.next }), setAsk(null))}
        />
      )}
      <div className="choices" role="radiogroup" aria-label="What to index">
        <Choice on={value.mode === 'all'} onSelect={() => set({ mode: 'all' })} title="Everything (recommended)" text="Every file and folder on your drives, so a search finds anything." />
        <Choice on={value.mode === 'folders'} onSelect={() => set({ mode: 'folders' })} title="Only the folders I choose" text="Smaller and faster. Files outside these folders do not show up in searches." />
      </div>
      {value.mode === 'folders' && (
        <div className="fgroup">
          <div className="slabel">Folders to index</div>
          <FolderList title="Choose a folder to index" folders={value.include} onChange={(include) => set({ include })} suggest={known} empty="No folders yet. Add at least one." />
        </div>
      )}
      <div className="fgroup">
        <div className="slabel">Skip these</div>
        <Tick on={value.skipSystem} onChange={(skipSystem) => set({ skipSystem })} title="Windows and program files" text="The Windows, Program Files and ProgramData folders." />
        <Tick on={value.skipAppData} onChange={(skipAppData) => set({ skipAppData })} title="App data" text="AppData folders: caches and settings of your programs." />
        <Tick on={value.skipDev} onChange={(skipDev) => set({ skipDev })} title="Developer folders" text="node_modules, .git, __pycache__ and .cache, wherever they are." />
      </div>
      <div className="fgroup">
        <div className="slabel">Never index these folders</div>
        <FolderList title="Choose a folder to leave out" folders={value.exclude} onChange={setExclude} empty="None." />
      </div>
      <div className="fgroup">
        <div className="slabel">Never index these names</div>
        <p className="shint">Folders or files with these names are left out wherever they are, ignoring case. Separate them with commas, for example: target, .venv, Thumbs.db</p>
        <input
          className="tin"
          style={{ width: '100%' }}
          defaultValue={value.skipNames.join(', ')}
          onBlur={(e) => set({ skipNames: e.target.value.split(/[,;]+/).map((x) => x.trim()).filter(Boolean) })}
          placeholder="target, .venv, Thumbs.db"
          aria-label="Names to leave out"
        />
      </div>
    </>
  );
}

/** A drive from the engine (with live state) or from the plain drive list (setup wizard, nothing scanned yet). */
export type DriveRow = DriveInfo & Partial<Pick<VolumeInfo, 'method' | 'state' | 'files' | 'message'>>;

export function DrivesPanel({ s, update, vols }: P & { vols: DriveRow[] }) {
  return (
    <>
      <p className="shint">
        Buster reads fixed NTFS drives from the file table and walks every other drive folder by folder, then watches it for changes. Drives you plug in appear automatically and disappear when removed.
        {s.indexing.mode === 'folders' && ' Drives without one of your chosen folders are skipped.'}
      </p>
      <div className="vols">
        {vols.length === 0 && <p className="shint">No drives found.</p>}
        {vols.map((v) => {
          const letter = v.letter.replace(':', '');
          const on_ = !s.drives.excluded.includes(letter);
          const kindOff = (v.kind === 'removable' && !s.drives.removable) || (v.kind === 'network' && !s.drives.network);
          return (
            <div key={v.letter} className={'vol' + (v.state === 'off' ? ' off' : '')}>
              <input
                type="checkbox"
                checked={on_ && !kindOff}
                disabled={kindOff}
                title={kindOff ? `${v.kind === 'network' ? 'Network' : 'Removable'} drives are turned off below` : undefined}
                onChange={(e) => update({ drives: { ...s.drives, excluded: e.target.checked ? s.drives.excluded.filter((x) => x !== letter) : [...s.drives.excluded, letter] } })}
                aria-label={`Index drive ${v.letter}`}
              />
              <div className="vname">
                <b>{v.letter}</b> {v.label || (v.kind === 'network' ? 'Network drive' : 'Local disk')}
                <span className="shint">
                  {' '}
                  {[v.fs, v.kind === 'fixed' ? '' : v.kind, v.method === 'mft' ? 'file table' : v.method === 'walk' ? 'folder walk' : ''].filter(Boolean).join(' · ')}
                </span>
              </div>
              {v.state && (
                <div className={'vstate ' + v.state}>
                  {v.state === 'ready' && `${(v.files ?? 0).toLocaleString()} files`}
                  {v.state === 'scanning' && `Indexing… ${(v.files ?? 0).toLocaleString()}`}
                  {v.state === 'pending' && 'Waiting'}
                  {v.state === 'error' && (v.message || 'Error')}
                  {v.state === 'off' && (on_ && kindOff ? `${v.kind === 'network' ? 'Network' : 'Removable'} drives are off` : 'Not indexed')}
                </div>
              )}
            </div>
          );
        })}
      </div>
      <Row label="Removable drives" hint="USB sticks, SD cards, external disks.">
        <Switch on={s.drives.removable} onChange={(removable) => update({ drives: { ...s.drives, removable } })} label="Index removable drives" />
      </Row>
      <Row label="Network drives" hint="Mapped drives such as Z:. Indexing can be slow and is limited by the connection.">
        <Switch on={s.drives.network} onChange={(network) => update({ drives: { ...s.drives, network } })} label="Index network drives" />
      </Row>
    </>
  );
}

/** Must match `HOTKEYS` in src-tauri/src/settings.rs; the backend refuses anything else. */
const HOTKEYS = ['', 'Ctrl+Alt+Space', 'Ctrl+Shift+Space', 'Ctrl+Alt+F', 'Ctrl+Shift+F', 'Win+Shift+F'];

/**
 * Apply the parts of `General` that need Windows itself: the sign-in task and the global shortcut.
 * Returns null when everything worked, else a message and what to put back.
 */
export async function applyGeneral(prev: General, next: General): Promise<{ error: string; revert: Partial<General> } | null> {
  if (next.startWithWindows !== prev.startWithWindows || (next.startWithWindows && next.startMinimized !== prev.startMinimized)) {
    try {
      await api.applyAutostart(next.startWithWindows, next.startMinimized);
    } catch (e) {
      return { error: `Could not change “Start with Windows”: ${e}`, revert: { startWithWindows: prev.startWithWindows, startMinimized: prev.startMinimized } };
    }
  }
  if (next.hotkey !== prev.hotkey) {
    try {
      await api.applyHotkey(next.hotkey);
    } catch (e) {
      return { error: `Could not use ${next.hotkey || 'that shortcut'}: ${e}`, revert: { hotkey: prev.hotkey } };
    }
  }
  return null;
}

/** `live` applies Windows-level changes immediately (Settings dialog); otherwise they are applied when the wizard finishes. */
/** Status of the background service, with install and remove. */
function ServiceRow() {
  const [info, setInfo] = useState<ServiceInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState('');
  useEffect(() => void api.serviceInfo().then(setInfo).catch(() => {}), []);
  if (!info) return null;
  const run = (install: boolean) => {
    setBusy(true);
    setErr('');
    api
      .serviceSetup(install)
      .then(setInfo)
      .catch((e) => setErr(String(e)))
      .finally(() => setBusy(false));
  };
  const state = info.installed ? (info.running ? 'Installed and running' : 'Installed, not running') : 'Not installed';
  return (
    <Row
      label="Background service"
      hint={`${state}${info.installed && info.path ? ` (${info.path})` : ''}. A small Windows service reads the file table so that Buster does not need administrator rights. It passes on file names and sizes only, but everyone who uses this PC can then search every drive. ${info.installed && !info.thisCopy ? 'It starts a different copy of Buster than this one; Install points it here. ' : ''}${err}`}
    >
      {info.installed && info.thisCopy ? (
        <button className="btn small ghost" disabled={busy} onClick={() => run(false)}>
          Remove
        </button>
      ) : (
        <button className="btn small" disabled={busy} onClick={() => run(true)}>
          {info.installed ? 'Use this copy' : 'Install'}
        </button>
      )}
    </Row>
  );
}

export function GeneralPanel({ s, update, live }: P & { live: boolean }) {
  const g = s.general;
  const [err, setErr] = useState('');
  const change = async (p: Partial<General>) => {
    const next = { ...g, ...p };
    update({ general: next });
    if (!live) return;
    const r = await applyGeneral(g, next);
    setErr(r?.error ?? '');
    if (r) update({ general: { ...next, ...r.revert } });
  };
  return (
    <>
      <Row label="Start with Windows" hint="Opens Buster when you sign in so it is already up to date. No prompt appears.">
        <Switch on={g.startWithWindows} onChange={(startWithWindows) => void change({ startWithWindows })} label="Start with Windows" />
      </Row>
      <Row label="Start in the tray" hint="When Buster starts with Windows, stay in the notification area instead of opening a window.">
        <Switch on={g.startMinimized} onChange={(startMinimized) => void change({ startMinimized })} label="Start in the tray" />
      </Row>
      <Row label="Keep running when I close the window" hint="The close button hides Buster in the tray. Reopening is instant. Use Quit in the tray menu to exit.">
        <Switch on={g.closeToTray} onChange={(closeToTray) => void change({ closeToTray })} label="Keep running in the tray" />
      </Row>
      <Row label="Shortcut to open Buster" hint="Works from any program.">
        <select className="select" value={g.hotkey} onChange={(e) => void change({ hotkey: e.target.value })} aria-label="Global shortcut">
          {HOTKEYS.map((h) => (
            <option key={h} value={h}>
              {h || 'None'}
            </option>
          ))}
        </select>
      </Row>
      <Row label="Shortcut opens" hint="The quick search bar is a small box you can type in at once from any program. It closes when you click away.">
        <Seg
          label="Shortcut opens"
          value={g.hotkeyTarget}
          onChange={(hotkeyTarget) => void change({ hotkeyTarget })}
          options={[['quick', 'Quick search bar'], ['window', 'Main window']]}
        />
      </Row>
      <Row label="Remember my searches" hint="Keeps the searches you run, on this PC only, so you can run them again from the search box. Alt + Up and Down walk through them.">
        <Switch on={g.rememberSearches} onChange={(rememberSearches) => void change({ rememberSearches })} label="Remember my searches" />
        {s.history.length > 0 && (
          <button className="btn small ghost" onClick={() => update({ history: [] })}>
            Clear {s.history.length}
          </button>
        )}
      </Row>
      <Row label="Search inside files" hint="Lets you type content:word to find text and code files that contain it. Buster reads the files from the disk while the search runs, so it takes seconds, not milliseconds; nothing is stored. Narrow it with other words or filters (content:invoice kind:code in:projects) to make it faster.">
        <Switch on={g.contentSearch} onChange={(contentSearch) => void change({ contentSearch })} label="Search inside files" />
      </Row>
      {g.contentSearch && (
        <>
          <Row label="Largest file to read" hint="Files bigger than this are skipped by a search inside files. Bigger limits find more but take longer and use more memory.">
            <select className="select" value={g.contentMaxMb} onChange={(e) => void change({ contentMaxMb: Number(e.target.value) })} aria-label="Largest file to read">
              {[...new Set([1, 2, 5, 10, 25, 64, g.contentMaxMb])].sort((a, b) => a - b).map((v) => (
                <option key={v} value={v}>
                  {v} MB
                </option>
              ))}
            </select>
          </Row>
          <Row label="More text file types" hint="Extensions to read as text in addition to code, text and the usual ones, for example: log, cfg, ini">
            <input
              className="tin"
              defaultValue={g.contentExts.join(', ')}
              onBlur={(e) => void change({ contentExts: e.target.value.split(/[\s,;]+/).filter(Boolean) })}
              placeholder="log, cfg, ini"
              aria-label="More text file types"
            />
          </Row>
          <Row label="Also search caches and packages" hint="Search inside node_modules, caches, AppData and system folders as well. Slower, and finds a lot of noise.">
            <Switch on={g.contentNoise} onChange={(contentNoise) => void change({ contentNoise })} label="Also search caches and packages" />
          </Row>
        </>
      )}
      <Row label="Rename and delete files" hint="Adds Rename (F2) and Delete (Ctrl+Delete, to the Recycle Bin, after you confirm) to the right-click menu of results, and stops the Windows menu hiding Delete, Cut, Rename and Create shortcut. Off by default: Buster never changes your files unless you turn this on.">
        <Switch on={g.nativeChanges} onChange={(nativeChanges) => void change({ nativeChanges })} label="Rename and delete files" />
      </Row>
      <Row label="Show hidden and system files" hint="Files and folders Windows marks as hidden or system.">
        <Switch on={g.showHidden} onChange={(showHidden) => void change({ showHidden })} label="Show hidden and system files" />
      </Row>
      {live && <ServiceRow />}
      {err && <p className="err">{err}</p>}
    </>
  );
}

/** The biggest folders of the index, each with a one-click "Leave out". */
export function WeightMap({ excluded, onExclude }: { excluded: string[]; onExclude: (path: string) => void }) {
  const [rows, setRows] = useState<[string, number][] | null>(null);
  const known = useKnownFolders();
  const [ask, setAsk] = useState<{ path: string; why: string } | null>(null);
  const leaveOut = (p: string) => {
    const why = riskyExclude(p, known);
    if (why) setAsk({ path: p, why });
    else onExclude(p);
  };
  const [busy, setBusy] = useState(false);
  const load = () => (setBusy(true), api.folderWeights().then((r) => (setRows(r), setBusy(false))));
  const lower = excluded.map((e) => e.toLowerCase());
  const covered = (p: string) => lower.some((e) => p.toLowerCase() === e || p.toLowerCase().startsWith(e + '\\'));
  return (
    <div className="fgroup">
      {ask && <RiskyExcludeBox path={ask.path} why={ask.why} onNo={() => setAsk(null)} onYes={() => (onExclude(ask.path), setAsk(null))} />}
      <div className="slabel">What fills the index</div>
      {rows === null ? (
        <button className="btn small ghost" disabled={busy} onClick={load}>
          {busy ? 'Counting…' : 'Show the biggest folders'}
        </button>
      ) : (
        <ul className="flist weights" aria-label="Biggest folders">
          {rows.map(([p, n]) => (
            <li key={p}>
              <code title={p}>{p}</code>
              <span className="shint">{formatInt(n)} files</span>
              {covered(p) ? (
                <span className="shint">left out</span>
              ) : (
                <button className="link" onClick={() => leaveOut(p)}>
                  Leave out
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      {rows !== null && <p className="shint">Leaving a folder out makes the index smaller and faster. Press Apply and re-index to use the change.</p>}
    </div>
  );
}
