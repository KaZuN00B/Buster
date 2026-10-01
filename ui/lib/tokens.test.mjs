// Run with: node --experimental-strip-types --test lib/tokens.test.mjs (Node 22.6 or newer)
import assert from 'node:assert/strict';
import test from 'node:test';
import { applySuggestion, fullQuery, nameTerms, parseTokens, removeToken, splitTokens, suggest } from './tokens.ts';

// fixed clock: Wed 2026-10-14 15:30 local
const now = new Date(2026, 9, 14, 15, 30, 0).getTime();
const day = 86_400_000;
const midnight = new Date(2026, 9, 14).getTime();
const ok = (name, f) => test(name, f);

ok('plain words and paths are untouched', () => {
  const p = parseTokens('report c:\\users 2025 "my docs"', false, now);
  assert.equal(p.text, 'report c:\\users 2025 "my docs"');
  assert.equal(p.chips.length, 0);
  assert.deepEqual(splitTokens('a "b c" d'), ['a', '"b c"', 'd']);
});

ok('kind and ext', () => {
  const p = parseTokens('invoice kind:pdf,word ext:.EPUB,mobi kind:pdf', false, now);
  assert.equal(p.text, 'invoice');
  assert.deepEqual(p.kinds, ['pdf', 'word']);
  assert.deepEqual(p.exts, ['epub', 'mobi']);
  assert.equal(p.chips.length, 3);
  assert.equal(parseTokens('kind:nonsense', false, now).bad[0].why, 'unknown type');
  assert.equal(parseTokens('type:photos', false, now).kinds[0], 'photos');
});

ok('size', () => {
  const s = (v) => { const p = parseTokens(`size:${v}`, false, now); return [p.minSize, p.maxSize, p.bad.length]; };
  assert.deepEqual(s('>10mb'), [10 * 1048576 + 1, undefined, 0]);
  assert.deepEqual(s('>=1gb'), [1073741824, undefined, 0]);
  assert.deepEqual(s('<100kb'), [undefined, 102399, 0]);
  assert.deepEqual(s('1mb..5mb'), [1048576, 5242880, 0]);
  assert.deepEqual(s('empty'), [undefined, 0, 0]);
  assert.deepEqual(s('1.5kb..2kb'), [1536, 2048, 0]);
  assert.equal(s('10mb')[2], 1, 'a bare size is not understood');
  assert.equal(s('5mb..1mb')[2], 1);
  const both = parseTokens('size:>1mb size:>5mb size:<10mb size:<8mb', false, now);
  assert.deepEqual([both.minSize, both.maxSize], [5 * 1048576 + 1, 8 * 1048576 - 1], 'several bounds intersect');
});

ok('dates', () => {
  const m = (v, key = 'modified') => { const p = parseTokens(`${key}:${v}`, false, now); return key === 'modified' ? [p.afterMs, p.beforeMs, p.bad.length] : [p.createdAfterMs, p.createdBeforeMs, p.bad.length]; };
  assert.deepEqual(m('today'), [midnight, undefined, 0]);
  assert.deepEqual(m('yesterday'), [midnight - day, midnight - 1, 0]);
  assert.deepEqual(m('7d'), [now - 7 * day, undefined, 0]);
  assert.deepEqual(m('<7d'), [now - 7 * day, undefined, 0]);
  assert.deepEqual(m('>1y'), [undefined, new Date(2025, 9, 14, 15, 30).getTime(), 0], 'older than a year');
  assert.deepEqual(m('thisweek'), [midnight - 2 * day, undefined, 0], 'Monday 12th');
  assert.deepEqual(m('lastmonth'), [new Date(2026, 8, 1).getTime(), new Date(2026, 9, 1).getTime() - 1, 0]);
  assert.deepEqual(m('2025'), [new Date(2025, 0, 1).getTime(), new Date(2026, 0, 1).getTime() - 1, 0]);
  assert.deepEqual(m('2025-03'), [new Date(2025, 2, 1).getTime(), new Date(2025, 3, 1).getTime() - 1, 0]);
  assert.deepEqual(m('2025-03-14'), [new Date(2025, 2, 14).getTime(), new Date(2025, 2, 15).getTime() - 1, 0]);
  assert.deepEqual(m('2025-01..2025-03'), [new Date(2025, 0, 1).getTime(), new Date(2025, 3, 1).getTime() - 1, 0]);
  assert.deepEqual(m('>2025-06'), [new Date(2025, 6, 1).getTime(), undefined, 0]);
  assert.deepEqual(m('<2025-06'), [undefined, new Date(2025, 5, 1).getTime() - 1, 0]);
  assert.deepEqual(m('2025', 'created'), [new Date(2025, 0, 1).getTime(), new Date(2026, 0, 1).getTime() - 1, 0]);
  assert.equal(m('2025-13')[2], 1);
  assert.equal(m('2025-02-30')[2], 1);
  assert.equal(m('someday')[2], 1);
  assert.equal(parseTokens('dm:today dc:7d', false, now).chips.length, 2);
});

