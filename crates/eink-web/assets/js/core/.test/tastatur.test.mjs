// node --test assets/js/core/.test/tastatur.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { heightClass, shift } from '../tastatur.js';

test('Feld im Bild bleibt stehen, darunter und darüber rollt es heran', () => {
  assert.equal(shift({ from: 100, to: 148, top: 0, bottom: 380 }), 0);
  assert.equal(shift({ from: 500, to: 548, top: 0, bottom: 380 }), 168);
  assert.equal(shift({ from: 40, to: 88, top: 100, bottom: 380 }), -60);
});
test('Die Beschriftung kommt mit, wenn beides passt', () => {
  assert.equal(shift({ label: 80, from: 104, to: 152, top: 100, bottom: 380 }), -20);
  assert.equal(shift({ label: 80, from: 104, to: 152, top: 100, bottom: 160 }), 0);
});
test('Ein Feld höher als der Platz: der Browser führt die Eingabemarke, solange genug zu sehen ist', () => {
  assert.equal(shift({ from: -200, to: 400, top: 0, bottom: 300 }), 0);
  assert.equal(shift({ from: 250, to: 900, top: 0, bottom: 300 }), 250);
});
test('Wenig Höhe zählt an der Schrift, nicht in Punkten', () => {
  assert.equal(heightClass(844 / 16), ''); assert.equal(heightClass(664 / 16), 'knapp'); assert.equal(heightClass(568 / 16), 'knapp');
  assert.equal(heightClass(380 / 16), 'winzig'); assert.equal(heightClass(844 / 32), 'winzig');
});
