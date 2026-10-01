'use client';
import { Folder, FolderPlus, X } from 'lucide-react';
import { api } from '../lib/api';

/** Small form controls shared by the Settings dialog and the setup wizard. */

export function Seg<T extends string>({ value, options, onChange, label }: { value: T; options: [T, string][]; onChange: (v: T) => void; label: string }) {
  return (
    <div className="seg" role="radiogroup" aria-label={label}>
      {options.map(([v, text]) => (
        <button key={v} role="radio" aria-checked={value === v} className={value === v ? 'on' : ''} onClick={() => onChange(v)}>
          {text}
        </button>
      ))}
    </div>
  );
}

export const Row = ({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) => (
  <div className="srow">
    <div>
      <div className="slabel">{label}</div>
      {hint && <div className="shint">{hint}</div>}
    </div>
    <div className="sctl">{children}</div>
  </div>
);

export function Switch({ on, onChange, label }: { on: boolean; onChange: (v: boolean) => void; label: string }) {
  return <input type="checkbox" className="switch" checked={on} onChange={(e) => onChange(e.target.checked)} aria-label={label} />;
}

/** A big radio button with a title and one line of explanation. */
export function Choice({ on, onSelect, title, text }: { on: boolean; onSelect: () => void; title: string; text: string }) {
  return (
    <button role="radio" aria-checked={on} className={'choice' + (on ? ' on' : '')} onClick={onSelect}>
      <span className="radio" aria-hidden />
      <span>
        <b>{title}</b>
        <i>{text}</i>
      </span>
    </button>
  );
}

/** A checkbox with a title and one line of explanation. */
export function Tick({ on, onChange, title, text }: { on: boolean; onChange: (v: boolean) => void; title: string; text?: string }) {
  return (
    <label className="tick">
      <input type="checkbox" checked={on} onChange={(e) => onChange(e.target.checked)} />
      <span>
        <b>{title}</b>
        {text && <i>{text}</i>}
      </span>
    </label>
  );
}

/** `D:\Work\` and `d:/Work` both become `D:\Work`; the backend stores paths the same way. */
const tidy = (p: string) => {
  const q = p.trim().replace(/\//g, '\\').replace(/\\+$/, '');
  return q ? q[0].toUpperCase() + q.slice(1) : q;
};

/** Folder paths with a native "Add folder" button. `suggest` adds one-click buttons for the user's usual folders. */
export function FolderList({ title, folders, onChange, suggest, empty }: { title: string; folders: string[]; onChange: (f: string[]) => void; suggest?: [string, string][]; empty: string }) {
  const has = (p: string) => folders.some((f) => f.toLowerCase() === tidy(p).toLowerCase());
  const add = (p: string) => !has(p) && tidy(p) && onChange([...folders, tidy(p)]);
  const pick = () => void api.pickFolder(title).then((p) => p && add(p)).catch(() => {});
  return (
    <div className="folders">
      {suggest && suggest.length > 0 && (
        <div className="fsuggest">
          {suggest.map(([name, path]) => (
            <button key={path} className="chip" disabled={has(path)} onClick={() => add(path)} title={path}>
              + {name}
            </button>
          ))}
        </div>
      )}
      {folders.length === 0 ? (
        <p className="shint fempty">{empty}</p>
      ) : (
        <ul className="flist">
          {folders.map((f) => (
            <li key={f}>
              <Folder size={15} aria-hidden />
              <code title={f}>{f}</code>
              <button className="iconbtn" onClick={() => onChange(folders.filter((x) => x !== f))} aria-label={`Remove ${f}`}>
                <X size={14} />
              </button>
            </li>
          ))}
        </ul>
      )}
      <button className="btn small ghost" onClick={pick}>
        <FolderPlus size={14} /> Add folder…
      </button>
    </div>
  );
}
