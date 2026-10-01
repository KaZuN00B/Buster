'use client';
import { formatInt } from '../lib/format';

/** One thing to relax in a search that found nothing, with how many files that would find. */
export type Relax = { label: string; count: number; apply: () => void };

/** The empty result: says what was searched, what would find something, and what Buster leaves out on purpose. */
export function NoResults({ query, filtered, relax, skipped, problem, onRules }: { query: string; filtered: boolean; relax: Relax[]; skipped: string[]; problem?: string | null; onRules: () => void }) {
  return (
    <div className="empty">
      <div className="noresults">
        <h2>No results</h2>
        <p>{problem ? `Cannot search for that: ${problem}.` : query ? `Nothing matches “${query}”${filtered ? ' with these filters' : ''}.` : 'No files of this type.'}</p>
        {relax.length > 0 && (
          <div className="relax" aria-label="What would find something">
            <div className="hlabel">Try instead</div>
            {relax.map((r) => (
              <button key={r.label} className="example" onClick={r.apply}>
                {r.label} <b>{formatInt(r.count)}</b>
              </button>
            ))}
          </div>
        )}
        {skipped.length > 0 && (
          <p className="shint">
            Buster leaves out on purpose: {skipped.join(', ')}.{' '}
            <button className="link" onClick={onRules}>
              Change what is indexed
            </button>
          </p>
        )}
      </div>
    </div>
  );
}
