'use client';
import { motion as fm, useReducedMotion } from 'framer-motion';
import { Server, ShieldCheck } from 'lucide-react';
import { useState } from 'react';
import { api, type Status } from '../lib/api';
import { fade, motion } from '../lib/motion';
import { formatInt } from '../lib/format';

/** Kinetic type: headings and empty states only, never result rows. */
export function KineticHeading({ text, as: Tag = 'h1' }: { text: string; as?: 'h1' | 'h2' }) {
  const reduce = useReducedMotion();
  if (reduce) return <Tag>{text}</Tag>;
  return (
    <Tag aria-label={text}>
      {[...text].map((c, i) => (
        <fm.span
          key={i}
          aria-hidden
          style={{ display: 'inline-block', whiteSpace: 'pre' }}
          initial={{ opacity: 0, y: 6 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: motion.fast, ease: motion.ease, delay: i * 0.015 }}
        >
          {c}
        </fm.span>
      ))}
    </Tag>
  );
}

export function Logo() {
  // eslint-disable-next-line @next/next/no-img-element
  return <img className="logo" src="/buster-mark.svg" alt="" />;
}

export function FirstRun({ status }: { status: Status }) {
  const scanning = status.state === 'scanning';
  const pct = scanning && status.total > 0 ? Math.min(100, Math.round((status.done / status.total) * 100)) : 0;
  return (
    <div className="center">
      <fm.div className="card glass" {...fade}>
        <Logo />
        <KineticHeading text="Building your index" />
        {scanning ? (
          <>
            <p>
              Indexing <b>{status.volume}</b>
              {status.volumesTotal > 1 ? ` (drive ${status.volumesDone + 1} of ${status.volumesTotal})` : ''}.
            </p>
            <div className="bar" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
              <div style={{ width: `${pct}%`, transition: `width ${motion.fast}s` }} />
            </div>
            <p>
              {formatInt(status.done)} of about {formatInt(status.total)} records · {pct}%
            </p>
            <p>This happens once. Next time Buster opens instantly and only catches up on what changed.</p>
          </>
        ) : (
          <p>Starting up…</p>
        )}
      </fm.div>
    </div>
  );
}

export function ElevationScreen() {
  const [err, setErr] = useState('');
  const [busy, setBusy] = useState(false);
  return (
    <div className="center">
      <fm.div className="card glass" {...fade}>
        <Logo />
        <KineticHeading text="One permission needed" />
        <p>
          Buster reads the NTFS master file table directly to index every file in seconds. Windows only allows that for an administrator.
        </p>
        <p>Nothing leaves your computer. Without this permission Buster cannot build its index.</p>
        <button
          className="btn"
          disabled={busy}
          onClick={() => {
            setBusy(true);
            setErr('');
            api.serviceSetup(true).catch((e) => (setErr(String(e)), setBusy(false)));
          }}
        >
          <Server size={16} style={{ verticalAlign: '-3px', marginRight: 6 }} />
          {busy ? 'Installing…' : 'Install the Buster service (asks once)'}
        </button>
        <p className="shint">
          A small Windows service reads the file table for Buster, so the window itself never needs administrator rights again. It only passes on file names and sizes, and everyone who uses this PC can then search every drive. Remove it any time in Settings, General.
        </p>
        <button className="btn ghost" disabled={busy} onClick={() => api.relaunchElevated().catch((e) => setErr(String(e)))}>
          <ShieldCheck size={16} style={{ verticalAlign: '-3px', marginRight: 6 }} />
          Or restart as administrator
        </button>
        {err && <p className="err">{err}</p>}
      </fm.div>
    </div>
  );
}

export function ErrorScreen({ message }: { message: string }) {
  return (
    <div className="center">
      <div className="card glass">
        <Logo />
        <h1>Buster could not start indexing</h1>
        <p className="err">{message}</p>
      </div>
    </div>
  );
}

export function NotInApp() {
  return (
    <div className="center">
      <div className="card glass">
        <h1>Buster</h1>
        <p>This page only works inside the Buster desktop app.</p>
      </div>
    </div>
  );
}
