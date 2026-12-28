// node --test assets/js/pages/.test/logic.test.mjs   (Ordner mit Punkt: build.rs packt ihn nicht ein)
import '../../../../dev/sprache/deutsch.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import * as g from '../geometry.js';
import * as m from '../model.js';
import { ELEMENTS, STATE_TEXT, showsTime } from '../catalog.js';

const el = (id, x, y, width, height, more = {}) => ({ id, type: 'shape', x, y, width, height, rotation: 0, zIndex: 1, locked: false, visible: true, groupId: null, properties: {}, ...more });
const canvas = { width: 800, height: 480 };
let n = 0;
const makeId = () => `n${++n}`;
const near = (a, b, d = 1) => assert.ok(Math.abs(a - b) <= d, `${a} ~ ${b}`);

test('Mehrfachauswahl verschieben: absolute Positionen, Unberührtes bleibt dasselbe Objekt', () => {
  const list = [el('a', 9, 102, 10, 10), el('b', 68, 5, 10, 10), el('c', 1.5, 2.5, 3.5, 4.5)];
  const next = m.update(list, ['a', 'b'], (e) => g.move(e, 10, -3));
  assert.deepEqual(next.map((e) => [e.x, e.y]), [[19, 99], [78, 2], [1.5, 2.5]]);
  assert.equal(next[2], list[2]);
});
test('Größe ändern hält die Gegenseite, auch gedreht', () => {
  const a = g.resize(el('a', 100, 100, 200, 80), 'nw', -20, -10);
  assert.deepEqual([a.x, a.y, a.width, a.height], [80, 90, 220, 90]);
  for (const rotation of [30, 90, 215]) for (const [h, fixed] of [['se', 0], ['nw', 2], ['ne', 3], ['sw', 1]]) {
    const e = el('a', 300, 200, 200, 80, { rotation });
    const r = g.resize(e, h, 23, 17);
    near(g.corners(r)[fixed].x, g.corners(e)[fixed].x, 1.5); near(g.corners(r)[fixed].y, g.corners(e)[fixed].y, 1.5);
  }
});
test('Griff an einer Seite lässt das andere Maß und krumme Werte stehen', () => {
  const r = g.resize(el('a', 10.5, 20.5, 100, 150.5), 'e', 30, 99);
  assert.deepEqual([r.x, r.y, r.width, r.height], [10.5, 20.5, 130, 150.5]);
});
test('Mindestgröße und Seitenverhältnis', () => {
  assert.equal(g.resize(el('a', 0, 0, 50, 50), 'se', -500, -500).width, 8);
  const r = g.resize(el('a', 0, 0, 200, 100), 'se', 100, 0, { ratio: true });
  assert.deepEqual([r.width, r.height], [300, 150]);
});
test('Drehen hält die Mitte und kommt nach 360 Grad zurück', () => {
  let e = el('a', 100, 100, 200, 80);
  const c = g.center(e);
  for (let i = 1; i <= 24; i++) { e = g.rotateTo(e, i * 15); near(g.center(e).x, c.x, 2); near(g.center(e).y, c.y, 2); }
  assert.equal(e.rotation, 0); near(e.x, 100, 3); near(e.y, 100, 3);
  assert.equal(g.pointerAngle(el('a', 0, 0, 100, 100), { x: 150, y: 52 }), 90);
});
test('Treffer, Überstand, Einpassen', () => {
  assert.ok(g.contains(el('a', 100, 100, 100, 20, { rotation: 90 }), { x: 90, y: 150 }));
  assert.ok(!g.contains(el('a', 100, 100, 100, 20, { rotation: 90 }), { x: 150, y: 110 }));
  assert.deepEqual(g.overhang(el('a', -10, 50, 200, 480), canvas), { left: 10, top: 0, right: 0, bottom: 50 });
  assert.equal(g.overhang(el('a', 0, 0, 800, 480), canvas), null);
  for (const e of [el('a', -10, 50, 200, 700), el('b', 700, 400, 300, 200, { rotation: 40 }), el('c', 900, -90, 50, 50)]) assert.equal(g.overhang(g.fitInside(e, canvas), { width: 802, height: 482 }), null);
});
test('Einrasten an Seite, Nachbarn und Raster', () => {
  const lines = g.guidesFor([el('b', 300, 200, 100, 50)], canvas);
  assert.deepEqual(g.snapMove({ x: 297, y: 120, w: 60, h: 20 }, lines), { dx: 3, dy: 0, lines: { x: 300, y: null } });
  assert.equal(g.snapMove({ x: 113, y: 111, w: 7, h: 7 }, { x: [], y: [] }, { grid: 20 }).dx, 7);
  assert.equal(g.snapEdge({ x: 0, y: 0, w: 296, h: 10 }, 'e', lines).dx, 4);
});
test('Ausrichten an der Seite und aneinander, Verteilen', () => {
  assert.equal(g.align([el('a', 10, 10, 100, 40)], 'center', canvas)[0].x, 350);
  const r = g.align([el('a', 10, 10, 100, 40), el('b', 50, 100, 20, 40)], 'right', canvas);
  assert.deepEqual(r.map((e) => e.x), [10, 90]);
  assert.deepEqual(g.distribute([el('a', 0, 0, 10, 10), el('c', 90, 0, 10, 10), el('b', 20, 0, 10, 10)], 'x').map((e) => e.x), [0, 90, 45]);
});
test('Ebenen: Reihenfolge, Gleichstand, ohne Wirkung unverändert', () => {
  const list = [el('a', 0, 0, 1, 1, { zIndex: 5 }), el('b', 0, 0, 1, 1, { zIndex: 1 }), el('c', 0, 0, 1, 1, { zIndex: 5 })];
  const order = (l) => m.paintOrder(l).map((e) => e.id).join('');
  assert.equal(order(list), 'bac');
  assert.equal(order(m.reorder(list, ['b'], 'front')), 'acb');
  assert.equal(order(m.reorder(list, ['c'], 'down')), 'bca');
  assert.equal(order(m.reorder(list, ['b', 'a'], 'up')), 'cba');
  assert.equal(m.reorder(list, ['c'], 'up'), list);
  assert.deepEqual(m.reorder(list, ['b'], 'front').map((e) => e.id), ['a', 'b', 'c']);
});
test('Duplizieren: echte Elemente, neue Kennungen, unbekannte Felder kommen mit', () => {
  const list = [el('a', 0, 0, 10, 10, { conditions: [{ x: 1 }], locked: true }), el('b', 5, 5, 10, 10)];
  const { elements, ids } = m.duplicate(list, ['a', 'b'], makeId);
  assert.equal(elements.length, 4); assert.equal(new Set(elements.map((e) => e.id)).size, 4);
  const copy = elements.find((e) => e.id === ids[0]);
  assert.deepEqual([copy.type, copy.x, copy.conditions, copy.locked], ['shape', 20, [{ x: 1 }], false]);
  copy.conditions[0].x = 9; assert.equal(list[0].conditions[0].x, 1);
});
test('Löschen lässt Gesperrtes stehen', () => {
  const r = m.remove([el('a', 0, 0, 1, 1), el('b', 0, 0, 1, 1, { locked: true }), el('c', 0, 0, 1, 1)], ['a', 'b']);
  assert.deepEqual([r.elements.map((e) => e.id), r.locked], [['b', 'c'], ['b']]);
});
test('Rückgängig und Wiederholen verlustfrei, Tippen ist ein Schritt', () => {
  let now = 0;
  const u = m.createUndo({ v: 0, h: 150.5, x: null }, { clock: () => now });
  u.push({ v: 1 }, 'text'); now = 100; u.push({ v: 2 }, 'text'); now = 5000; u.push({ v: 3 }, 'text');
  assert.equal(u.push({ v: 3 }), false);
  assert.deepEqual([u.undo().v, u.undo()], [2, { v: 0, h: 150.5, x: null }]); assert.equal(u.canUndo, false);
  assert.equal(u.redo().v, 2); u.push({ v: 9 }); assert.equal(u.canRedo, false); assert.equal(u.undo().v, 2);
});
test('Unbekanntes bleibt: Seite, Fläche, Element, Einstellungen', () => {
  const design = { id: 'x', name: 'A', version: 2, canvas: { width: 800, height: 480, background: '#fff', neu: 1 }, elements: [el('a', 1, 2, 3, 4, { conditions: [1], properties: { text: 'x', geheim: { a: 1 } }, type: 'text' })], conditionalRules: [{ z: 1 }], updated_at: 'u' };
  const before = JSON.stringify(design);
  assert.equal(JSON.stringify(m.withContent(design, m.content(design))), before);
  const next = m.withContent(design, { ...m.content(design), elements: m.update(design.elements, ['a'], (e) => m.setText(e, 'neu')) });
  assert.equal(JSON.stringify(design), before);
  assert.equal(JSON.stringify(next), before.replace('"text":"x"', '"text":"neu"'));
});
test('Text: altes Feld content wird dort geschrieben, wo es steht', () => {
  const old = el('a', 0, 0, 1, 1, { type: 'text', properties: { content: 'Hallo' } });
  assert.equal(m.textOf(old), 'Hallo'); assert.deepEqual(m.setText(old, '').properties, { content: '' });
  assert.deepEqual(m.setText(el('a', 0, 0, 1, 1), 'x').properties, { text: 'x' });
});
test('Ort gilt überall, Abweichungen sind erkennbar', () => {
  const w = (id, p) => el(id, 0, 0, 1, 1, { type: 'widget_weather', properties: p });
  const home = { name: 'Musterstadt', lat: 50, lon: 10 }; const next = { name: 'Neustadt', lat: 51, lon: 11 };
  const list = [w('a', { latitude: '50.0', longitude: 10 }), w('b', { latitude: 48, longitude: 9, locationName: 'See' }), w('c', {})];
  assert.deepEqual(list.map((e) => m.placeState(e, home)), ['frame', 'own', 'none']);
  assert.deepEqual(m.otherPlaces(list, home).map((e) => e.id), ['b']);
  assert.deepEqual(m.movePlace(list, home, next).map((e) => e.properties.latitude), [51, 48, 51]);
  assert.equal(m.placeState(m.ownPlace(list[0], next), home), 'own');
});
test('Schirm-Hinweis folgt dem Ort und sagt, warum er fehlt', () => {
  const e = m.create('widget_umbrella', [], { width: 800, height: 480 }, () => 'u'); const p = e.properties;
  assert.ok(m.usesPlace(e)); assert.equal(m.placeState(m.followPlace(e, { name: 'A', lat: 1, lon: 2 }), { lat: 1, lon: 2 }), 'frame');
  for (const f of ELEMENTS.widget_umbrella.fields.filter((x) => x.key)) assert.ok(f.options.some((o) => o.value === String(p[f.key])), f.key);
  assert.doesNotMatch(STATE_TEXT.hidden.text({}, e), /Regen/); assert.match(STATE_TEXT.hidden.text({}, m.followPlace(e, { name: 'A', lat: 1, lon: 2 })), /kein Regen/);
});
test('Kalender finden und Adressen prüfen', () => {
  assert.equal(m.calendarsIn([{ name: 'A', elements: [el('a', 0, 0, 1, 1, { properties: { icalUrl: 'https://k.example/a.ics' } }), el('b', 0, 0, 1, 1, { properties: { icalUrl: 'https://k.example/a.ics' } })] }]).length, 1);
  assert.equal(m.urlProblem('webcal://k.example/a.ics', { calendar: true }), null);
  for (const bad of ['', 'kalender', 'ftp://x.example/a', 'https://calendar.google.com/calendar/u/0/r']) assert.ok(m.urlProblem(bad, { calendar: true }), bad);
});
test('Zieltag lesen, auch in alter deutscher Schreibweise', () => {
  assert.deepEqual(m.readTarget('2027-03-01T08:30:00'), { day: '2027-03-01', time: '08:30' });
  assert.deepEqual(m.readTarget('1.3.2027'), { day: '2027-03-01', time: '' });
  assert.equal(m.readTarget('bald'), null);
});
test('Namen und Uhr-Erkennung', () => {
  assert.equal(m.nameOf(el('a', 0, 0, 1, 1, { type: 'text', properties: { text: 'Guten\nMorgen' } })), 'Text „Guten Morgen“');
  assert.equal(m.nameOf(el('a', 0, 0, 1, 1, { type: 'seltsam' })), 'Unbekanntes Element');
  assert.ok(showsTime('widget_clock', {})); assert.ok(!showsTime('widget_clock', { layout: 'custom', customTemplate: '%dd%' })); assert.ok(!showsTime('widget_timer', { layout: 'days_only' }));
});
test('Neue Elemente aller Arten passen auf die Seite und verdecken sich nicht genau', () => {
  let list = [];
  for (const type of Object.keys(ELEMENTS)) { const e = m.create(type, list, canvas, makeId); assert.equal(g.overhang(e, canvas), null, type); list = [...list, e]; }
  const a = m.create('text', [], canvas, makeId); const b = m.create('text', [a], canvas, makeId); assert.notEqual(a.x, b.x);
});
// Ordner für Seiten
const F = await import('../../core/folders.js');
const folders = [{ id: 'f-alt', name: 'Alt' }, { id: 'f-leer', name: 'Leer' }];
const seiten = [{ id: 'a', folder: null }, { id: 'b', folder: 'f-alt', active: true }, { id: 'c', folder: 'f-alt' }, { id: 'd', folder: 'f-alt' }, { id: 'e', folder: 'f-weg' }];
const ids = (list) => list.map((d) => d.id);

