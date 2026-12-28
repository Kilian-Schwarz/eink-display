import '../../../../dev/sprache/deutsch.mjs';
// node --test assets/js/plan/.test/ideas.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ideas, nextOccasion } from '../ideas.js';
import { easter } from '../model.js';

const photo = (n, hidden = false) => ({ filename: `${n}.jpg`, hidden });
const page = (id, name, updated_at = '2026-01-01T00:00:00Z') => ({ id, name, updated_at });
const data = (more = {}, entries = []) => ({ plan: { entries, playlists: [] }, catalog: { designs: [], albums: [], photos: [], folders: [], ...more } });
const birthday = { name: 'Geburtstag Oma', enabled: true, when: { dates: { from: '12-28', to: '12-28', yearly: true } } };
const templates = [{ id: 'countdown', name: 'Countdown mit Foto', about: 'Noch so viele Tage bis zum Urlaub, Fest oder Geburtstag' }, { id: 'silvester', name: 'Silvester', about: '' }];

test('Ostern', () => { assert.deepEqual([2026, 2027, 2038].map(easter), ['2026-04-05', '2027-03-28', '2038-04-25']); });
test('nächster Anlass: Geburtstag vor Silvester, weit weg gar nichts', () => {
  assert.equal(nextOccasion([birthday], '2026-12-25').name, 'Geburtstag Oma');
  assert.equal(nextOccasion([{ ...birthday, enabled: false }], '2026-12-25').name, 'Silvester');
  assert.equal(nextOccasion([], '2026-06-15'), null);
});
test('nichts vorschlagen, was leer wäre oder fehlt', () => {
  assert.deepEqual(ideas(data(), { today: '2026-06-15' }), []);
  assert.deepEqual(ideas(data({ photos: [photo(1), photo(2, true)] }), { today: '2026-06-15' }), []);
  assert.deepEqual(ideas(data(), { today: '2026-12-25' }), []); // Anlass, aber weder Seite noch Vorlage
});
test('Seite zum Anlass geht vor Vorlage; keine Seite doppelt; Ausgewähltes nicht', () => {
  const designs = [page('a', 'Küche', '2026-12-01T00:00:00Z'), page('b', 'Unser Silvester'), page('c', 'Flur', '2026-11-01T00:00:00Z')];
  const list = ideas(data({ designs, photos: [photo(1), photo(2)] }), { today: '2026-12-25', shownId: 'a', templates });
  assert.deepEqual(list.map((x) => [x.key, x.show?.id]), [['fotos', undefined], ['anlass', 'b'], ['gezeigt', 'a'], ['zuletzt', 'c']]);
  assert.equal(list[1].why, 'Am 31. Dezember ist Silvester');
  assert.ok(!ideas(data({ designs }), { today: '2026-12-25', shownId: 'a', now: true }).some((x) => x.show?.id === 'a'));
  assert.ok(!ideas(data({ designs }), { today: '2026-12-25', current: { type: 'design', id: 'c' } }).some((x) => x.show?.id === 'c'));
});
test('Vorlage zum Anlass, wenn noch keine Seite passt', () => {
  assert.equal(ideas(data(), { today: '2026-12-29', templates }).find((x) => x.key === 'anlass').template.id, 'silvester');
  assert.equal(ideas(data({}, [birthday]), { today: '2026-12-25', templates }).find((x) => x.key === 'anlass').template.id, 'countdown');
});
test('Die Liste des Rahmens zählt mit, der Plan geht vor', () => {
  const people = [{ name: 'Emil', day: '12-27', kind: 'birthday' }, { name: 'Hochzeit', day: '12-26', kind: 'anniversary' }];
  assert.equal(nextOccasion([], '2026-12-27', people).says('Heute'), 'Heute hat Emil Geburtstag');
  assert.equal(nextOccasion([], '2026-12-25', people).says('Morgen'), 'Morgen ist Jahrestag: Hochzeit');
  assert.equal(nextOccasion([birthday], '2026-12-28', people).name, 'Geburtstag Oma');
});
