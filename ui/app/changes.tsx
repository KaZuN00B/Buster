'use client';
import { Trash2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Modal } from './dialogs';

/** Rename one result. The name is checked again by the backend. */
export function RenameDialog({ name, onClose, onRename }: { name: string; onClose: () => void; onRename: (name: string) => Promise<void> }) {
  const [value, setValue] = useState(name);
  const [err, setErr] = useState('');
  const [busy, setBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    // select the name without its extension, like Explorer
    const dot = name.lastIndexOf('.');
    input.current?.focus();
    input.current?.setSelectionRange(0, dot > 0 ? dot : name.length);
  }, [name]);
  const go = () => {
    if (busy || value.trim() === name) return onClose();
    setBusy(true);
    onRename(value).catch((e) => (setErr(String(e)), setBusy(false)));
  };
  return (
    <Modal title="Rename" onClose={onClose}>
      <input
        ref={input}
        className="tin grow"
        style={{ width: '100%' }}
        value={value}
        maxLength={255}
        aria-label="New name"
        onChange={(e) => (setValue(e.target.value), setErr(''))}
        onKeyDown={(e) => e.key === 'Enter' && !e.nativeEvent.isComposing && go()}
      />
      {err && <p className="err">{err}</p>}
      <div className="sbtns end">
        <button className="btn small ghost" onClick={onClose}>
          Cancel
        </button>
        <button className="btn small" disabled={busy || !value.trim()} onClick={go}>
          Rename
        </button>
      </div>
    </Modal>
  );
}

/** Confirm moving results to the Recycle Bin. */
export function TrashDialog({ names, count, onClose, onTrash }: { names: string[]; count: number; onClose: () => void; onTrash: () => Promise<void> }) {
  const [err, setErr] = useState('');
  const [busy, setBusy] = useState(false);
  return (
    <Modal title="Move to the Recycle Bin?" onClose={onClose}>
      <p>
        <b>{count}</b> {count === 1 ? 'item' : 'items'} will be moved to the Recycle Bin. A folder goes with everything inside it. You can restore them from the Recycle Bin.
      </p>
      <ul className="dconf">
        {names.map((n, i) => (
          <li key={i}>{n}</li>
        ))}
        {count > names.length && <li>…and {count - names.length} more</li>}
      </ul>
      {err && <p className="err">{err}</p>}
      <div className="sbtns end">
        <button className="btn small ghost" onClick={onClose}>
          Cancel
        </button>
        <button
          className="btn small danger"
          disabled={busy}
          onClick={() => {
            setBusy(true);
            onTrash().catch((e) => (setErr(String(e)), setBusy(false)));
          }}
        >
          <Trash2 size={14} /> Move to Recycle Bin
        </button>
      </div>
    </Modal>
  );
}
