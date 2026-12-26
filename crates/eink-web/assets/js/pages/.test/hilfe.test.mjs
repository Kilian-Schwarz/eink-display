import { test } from 'node:test';
import assert from 'node:assert/strict';
import { check, contrast } from '../hilfe.js';

const canvas = { width: 800, height: 480, background: '#FFFFFF' };
const text = (id, x, y, width = 200, height = 40, props = {}) => ({ id, type: 'text', x, y, width, height, rotation: 0, zIndex: 1, visible: true, locked: false, properties: { text: 'Hallo', fontSize: 24, color: '#000000', ...props } });
/** Jeder Hinweis verschwindet durch seinen eigenen Knopf. */
const solved = (list, rule) => { const hit = check(list, canvas).find((x) => x.rule === rule); assert.ok(hit, `${rule} fehlt`); const next = hit.fix(list); assert.equal(check(next, canvas).some((x) => x.rule === rule), false, `${rule} bleibt`); return next; };

test('Saubere Seite: kein Hinweis', () => assert.deepEqual(check([text('a', 20, 20), text('b', 20, 80), text('c', 20, 140)], canvas), []));
test('Zu klein, ragt hinaus, zu wenig Kontrast', () => {
  assert.equal(solved([text('a', 20, 20, 200, 40, { fontSize: 11 })], 'klein')[0].properties.fontSize, 18);
  assert.equal(solved([text('a', 700, 20, 200, 40, { text: 'Hallo zusammen' })], 'rand')[0].x, 600);
  assert.equal(solved([text('a', 20, 20, 200, 40, { color: '#CCCCCC' })], 'kontrast')[0].properties.color, '#000000');
  assert.ok(contrast('#000', '#fff') > 20.9);
});
test('Weiß auf schwarzer Fläche ist in Ordnung, auf einem Foto wird nicht geraten', () => {
  const under = (type, props) => ({ ...text('u', 0, 0, 400, 200), type, zIndex: 0, properties: props });
  const white = text('a', 20, 20, 200, 40, { color: '#FFFFFF' });
  assert.deepEqual(check([under('shape', { fill: '#000000' }), white], canvas), []);
  assert.deepEqual(check([under('image', { image: 'x.jpg' }), white], canvas), []);
});
test('Überlappung: rückt weg, teilt sich sonst den Platz, Gesperrtes bleibt', () => {
  assert.equal(solved([text('a', 20, 20), text('b', 20, 35)], 'ueberlappt')[1].y, 68);
  solved([text('a', 0, 0, 800, 300), text('b', 0, 200, 800, 280)], 'ueberlappt');
  const locked = { ...text('b', 20, 35), locked: true };
  assert.equal(solved([text('a', 20, 20), locked], 'ueberlappt')[1], locked);
});
test('Fast gleiche Abstände werden gleich, große Unterschiede bleiben', () => {
  assert.equal(solved([text('a', 20, 20), text('b', 20, 75), text('c', 20, 140)], 'abstand')[1].y, 80);
  assert.deepEqual(check([text('a', 20, 20), text('b', 20, 80), text('c', 20, 400)], canvas), []);
});
test('Schmuck und gewollte Unruhe werden nicht gemeldet', () => {
  assert.deepEqual(check([text('a', -90, 20, 400, 400, { text: '7', fontSize: 380 }), text('b', 60, 60)], canvas), []);
  assert.deepEqual(check([{ ...text('s', 300, 300, 100, 20), type: 'shape', rotation: 12, properties: { fill: '#000000' } }, text('a', 20, 20), text('b', 20, 75), text('c', 20, 140)], canvas), []);
  assert.deepEqual(check([text('a', 20, 20, 200, 60), text('b', 20, 95, 200, 40), text('c', 20, 160, 200, 90)], canvas), []);
});
test('Alle mitgelieferten Vorlagen kommen ohne Hinweis aus', async () => {
  const { readFile } = await import('node:fs/promises'); const { complete } = await import('../baukasten/felder.js');
  const root = new URL('../../../templates/', import.meta.url); const read = async (name) => JSON.parse(await readFile(new URL(name, root), 'utf8'));
  for (const t of await read('index.json')) { const page = await read(`${t.dir ? `${t.dir}/` : ''}${t.id}.json`); assert.deepEqual(check(complete(page.elements), page.canvas).map((x) => `${t.id}: ${x.text} ${x.ids}`), []); }
});
