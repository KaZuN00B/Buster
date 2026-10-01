'use client';
import { useEffect, useState } from 'react';
import { api, type Library } from '../lib/api';
import { elidePath } from '../lib/format';
import { Modal } from './dialogs';

type Kind = 'pinned' | 'recent';

/** Files the user pinned, and files opened from Buster lately. Opening goes through the backend lists, by position. */
export function LibraryDialog({ onClose, remember }: { onClose: () => void; remember: boolean }) {
  const [lib, setLib] = useState<Library | null>(null);
  const [err, setErr] = useState('');
  const load = () => void api.libraryList().then(setLib);
  useEffect(load, []);
  const go = (kind: Kind, i: number, action: 'open' | 'reveal') =>
    api
      .libraryOpen(kind, i, action)
      .then(() => (action === 'open' ? onClose() : setErr('')))
      .catch((e) => (setErr(String(e)), load()));

  const list = (kind: Kind, items: Library['pinned']) => (
    <ul className="liblist" aria-label={kind === 'pinned' ? 'Pinned files' : 'Recent files'}>
      {items.map((it, i) => (
        <li key={it.path} className={it.exists ? '' : 'gone'}>
          <button className="libmain" disabled={!it.exists} onClick={() => go(kind, i, 'open')} title={it.exists ? it.path : `${it.path} (not found)`}>
            <b>{it.name}</b>
            <span>{it.exists ? elidePath(it.path, 58) : 'No longer there'}</span>
          </button>
          <button className="link" disabled={!it.exists} onClick={() => go(kind, i, 'reveal')}>
            Show
          </button>
          {kind === 'pinned' && (
            <button className="link" onClick={() => void api.libraryUnpin(i).then(load)}>
              Unpin
            </button>
          )}
        </li>
      ))}
    </ul>
  );

  return (
    <Modal title="Pinned and recent files" onClose={onClose} wide>
      <h3 className="hlabel">Pinned</h3>
      {lib && lib.pinned.length === 0 && <p className="shint">Nothing pinned. Right-click a result and choose Pin to keep it here.</p>}
      {lib && list('pinned', lib.pinned)}
      <h3 className="hlabel">
        Opened from Buster{' '}
        {lib && lib.recent.length > 0 && (
          <button className="link" onClick={() => void api.libraryClearRecent().then(load)}>
            Clear
          </button>
        )}
      </h3>
      {!remember && <p className="shint">Recent files are not kept while “Remember my searches” is off (Settings, General).</p>}
      {remember && lib && lib.recent.length === 0 && <p className="shint">Files you open from Buster appear here.</p>}
      {lib && list('recent', lib.recent)}
      {err && (
        <p className="shint" role="alert">
          {err}
        </p>
      )}
    </Modal>
  );
}