test('Oben: ohne Ordner, dazu gezeigte und Standardseite; verwaiste Ordner zählen nicht', () => {
  const top = F.overview(seiten, folders, { shownId: 'c' });
  assert.deepEqual(ids(top.pages), ['a', 'b', 'c', 'e']);
  assert.deepEqual(top.tiles.map((t) => [t.id, t.pages.length]), [['f-alt', 3], ['f-leer', 0]]);
});
test('Ordner öffnen, gelöschter Ordner', () => {
  assert.deepEqual(ids(F.overview(seiten, folders, { folderId: 'f-alt' }).pages), ['b', 'c', 'd']);
  assert.equal(F.overview(seiten, folders, { folderId: 'f-weg' }).missing, true);
});
test('Auswahllisten: leere Ordner fehlen', () => {
  const g2 = F.pickGroups(seiten, folders, null);
  assert.deepEqual(ids(g2.top), ['a', 'b', 'e']);
  assert.deepEqual(g2.groups.map((t) => t.id), ['f-alt']);
});
test('Rückgängig legt jede Seite dorthin zurück, wo sie war', () => {
  assert.deepEqual(F.undoMoves(seiten, folders, ['a', 'c', 'd', 'e']), [{ folder: null, pages: ['a', 'e'] }, { folder: 'f-alt', pages: ['c', 'd'] }]);
});
