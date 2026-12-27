import test from 'node:test';
import assert from 'node:assert/strict';
globalThis.document ??= { addEventListener() {}, querySelectorAll: () => [] };
const { hintOrder } = await import('../start.js');

test('Startseite: Fehlendes an der Seite vor den Fotos, „Von unterwegs“ zuletzt', () => {
  const [photos, place, tip] = [{ photos: true }, { id: 'ort' }, { id: 'unterwegs' }];
  assert.deepEqual(hintOrder([photos, place], tip), { above: place, below: [photos, tip] });
  assert.deepEqual(hintOrder([photos], tip), { above: photos, below: [tip] });
  assert.deepEqual(hintOrder([], tip), { above: tip, below: [] });
  assert.deepEqual(hintOrder([], null).below, []);
});

test('steht oben schon die Zeile „Von unterwegs“, rückt nur der Fotohinweis nach unten', () => {
  const [photos, place] = [{ photos: true }, { id: 'ort' }];
  assert.deepEqual(hintOrder([photos], null, {}), { above: null, below: [photos] });
  assert.deepEqual(hintOrder([photos, place], null, {}), { above: place, below: [photos] });
});
