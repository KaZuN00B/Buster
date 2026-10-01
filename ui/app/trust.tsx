'use client';
import { useEffect, useState } from 'react';
import { api, type Explain, type LogEntry } from '../lib/api';
import { Modal } from './dialogs';

const WORDS: Record<Explain['state'], string> = {
  indexed: 'Found in the index',
  skipped: 'Left out on purpose',
  missing: 'Not there',
  pending: 'Not yet',
  unknown: 'Unexplained',
  invalid: 'Check the path',
};

/** "Why isn't my file found?": paste a path, get the reason in plain words. */
export function CheckPathDialog({ onClose, onRules }: { onClose: () => void; onRules: () => void }) {
  const [path, setPath] = useState('');
  const [answer, setAnswer] = useState<Explain | null>(null);
  const ask = () => path.trim() && api.explainPath(path).then(setAnswer);
  return (
    <Modal title="Why isn't a file found?" onClose={onClose}>
      <p className="shint">Paste the full path of a file or folder. Buster says whether it is in the index, and if not, why.</p>
      <form
        className="checkrow"
        onSubmit={(e) => {
          e.preventDefault();
          void ask();
        }}
      >
        <input autoFocus value={path} onChange={(e) => (setPath(e.target.value), setAnswer(null))} placeholder="C:\Users\me\Documents\report.docx" aria-label="Path to check" spellCheck={false} />
        <button className="btn small" type="submit" disabled={!path.trim()}>
          Check
        </button>
      </form>
      {answer && (
        <div className={'verdict ' + answer.state} role="status">
          <b>{WORDS[answer.state]}</b>
          <span>{answer.message}</span>
          {answer.state === 'skipped' && (
            <button className="btn small ghost" onClick={onRules}>
              Open indexing settings
            </button>
          )}
        </div>
      )}
    </Modal>
  );
}

const clock = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });

/** What the indexer has been doing, newest last. */
export function ActivityDialog({ onClose, paused, onPause }: { onClose: () => void; paused: boolean; onPause: (p: boolean) => void }) {
  const [log, setLog] = useState<LogEntry[]>([]);
  useEffect(() => void api.activityLog().then(setLog), []);
  return (
    <Modal title="Activity" onClose={onClose}>
      <p className="shint">
        What Buster did to the index lately. {paused ? 'Live updates are paused.' : 'Live updates are on.'}{' '}
        <button className="link" onClick={() => onPause(!paused)}>
          {paused ? 'Resume' : 'Pause'}
        </button>
      </p>
      <ul className="actlog" aria-label="Activity log">
        {log.length === 0 && <li className="shint">Nothing yet.</li>}
        {[...log].reverse().map((l, i) => (
          <li key={i}>
            <time>{clock(l.atMs)}</time> {l.text}
          </li>
        ))}
      </ul>
    </Modal>
  );
}
