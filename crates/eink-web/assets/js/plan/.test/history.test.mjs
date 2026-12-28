import '../../../../dev/sprache/deutsch.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
import { compare, countText, instantOf } from '../history.js';

const e = (id, more) => ({ id, name: id, ...more });
const plan = (entries, more) => ({ entries, playlists: [], default: null, ...more });

test('Zeitstempel und Anzahl', () => {
  assert.equal(instantOf('2027-02-27T18-20-05'), '2027-02-27T18:20:05Z');
  assert.deepEqual(['0 entries', '1 entries', '12 entries', ''].map(countText), ['Ohne Einträge', '1 Eintrag', '12 Einträge', 'Ohne Einträge']);
});
test('Unterschiede zum jetzigen Plan', () => {
  const now = plan([e('a', { show: { type: 'x', id: '1' } }), e('b')]);
  assert.equal(compare(plan([e('a', { show: { id: '1', type: 'x' } }), e('b')]), now).same, true, 'Feldreihenfolge zählt nicht');
  const c = compare(plan([e('a', { show: { type: 'x', id: '2' } }), e('c')]), now);
  assert.deepEqual([[...c.state], c.leaving, c.same], [[['a', 'anders'], ['c', 'neu']], ['b'], false]);
  const turned = compare(plan([e('b'), now.entries[0]]), now);
  assert.deepEqual([turned.order, turned.same], [true, false]);
  assert.equal(compare(plan(now.entries, { default: { type: 'album', id: 'z' } }), now).same, false);
});