ok('is: and negation', () => {
  const p = parseTokens('is:hidden !is:readonly is:cloud !is:folder', false, now);
  assert.equal(p.attrAll, 0x2);
  assert.equal(p.attrNone, 0x1 | 0x10);
  assert.equal(p.attrAny, 0x1000 | 0x40000 | 0x400000);
  const local = parseTokens('is:local', false, now);
  assert.equal(local.attrNone, 0x1000 | 0x40000 | 0x400000);
  assert.deepEqual(parseTokens('is:folder', false, now).kinds, ['folders']);
  assert.equal(parseTokens('is:file', false, now).attrNone, 0x10);
  assert.equal(parseTokens('is:nonsense', false, now).bad.length, 1);
  assert.equal(parseTokens('!kind:pdf', false, now).bad.length, 1);
});

ok('in: becomes a path term', () => {
  assert.equal(parseTokens('in:downloads report', false, now).text, '\\downloads\\ report');
  assert.equal(parseTokens('in:"my docs"', false, now).text, '"\\my docs\\"');
  assert.equal(parseTokens('in:D:\\Work\\', false, now).text, 'D:\\Work\\', 'a drive path is kept whole');
  assert.equal(parseTokens('in:D:/Work', false, now).text, 'D:\\Work\\');
  assert.equal(parseTokens('path:projects/x', false, now).text, '\\projects\\x\\');
});

ok('half-typed tokens', () => {
  assert.equal(parseTokens('size:', false, now).bad.length, 0);
  assert.equal(parseTokens('report size:', false, now).text, 'report');
  assert.equal(parseTokens('kind:ph', true, now).bad.length, 0, 'ignored while typing');
  assert.equal(parseTokens('kind:ph', false, now).bad.length, 1);
  assert.equal(parseTokens('kind:ph report', true, now).bad.length, 1, 'only the last token is forgiven');
  assert.equal(parseTokens('foo:bar', false, now).text, 'foo:bar', 'unknown keys stay words');
});

ok('removing a chip', () => {
  assert.equal(removeToken('report kind:pdf size:>1mb', 1), 'report size:>1mb');
  assert.equal(removeToken('"a b" kind:pdf', 0), 'kind:pdf');
});

ok('highlight words skip what is not a match word', () => {
  assert.deepEqual(nameTerms(String.raw`report !draft regex:^a \src\ "my file"`), ['report', 'my file']);
  assert.deepEqual(nameTerms('*.pdf|notes? "!x"'), ['.pdf', 'notes', '!x']);
  const p = parseTokens('report !draft regex:^a|b *.pdf|*.doc !is:hidden', false, now);
  assert.equal(p.text, 'report !draft regex:^a|b *.pdf|*.doc', 'the backend reads these');
  assert.equal(p.bad.length, 0);
  assert.equal(p.attrNone, 2);
});

ok('content: becomes a filter, not a name word', () => {
  const p = parseTokens('invoice content:"net 30" contains:ACME kind:code', false, now);
  assert.equal(p.text, 'invoice');
  assert.deepEqual(p.content, ['net 30', 'ACME']);
  assert.equal(p.chips.length, 3);
  assert.equal(parseTokens('content:', true, now).content.length, 0, 'half typed');
  assert.equal(parseTokens('!content:x', false, now).bad.length, 1, 'no negation');
});

ok('suggestions', () => {
  assert.deepEqual(suggest('rege').map((s) => s.insert), ['regex:']);
  assert.deepEqual(suggest('ki').map((s) => s.insert), ['kind:']);
  assert.deepEqual(suggest('report si').map((s) => s.insert), ['size:']);
  assert.deepEqual(suggest('kind:p').map((s) => s.insert), ['kind:photos ', 'kind:pdf ', 'kind:ppt ']);
  assert.deepEqual(suggest('in:do', ['downloads', 'documents', 'desktop']).map((s) => s.insert), ['in:downloads ', 'in:documents ']);
  assert.deepEqual(suggest('kind:pdf'), [], 'complete value, nothing to add');
  assert.deepEqual(suggest('report '), []);
  assert.deepEqual(suggest(''), []);
  assert.equal(applySuggestion('report ki', suggest('report ki')[0]), 'report kind:');
  assert.equal(applySuggestion('kind:p', suggest('kind:p')[1]), 'kind:pdf ');
  assert.equal(suggest('!is:hi')[0].insert, '!is:hidden ');
});

ok('a search with menu state written out as one text', () => {
  const custom = [{ id: 'c1', extensions: ['epub', 'mobi'] }];
  assert.equal(fullQuery(' report ', ['pdf', 'word', 'c:c1', 'x:azw3'], custom, 'gt10m', '7d'), 'report kind:pdf,word ext:epub,mobi,azw3 size:>10mb modified:7d');
  assert.equal(fullQuery('', [], custom, 'any', 'any'), '');
  assert.equal(fullQuery('a', ['c:gone'], custom, 'any', 'old'), 'a modified:>1y', 'an unknown custom type adds nothing');
  // and it parses back to the same filters
  const p = parseTokens(fullQuery('report', ['pdf'], custom, 'gt1g', 'year'), false, now);
  assert.deepEqual([p.text, p.kinds, p.minSize], ['report', ['pdf'], 1073741825]);
});
