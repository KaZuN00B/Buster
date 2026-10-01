'use client';
import { ArrowLeft, ArrowRight, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { api, type DriveInfo } from '../lib/api';
import { applyAppearance, type Settings, type Updater } from '../lib/settings';
import { AppearancePanel, applyGeneral, DrivesPanel, GeneralPanel, IndexingPanel, ViewPanel } from './prefs';
import { Logo } from './screens';

const STEPS = ['Welcome', 'What to index', 'Drives', 'Look and feel', 'Behavior', 'Review'] as const;
const plural = (n: number, w: string) => `${n} ${w}${n === 1 ? '' : 's'}`;

/**
 * Guided choices for what to index, which drives, the look and the behavior. Works on a draft: nothing is saved or
 * applied until the last step. `first` is the first-run version (starts the indexing); otherwise it re-runs from the
 * Tools menu with the current settings and can be cancelled.
 */
export function SetupWizard({ initial, first, onFinish, onCancel }: { initial: Settings; first: boolean; onFinish: (s: Settings) => Promise<void>; onCancel?: () => void }) {
  const [draft, setDraft] = useState(initial);
  const [step, setStep] = useState(first ? 0 : 1);
  const [drives, setDrives] = useState<DriveInfo[]>([]);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState('');
  const body = useRef<HTMLDivElement>(null);
  const update: Updater = (u) => setDraft((d) => ({ ...d, ...(typeof u === 'function' ? u(d) : u) }));

  useEffect(() => void api.listDrives().then(setDrives).catch(() => {}), []);
  useEffect(() => applyAppearance(draft), [draft]); // the window shows the chosen theme, accent and density right away
  useEffect(() => {
    body.current?.scrollTo(0, 0);
    body.current?.focus();
  }, [step]);

  const cancel = () => {
    applyAppearance(initial);
    onCancel?.();
  };
  const cancelRef = useRef(cancel);
  cancelRef.current = cancel;
  const canCancel = !!onCancel;
  useEffect(() => {
    if (!canCancel) return;
    const k = (e: KeyboardEvent) => e.key === 'Escape' && (e.stopPropagation(), cancelRef.current());
    window.addEventListener('keydown', k, true);
    return () => window.removeEventListener('keydown', k, true);
  }, [canCancel]);

  const finish = async (s: Settings) => {
    setBusy(true);
    setErr('');
    const bad = await applyGeneral(initial.general, s.general);
    if (bad) {
      update({ general: { ...s.general, ...bad.revert } });
      setErr(`${bad.error} It was switched off. Press the button again to continue without it.`);
      setBusy(false);
      return;
    }
    try {
      await onFinish(s);
    } catch (e) {
      setErr(`Could not save: ${e}`);
      setBusy(false);
    }
  };

  const i = draft.indexing;
  const noFolders = i.mode === 'folders' && i.include.length === 0;
  const last = step === STEPS.length - 1;
  const lowest = first ? 0 : 1;

  const driveOn = (d: DriveInfo) =>
    !draft.drives.excluded.includes(d.letter.replace(':', '')) && !(d.kind === 'removable' && !draft.drives.removable) && !(d.kind === 'network' && !draft.drives.network);
  const g = draft.general;
  const skips = [i.skipSystem && 'Windows and program files', i.skipAppData && 'App data', i.skipDev && 'Developer folders'].filter(Boolean);
  const summary: [string, string, number][] = [
    ['Index', i.mode === 'folders' ? `Only ${plural(i.include.length, 'folder')}` : 'Everything', 1],
    ['Left out', [...skips, i.exclude.length ? plural(i.exclude.length, 'chosen folder') : ''].filter(Boolean).join(', ') || 'Nothing', 1],
    ['Drives', drives.filter(driveOn).map((d) => d.letter).join(' ') || 'None', 2],
    ['Look', `${draft.theme[0].toUpperCase() + draft.theme.slice(1)} theme, ${draft.density} rows, ${draft.thumb > 40 ? 'thumbnails' : 'details list'}`, 3],
    [
      'Behavior',
      [g.startWithWindows && (g.startMinimized ? 'Starts with Windows in the tray' : 'Starts with Windows'), g.closeToTray && 'Keeps running in the tray', g.hotkey && `Shortcut ${g.hotkey} opens ${g.hotkeyTarget === 'quick' ? 'the quick search bar' : 'the window'}`, !g.showHidden && 'Hides hidden files']
        .filter(Boolean)
        .join(' · ') || 'Standard',
      4,
    ],
  ];

  return (
    <div className="wizard" role="dialog" aria-modal="true" aria-label={first ? 'Set up Buster' : 'Setup wizard'}>
      <div className="whead">
        <Logo />
        <h2>{first ? 'Set up Buster' : 'Setup wizard'}</h2>
        <span className="wstep">
          Step {step + 1 - lowest} of {STEPS.length - lowest} · {STEPS[step]}
        </span>
        {onCancel && (
          <button className="iconbtn" onClick={cancel} aria-label="Close">
            <X size={16} />
          </button>
        )}
      </div>
      <ol className="wsteps" aria-hidden>
        {STEPS.map((s, n) => n >= lowest && <li key={s} className={n <= step ? 'on' : ''} />)}
      </ol>

      <div className="wbody" ref={body} tabIndex={-1}>
        {step === 0 && (
          <div className="wwelcome">
            <h1>Welcome to Buster</h1>
            <p>Instant search for every file on your PC. A few questions make it fit the way you work. It takes about a minute and you can change everything later in Settings.</p>
            <ul>
              <li>
                <b>Index once.</b> Buster scans your drives one time. After that every start is instant, and it keeps itself up to date.
              </li>
              <li>
                <b>You decide what is indexed.</b> Every drive, or only chosen folders, without the folders you want left out.
              </li>
              <li>
                <b>It stays on this computer.</b> Nothing is uploaded.
              </li>
            </ul>
          </div>
        )}
        {step === 1 && (
          <>
            <h2>What should Buster index?</h2>
            <p className="shint">Settings → Indexing changes this later.</p>
            <IndexingPanel value={i} onChange={(indexing) => update({ indexing })} />
          </>
        )}
        {step === 2 && (
          <>
            <h2>Which drives?</h2>
            <DrivesPanel s={draft} update={update} vols={drives} />
          </>
        )}
        {step === 3 && (
          <>
            <h2>Make it yours</h2>
            <p className="shint">The window changes as you choose.</p>
            <AppearancePanel s={draft} update={update} />
            <ViewPanel s={draft} update={update} brief />
          </>
        )}
        {step === 4 && (
          <>
            <h2>How should Buster behave?</h2>
            <GeneralPanel s={draft} update={update} live={false} />
          </>
        )}
        {last && (
          <>
            <h2>{first ? 'Ready to start' : 'Review your changes'}</h2>
            <div className="sumrows">
              {summary.map(([k, v, to]) => (
                <div key={k} className="sumrow">
                  <span className="k">{k}</span>
                  <span className="v">{v}</span>
                  <button className="link" onClick={() => setStep(to)}>
                    Change
                  </button>
                </div>
              ))}
            </div>
            <p className="shint">
              {first
                ? 'Buster scans your drives now. This happens once: it takes seconds on a fast disk and longer on a large or slow one. After that Buster opens instantly.'
                : 'If you changed what is indexed, Buster updates its index in the background.'}
            </p>
          </>
        )}
      </div>

      {err && <p className="err werr">{err}</p>}
      <div className="wfoot">
        {first && step === 0 && (
          <button className="link" disabled={busy} onClick={() => void finish(initial)}>
            Skip setup and index everything
          </button>
        )}
        {noFolders && step === 1 && <span className="shint">Add at least one folder, or choose Everything.</span>}
        <span className="spacer" />
        {step > lowest && (
          <button className="btn small ghost" disabled={busy} onClick={() => setStep(step - 1)}>
            <ArrowLeft size={14} /> Back
          </button>
        )}
        {last ? (
          <button className="btn small" disabled={busy} onClick={() => void finish(draft)}>
            {busy ? 'Working…' : first ? 'Start indexing' : 'Apply'}
          </button>
        ) : (
          <button className="btn small" disabled={step === 1 && noFolders} onClick={() => setStep(step + 1)}>
            {step === 0 ? 'Get started' : 'Next'} <ArrowRight size={14} />
          </button>
        )}
      </div>
    </div>
  );
}
