import test from 'node:test';
import assert from 'node:assert/strict';
globalThis.document ??= { addEventListener() {}, querySelectorAll: () => [] };
const { hintOrder } = await import('../start.js');

test('Startseite: Fehlendes an der Seite vor den Fotos, „Von unterwegs“ zuletzt', () => {
  const [photos, place, tip] = [{ photos: true }, { id: 'ort' }, { id: 'unterwegs' }];
  const saved = { id: 'sicherung' };
  assert.deepEqual(hintOrder([place, saved], tip), { above: place, below: [saved, tip] });
  assert.deepEqual(hintOrder([], tip), { above: tip, below: [] });
  assert.deepEqual(hintOrder([], null).below, []);
});

test('steht oben schon die Zeile „Von unterwegs“, rückt nur der Fotohinweis nach unten', () => {
  const [photos, place] = [{ photos: true }, { id: 'ort' }];
  assert.deepEqual(hintOrder([photos], null, {}), { above: null, below: [photos] });
  assert.deepEqual(hintOrder([photos, place], null, {}), { above: place, below: [photos] });
});

test('Neuer Rahmen: erst die Frage nach dem Ort allein, dann nur der Hinweis auf Fotos', () => {
  const [ask, photos, tip] = [{ first: true }, { photos: true }, { id: 'unterwegs' }];
  assert.deepEqual(hintOrder([photos, ask], tip), { above: ask, below: [] });
  assert.deepEqual(hintOrder([photos], tip), { above: photos, below: [] });
});
