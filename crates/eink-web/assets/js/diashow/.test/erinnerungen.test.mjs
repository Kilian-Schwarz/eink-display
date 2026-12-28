// node --test assets/js/diashow/.test/erinnerungen.test.mjs
import '../../../../dev/sprache/deutsch.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import * as m from '../erinnerungen.js';
import { slideNote, slideState } from '../rotation.js';

const zone = 'Europe/Berlin';
const photo = (filename, taken_at, more) => ({ filename, uploaded_at: '2026-01-01T00:00:00Z', taken_at, hidden: false, ...more });
const field = (album, everyMinutes = 1440) => ({ id: '1', type: 'image', x: 0, y: 0, width: 80, height: 60, zIndex: 1, visible: true, properties: { source: { kind: 'album', album, everyMinutes, order: 'shuffle' } } });
const state = (album, photos, at, albums = [], every) => slideState(field(album, every), [field(album, every)], { photos, albums }, zone, new Date(at));

test('gleiches Foto und gleicher Text wie im Rust-Programm (eink-render/tests/memories.rs)', () => {
  let lines = 0;
  for (const c of JSON.parse(readFileSync(new URL('./werte.json', import.meta.url), 'utf8'))) {
    const photos = c.photos.map(([name, uploaded_at, taken]) => photo(name, taken, { uploaded_at }));
    for (const [at, name, line] of c.shown) {
      const s = state(c.album, photos, at, [], c.every);
      assert.deepEqual([s.photo.filename, s.memory?.line || ''], [name, line], `${c.album} ${c.every} ${photos.length} ${at}`);
      if (line) lines++;
    }
  }
  assert.ok(lines > 20, `${lines}`);
});
test('Kennung: Text und Ersatzalbum, hin und zurück', () => {
  for (const id of ['erinnerungen', 'erinnerungen-ohne', 'erinnerungen:album_1', 'erinnerungen-ohne:album_1']) assert.equal(m.memoriesId(m.memoriesOf(id)), id);
  assert.deepEqual(m.memoriesOf('erinnerungen:erinnerungen'), { spare: 'alle', line: true });
  for (const id of ['alle', 'erinnerungen2', '', undefined]) assert.equal(m.memoriesOf(id), null);
});
test('Tage mit passendem Foto: ±3 Tage, Jahreswechsel, 29.02., Ausgeblendetes zählt nicht', () => {
  const now = new Date('2027-06-10T10:00:00Z');
  const days = (...photos) => m.memoryDays(photos, zone, now);
  assert.equal(days(photo('a', '2024-06-20T12:00:00Z')), 7);
  assert.equal(days(photo('a', '2024-06-20T12:00:00Z'), photo('b', '2022-06-21T12:00:00Z')), 8);
  assert.equal(days(photo('a', '2024-01-01T12:00:00Z')), 7);
  assert.equal(days(photo('a', '2024-02-29T12:00:00Z')), 7);
  assert.equal(days(photo('a', '2027-06-01T12:00:00Z')), 7);
  assert.equal(days(photo('a', null), photo('b', '2024-06-20T12:00:00Z', { hidden: true }), photo('c', '2024-06-20T12:00:00Z', { no_memory: true })), 0);
  // Gegenprobe: Tag für Tag gefragt.
  const some = ['2020-02-29', '2024-06-09', '2026-12-30', '2027-03-04', '2019-06-13'].map((d) => photo(d, `${d}T12:00:00Z`));
  let n = 0; for (let i = 0; i < 365; i++) if (m.memories(some, zone, new Date(now.getTime() + i * 864e5)).length) n++;
  assert.equal(m.memoryDays(some, zone, now), n);
});
test('Hinweise und Ersatzalbum', () => {
  const photos = [photo('a', '2024-06-10T12:00:00Z'), photo('b', null)];
  const albums = [{ id: 'x', name: 'X', photos: ['b'] }];
  const today = state('erinnerungen:x', photos, '2027-06-10T10:00:00Z', albums);
  assert.equal(today.photo.filename, 'a');
  assert.equal(slideNote(today), null);
  const other = state('erinnerungen:x', photos, '2027-08-10T10:00:00Z', albums);
  assert.equal(other.photo.filename, 'b');
  assert.match(slideNote(other).text, /Heute gibt es kein/);
  assert.equal(state('erinnerungen:weg', photos, '2027-08-10T10:00:00Z', albums).photos.length, 2);
  assert.match(slideNote(state('erinnerungen', [photo('b', null)], '2027-08-10T10:00:00Z')).text, /Noch passt keines/);
});
