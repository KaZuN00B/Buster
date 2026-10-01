'use client';
import { Clock, Star, X } from 'lucide-react';
import { useEffect, useState } from 'react';
import { api } from '../lib/api';
import type { SavedSearch } from '../lib/settings';
import { applySuggestion, EXAMPLES, suggest } from '../lib/tokens';

/** Lower-case names of the user's standard folders, for `in:` completions. */
export function useFolderNames(): string[] {
  const [names, setNames] = useState<string[]>([]);
  useEffect(() => void api.knownFolders().then((l) => setNames(l.map(([n]) => n.toLowerCase()))).catch(() => {}), []);
  return names;
}

/** Searches to offer again while the box is empty. `onPick` runs a whole search text. */
export type SearchMemory = {
  recent: string[];
  saved: SavedSearch[];
  onPick: (q: string) => void;
  onForget: (q: string) => void;
  onUnsave: (q: string) => void;
  onClear: () => void;
};

/**
 * Help under the search box: completions for the filter being typed (Tab takes the first); while the box is empty, the
 * saved and recent searches and a few filters to try. Clicking never moves focus out of the box.
 */
export function QueryHints({ query, folders, onChange, examples, memory }: { query: string; folders: string[]; onChange: (q: string) => void; examples: boolean; memory?: SearchMemory }) {
  const s = suggest(query, folders);
  const keep = (e: React.MouseEvent) => e.preventDefault();
  if (s.length) {
    return (
      <div className="hints" role="listbox" aria-label="Suggestions">
        {s.slice(0, 7).map((x, i) => (
          <button key={x.insert} role="option" aria-selected={i === 0} className={'hint' + (i === 0 ? ' first' : '')} onMouseDown={keep} onClick={() => onChange(applySuggestion(query, x))}>
            <b>{x.label}</b>
            <span>{x.hint}</span>
            {i === 0 && <kbd>Tab</kbd>}
          </button>
        ))}
      </div>
    );
  }
  if (query) return null;
  const saved = memory?.saved ?? [];
  const recent = (memory?.recent ?? []).filter((r) => !saved.some((x) => x.query === r)).slice(0, 6);
  if (!saved.length && !recent.length && !examples) return null;
  return (
    <div className="hints" aria-label="Searches">
      {memory && saved.length > 0 && (
        <>
          <div className="hhead">Saved</div>
          {saved.slice(0, 8).map((x) => (
            <div key={x.query} className="hrow">
              <button className="hitem" onMouseDown={keep} onClick={() => memory.onPick(x.query)} title={x.query}>
                <Star size={13} />
                <b>{x.name}</b>
                {x.name !== x.query && <span>{x.query}</span>}
              </button>
              <button className="iconbtn" aria-label={`Remove saved search ${x.name}`} title="Remove" onMouseDown={keep} onClick={() => memory.onUnsave(x.query)}>
                <X size={13} />
              </button>
            </div>
          ))}
        </>
      )}
      {memory && recent.length > 0 && (
        <>
          <div className="hhead">
            Recent
            <button className="link" onMouseDown={keep} onClick={memory.onClear}>
              Clear
            </button>
          </div>
          {recent.map((q) => (
            <div key={q} className="hrow">
              <button className="hitem" onMouseDown={keep} onClick={() => memory.onPick(q)}>
                <Clock size={13} />
                <span className="q">{q}</span>
              </button>
              <button className="iconbtn" aria-label={`Forget ${q}`} title="Forget this search" onMouseDown={keep} onClick={() => memory.onForget(q)}>
                <X size={13} />
              </button>
            </div>
          ))}
        </>
      )}
      {examples && (
        <div className="examples" aria-label="Filters to try">
          <span className="hlabel">Try</span>
          {EXAMPLES.map(([ex, hint]) => (
            <button key={ex} className="example" title={hint} onMouseDown={keep} onClick={() => onChange(`${ex} `)}>
              {ex}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
