'use client';
import { useEffect, useState } from 'react';
import { api, type FacetsReply, type SearchArgs } from '../lib/api';
import { elidePath, formatInt } from '../lib/format';
import { FILTER_KINDS } from '../lib/kinds';
import { BUILTIN_FILTERS } from './dialogs';

/** The filter id (`pdf`, `photos` ...) of a file kind, for the kinds that have one. */
const kindId = (k: number): string | undefined => Object.entries(FILTER_KINDS).find(([, ks]) => (ks as readonly number[]).includes(k))?.[0];

function Group({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="fgroup2">
      <span className="hlabel">{label}</span>
      {children}
    </div>
  );
}

/**
 * Where the matches of the current search are and what they are: the folders that hold most of them, their types and
 * the years they last changed. Clicking one adds it to the search as a filter, so the results narrow without retyping.
 */
export function FacetBar({ args, seq, onAdd }: { args: SearchArgs; seq: number; onAdd: (token: string) => void }) {
  const [data, setData] = useState<FacetsReply | null>(null);
  useEffect(() => {
    let alive = true;
    const id = setTimeout(() => {
      api
        .facets(args.query, args)
        .then((d) => alive && setData(d))
        .catch(() => alive && setData(null));
    }, 200);
    return () => {
      alive = false;
      clearTimeout(id);
    };
  }, [seq]); // eslint-disable-line react-hooks/exhaustive-deps
  if (!data) return <div className="facets shint">Looking at your results…</div>;
  if (data.total === 0) return <div className="facets shint">Nothing to narrow down.</div>;
  return (
    <div className="facets" aria-label="Narrow the results">
      <Group label="Folders">
        {data.folders.map(([p, c]) => (
          <button key={p} className="facet" title={p} onClick={() => onAdd(`in:"${p}"`)}>
            {elidePath(p, 40)} <b>{formatInt(c)}</b>
          </button>
        ))}
      </Group>
      <Group label="Types">
        {data.kinds.slice(0, 8).map(([k, c]) => {
          const id = kindId(k);
          const label = id ? BUILTIN_FILTERS.find(([i]) => i === id)?.[1] : k === 0 ? 'Other' : undefined;
          return label ? (
            <button key={k} className="facet" disabled={!id} onClick={() => id && onAdd(`kind:${id}`)}>
              {label} <b>{formatInt(c)}</b>
            </button>
          ) : null;
        })}
      </Group>
      <Group label="Changed">
        {data.years.map(([y, c]) => (
          <button key={y} className="facet" onClick={() => onAdd(`modified:${y}`)}>
            {y} <b>{formatInt(c)}</b>
          </button>
        ))}
      </Group>
    </div>
  );
}
