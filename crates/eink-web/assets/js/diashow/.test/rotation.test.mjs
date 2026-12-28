// node --test assets/js/diashow/.test/rotation.test.mjs
import '../../../../dev/sprache/deutsch.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as r from '../rotation.js';

const zone = 'Europe/Berlin';
const photo = (n, more) => ({ filename: `${n}.jpg`, original_name: `${n}.jpg`, hidden: false, taken_at: null, uploaded_at: `2026-01-0${n}T10:00:00Z`, ...more });
const photos = [photo(3), photo(1, { taken_at: '2026-06-01T10:00:00Z' }), photo(2, { hidden: true }), photo(4)];
const albums = [{ id: 'a', name: 'A', photos: ['3.jpg', '2.jpg', '1.jpg', 'weg.jpg'] }, { id: 'leer', name: 'Leer', photos: [] }];
const field = (id, source, more) => ({ id, type: 'image', x: 5, y: 6, width: 100, height: 80, zIndex: 1, visible: true, properties: { image: 'x.jpg', source: { kind: 'album', album: 'a', everyMinutes: 60, order: 'name', ...source } }, ...more });

test('Album: ohne Ausgeblendetes und Papierkorb, nach Name oder Datum', () => {
  assert.deepEqual(r.photosOf('a', { photos, albums }).map((p) => p.filename), ['1.jpg', '3.jpg']);
  assert.deepEqual(r.photosOf('alle', { photos, albums }, 'date').map((p) => p.filename), ['3.jpg', '4.jpg', '1.jpg']);
  assert.deepEqual(r.photosOf('gelöscht', { photos, albums }), []);
});
test('nächstes Foto: Mitternacht Ortszeit, volle drei Stunden, Woche am Donnerstag', () => {
  const now = new Date('2026-12-25T14:07:30Z'); // 15:07 in Berlin, Freitag
  assert.equal(r.nextChange(1440, zone, now).toISOString(), '2026-12-25T23:00:00.000Z');
  assert.equal(r.nextChange(180, zone, now).toISOString(), '2026-12-25T17:00:00.000Z');
  assert.equal(r.nextChange(60, zone, now).toISOString(), '2026-12-25T15:00:00.000Z');
  assert.equal(r.nextChange(10080, zone, now).toISOString(), '2026-12-30T23:00:00.000Z');
});
test('zwei und drei Felder mit demselben Album zeigen verschiedene Fotos', () => {
  for (const order of ['shuffle', 'name']) for (let n = 3; n < 12; n++) {
    let same = 0;
    for (let round = 20000; round < 20400; round++) {
      const at = [0, 1].map((shift) => r.position(n, { album: 'a', every: 60, order, round, shift }));
      if (at[0] === at[1]) same++;
    }
    assert.equal(same, 0, `${order} ${n}`);
  }
});
test('Hinweise: gelöscht, leer, eins, zu viele Felder, verschiedener Takt', () => {
  const note = (els, el = els[0]) => r.slideNote(r.slideState(el, els, { photos, albums }, zone, new Date('2026-12-25T14:07:00Z')))?.text || '';
  assert.match(note([field('1', { album: 'gibtsnicht' })]), /gelöscht/);
  assert.match(note([field('1', { album: 'leer' })]), /kein sichtbares/);
  assert.match(r.slideNote(r.slideState(field('1'), [field('1')], { photos: [photo(1)], albums }, zone)).text, /nur ein Foto/);
  assert.equal(note([field('1'), field('2')]), '');
  assert.match(note([field('1'), field('2'), field('3')]), /teilen sich/);
  assert.match(note([field('1'), field('2', { everyMinutes: 1440 })]), /verschieden/);
  assert.equal(note([field('1'), field('2', {}, { visible: false }), field('3')]), '');
});
test('Umschalten verliert weder Foto noch Ausschnitt, Regler oder Lage', () => {
  const el = { id: '1', type: 'image', x: 5, y: 6, width: 100, height: 80, rotation: 3, properties: { image: 'see.jpg', cropX: 1, cropY: 2, cropW: 30, cropH: 40, resizeMode: 'proportional', adjust: { lift: 20 }, opacity: 0.8, slot: 'foto' } };
  const source = { kind: 'album', album: 'a', everyMinutes: 1440, order: 'date' };
  const slides = r.toSlides(el, source);
  assert.equal(slides.properties.cropX, undefined);
  assert.equal(slides.properties.adjust, undefined);
  assert.equal(slides.properties.resizeMode, 'cover');
  assert.equal(slides.properties.image, 'see.jpg');
  const back = r.toSingle(slides);
  assert.deepEqual({ ...back, properties: { ...back.properties, slides: undefined } }, { ...el, properties: { ...el.properties, slides: undefined } });
  assert.deepEqual(r.toSlides(back, back.properties.slides).properties.source, source);
  // Ohne früheres Foto bleibt das gerade gezeigte stehen.
  assert.equal(r.toSingle(field('1'), '3.jpg').properties.image, '3.jpg');
});
test('Blättern ändert nur die Vorschau', () => {
  const els = [field('1'), field('2')];
  const seen = r.withPeek(els, new Map([['2', '3.jpg']]));
  assert.equal(seen[1].properties.image, '3.jpg');
  assert.equal(seen[1].properties.source, undefined);
  assert.equal(els[1].properties.image, 'x.jpg');
  assert.equal(seen[0], els[0]);
});
test('Folgen und Namen', () => {
  assert.equal(r.costText(1440), null);
  assert.match(r.costText(60, { color: true, perDay: 8 }), /24 neue Bilder.*22 Sekunden.*8 ganze/);
  assert.doesNotMatch(r.costText(180), /22|Schnitt/);
  assert.equal(r.freeName('Diashow', ['diashow', 'Diashow 2']), 'Diashow 3');
});
