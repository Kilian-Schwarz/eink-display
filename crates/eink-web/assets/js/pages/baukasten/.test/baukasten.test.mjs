// node --test assets/js/pages/baukasten/.test/baukasten.test.mjs
import '../../../../../dev/sprache/deutsch.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as r from '../rezept.js'; import * as g from '../raster.js'; import * as f from '../felder.js';
import { KINDS } from '../inhalte.js'; import { STYLES } from '../stile.js'; import { drawQr, withoutQr } from '../wlan.js'; import { qrBlocks, qrModules, wifiText } from '../qr.js';
const area = (l) => l.reduce((n, c) => n + c.w * c.h, 0);
const strip = (list) => list.map((e) => ({ ...e }));
const find = (list, slot, part) => list.find((e) => e.properties.slot === slot && e.properties.part === part);

test('Jede Aufteilung füllt die Seite ohne Lücke und Überlappung', () => { for (const id of Object.keys(g.LAYOUTS)) { const c = g.cellsOf(id); assert.equal(area(c), 800 * 480, id); for (const a of c) for (const b of c) if (a !== b) assert.ok(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y, id); } });
test('Zusammenlegen und wieder teilen', () => {
  assert.deepEqual(g.partners('vier', 'a').map((c) => c.id), ['b', 'c']);
  const one = g.merge('vier', 'b', 'a'); assert.equal(one, 'vier+a-b'); assert.deepEqual(g.cellsOf(one)[0], { id: 'a', x: 0, y: 0, w: 800, h: 240 }); assert.equal(g.split(one), 'vier');
  assert.equal(g.cellsOf('gross-links').length, 2); assert.equal(g.cellsOf('gross-drei+b-c').length, 3); assert.equal(g.cellsOf('gibtsnicht'), null); assert.equal(g.cellsOf('constructor'), null);
});
test('Seite -> Rezept -> Seite ist dieselbe, für alle Aufteilungen, Stile und Inhalte', () => {
  for (const l of Object.keys(g.LAYOUTS)) for (const s of Object.keys(STYLES)) { const page = r.build(r.start(l, s)); assert.deepEqual(r.build(r.read(page)), page, `${l} ${s}`); assert.deepEqual(r.handmade(page), { changed: 0, removed: 0, added: 0 }); }
  for (const kind of Object.keys(KINDS)) { const page = r.build(r.setKind(r.start('vier'), 'b', kind)); assert.deepEqual(r.build(r.read(page)), page, kind); }
});
test('Alles bleibt im Bild, Schrift bleibt groß genug', () => {
  for (const l of Object.keys(g.LAYOUTS)) for (const s of Object.keys(STYLES)) for (const kind of Object.keys(KINDS)) for (const c of g.cellsOf(l)) {
    for (const e of r.build(r.setKind(r.start(l, s), c.id, kind)).filter((x) => x.properties.slot === `feld-${c.id}` && x.visible)) { assert.ok(e.x >= 0 && e.y >= 0 && (e.rotation || (e.x + e.width <= 801 && e.y + e.height <= 481)) && e.width > 20 && e.height > 15, `${l} ${s} ${kind} ${c.id} ${JSON.stringify([e.x, e.y, e.width, e.height])}`); if (e.properties.fontSize) assert.ok(e.properties.fontSize >= 20, `${l} ${kind} ${e.properties.fontSize}`); }
  }
});
test('„Ein Foto“ bleibt ein Foto, was auch immer danach umgebaut wird', () => {
  const known = { photo: { first: 'z.jpg' } }; const plain = (x) => JSON.parse(JSON.stringify(x)); // so speichert es der Entwurf
  const photos = (l) => f.questions(l).filter((q) => q.kind === 'photo'); const values = (l) => photos(l).map((q) => q.value.album || q.value.name);
  let p = r.rebuild(r.start('vier'), known); for (const c of 'abcd') p = r.rebuild(r.setKind(r.read(p), c, 'photo'), known);
  for (const [i, name] of ['eins.jpg', 'zwei.jpg'].entries()) p = plain(f.answer(p, photos(p)[i], { name }));
  const want = ['eins.jpg', 'zwei.jpg', 'alle', 'alle']; assert.deepEqual(values(p), want);
  const steps = { Stil: (x) => r.setStyle(x, 'karten'), Notiz: (x) => r.setKind(x, 'd', 'note'), 'wieder Foto': (x) => r.setKind(x, 'd', 'photo'), Tausch: (x) => r.swap(r.swap(x, 'a', 'c'), 'a', 'c'), Aufteilung: (x) => r.setLayout(r.setLayout(x, 'gross-zwei'), 'vier') };
  for (const [step, fn] of Object.entries(steps)) { p = plain(r.rebuild(fn(r.read(p)), known)); assert.deepEqual(values(p), step === 'Notiz' ? want.slice(0, 3) : want, step); }
});
test('Inhalt wechseln, tauschen, Aufteilung und Stil ändern verliert nichts, auch Unbekanntes nicht', () => {
  let x = r.setKind(r.start('vier'), 'a', 'note'); let page = r.build(x);
  const q = f.questions(page).find((y) => y.kind === 'text' && y.rows === 4); page = f.answer(page, q, 'Schlüssel liegt bei Kaya');
  page = page.map((e) => (e.properties.part === 'text' ? { ...e, conditions: [{ if: 'x' }], neu: 7, properties: { ...e.properties, eigenes: { tief: 1 } } } : e));
  const text = (p) => p.find((e) => e.properties.text === 'Schlüssel liegt bei Kaya');
  for (const step of [(y) => r.setKind(y, 'a', 'calendar'), (y) => r.setLayout(y, 'ganz'), (y) => r.setStyle(y, 'nacht'), (y) => r.setLayout(y, 'sechs'), (y) => r.swap(y, 'b', 'c'), (y) => r.mergeCells(y, 'a', 'b'), (y) => r.splitCells(y)]) { page = r.build(step(r.read(page))); const t = text(page); assert.ok(t); assert.equal(t.neu, 7); assert.deepEqual(t.conditions, [{ if: 'x' }]); assert.deepEqual(t.properties.eigenes, { tief: 1 }); }
  x = r.read(page); const id = Object.keys(x.cells).find((k) => x.cells[k].kind === 'empty') || 'a'; if (!Object.values(x.cells).some((c) => c.kind === 'note')) x = r.setKind(x, id, 'note');
  assert.equal(text(r.build(x)).visible, true);
});
test('Verkleinern und wieder vergrößern bringt die Inhalte in derselben Reihenfolge zurück', () => { const a = r.start('vier'); const kinds = (x) => Object.values(x.cells).map((c) => c.kind); const page = r.build(a); const back = r.setLayout(r.read(r.build(r.setLayout(r.read(page), 'ganz'))), 'vier'); assert.deepEqual(kinds(back), kinds(a)); });
test('Kennungen bleiben eindeutig', () => { let x = r.start('sechs'); for (const id of 'abcdef') x = r.setKind(x, id, 'note'); const ids = r.build(x).map((e) => e.id); assert.equal(new Set(ids).size, ids.length); });
test('Handgemachtes wird erkannt, eigene Elemente bleiben beim Umbau', () => {
  const page = r.build(r.start('haelften')); const own = { id: 'el-1', type: 'text', x: 5, y: 5, width: 50, height: 30, properties: { text: 'von Hand' } };
  const changed = [...page.map((e) => (e.properties.part === 'termine' ? { ...e, x: e.x + 30 } : e)).filter((e) => e.properties.part !== 'titel'), own];
  assert.deepEqual(r.handmade(changed), { changed: 1, removed: 1, added: 1 });
  assert.ok(r.build(r.setStyle(r.read(changed), 'nacht')).some((e) => e.id === 'el-1' && e.x === 5));
  assert.equal(r.read([own]), null);
});
test('Ausfüllen ändert nur die Antwort, auch nach Umbau von Hand', () => {
  const page = r.build(r.start('gross-links')).map((e) => ({ ...e, x: e.x + 3 })); const q = f.questions(page).find((x) => x.kind === 'photo');
  const next = f.answer(page, q, { album: 'a-1', everyMinutes: 1440, order: 'date', first: 'x.jpg' });
  assert.deepEqual(strip(next.filter((e) => e.type !== 'image')), strip(page.filter((e) => e.type !== 'image')));
  const image = next.find((e) => e.type === 'image'); assert.deepEqual(image.properties.source, { kind: 'album', album: 'a-1', everyMinutes: 1440, order: 'date' }); assert.equal(image.x, page.find((e) => e.type === 'image').x);
  assert.deepEqual(f.questions(next).find((x) => x.kind === 'photo').value.album, 'a-1');
  const fixed = f.answer(next, q, { name: 'y.jpg' }).find((e) => e.type === 'image'); assert.ok(!('source' in fixed.properties)); assert.equal(fixed.properties.image, 'y.jpg');
});
test('Countdown: jährlich, fest und zurück; Kalenderziel bleibt unberührt', () => {
  const el = (properties) => [{ id: 't', type: 'widget_timer', x: 0, y: 0, width: 9, height: 9, properties }]; const ask = (l) => f.questions(l)[0];
  let l = el({ label: 'Fest', target: { kind: 'yearly', date: '12-24' } }); l = f.answer(l, ask(l), { label: 'Urlaub', yearly: false, date: '2027-07-15' });
  assert.deepEqual(ask(l).value, { label: 'Urlaub', named: true, yearly: false, date: '2027-07-15' }); l = f.answer(l, ask(l), { label: 'Urlaub', yearly: true, date: '2027-07-15' }); assert.deepEqual(l[0].properties.target, { kind: 'yearly', date: '07-15' });
  const cal = el({ label: '', target: { kind: 'calendar', icalUrl: 'x', match: 'y' } }); assert.deepEqual(f.answer(cal, ask(cal), ask(cal).value)[0].properties.target, { kind: 'calendar', icalUrl: 'x', match: 'y' });
});
test('Zähler seit: Fragen, Antworten und verschiedene Einheiten auf einer Seite', () => {
  const el = (id, properties) => ({ id, type: 'widget_timer', x: 0, y: 0, width: 9, height: 9, properties: { slot: 'z', ...properties } }); const since = (unit) => ({ kind: 'since', date: '2023-05-06', unit });
  let l = [el('a', { target: since('years'), layout: 'tally' }), el('b', { target: since('full'), label: 'zusammen', milestones: true, milestoneText: '' })]; const [q, ...more] = f.questions(l);
  assert.equal(more.length, 0); assert.deepEqual(q.value, { label: 'zusammen', named: true, since: true, date: '2023-05-06', unit: '', round: true, roundText: '' });
  l = f.answer(l, q, { ...q.value, date: '2020-02-29', round: false, roundText: 'Kuchen' }); assert.deepEqual(l.map((e) => e.properties.target), [{ kind: 'since', date: '2020-02-29', unit: 'years' }, { kind: 'since', date: '2020-02-29', unit: 'full' }]);
  assert.ok(!('label' in l[0].properties) && !('milestones' in l[0].properties)); assert.deepEqual([l[1].properties.milestones, l[1].properties.milestoneText], [false, 'Kuchen']);
  const one = [el('c', { target: since('days'), label: '' })]; assert.equal(f.questions(one)[0].value.unit, 'days'); assert.equal(f.answer(one, f.questions(one)[0], { ...f.questions(one)[0].value, unit: 'months' })[0].properties.target.unit, 'months');
  assert.deepEqual(f.upcoming(one), one); assert.deepEqual(f.everyYear(one), one);
});
test('Vorlagendateien: Kennung, Dateien, Fragen beantwortbar, Fotos wechseln täglich', async () => {
  const { readFileSync, existsSync } = await import('node:fs'); const dir = new URL('../../../../templates/', import.meta.url); const index = JSON.parse(readFileSync(new URL('index.json', dir)));
  assert.equal(new Set(index.map((t) => t.id)).size, index.length);
  for (const t of index) {
    const base = `${t.dir ? `${t.dir}/` : ''}${t.id}`; for (const end of ['.webp', '-farbe.webp']) assert.ok(existsSync(new URL(base + end, dir)), base + end);
    const d = JSON.parse(readFileSync(new URL(`${base}.json`, dir))); let l = f.complete(d.elements); const asks = f.questions(l); assert.ok(f.isGuided(l), t.id); assert.ok(asks.length <= 10, t.id);
    l = f.applyKnown(l, { place: { name: 'M', lat: 1, lon: 2 }, state: 'NI', calendar: 'https://k.example/a.ics', photo: { first: 'a.jpg' } });
    for (const e of l) { assert.ok(e.rotation !== undefined && e.zIndex !== undefined && e.visible === true, t.id); if (e.type === 'image') { assert.equal(e.properties.image, 'a.jpg'); assert.equal(e.properties.source.everyMinutes, 1440, t.id); } if (e.type === 'widget_calendar') assert.ok(e.properties.icalUrl); if (/weather|forecast/.test(e.type) && !/^ort-/.test(e.properties.slot)) assert.equal(e.properties.latitude, 1); }
    for (const q of f.questions(l)) if (q.kind === 'text') assert.equal(f.questions(f.answer(l, q, 'Neu')).find((x) => x.id === q.id).value, 'Neu');
  }
});
test('Suche und Reihenfolge der Galerie', async () => {
  const v = await import('../vorlagen.js').catch(() => null); if (!v) return; const l = [{ id: 'a', name: 'Küchenplan', about: 'Essen', purposes: ['kueche'] }, { id: 'b', name: 'Meer', about: 'Foto', purposes: ['fotos'] }, { id: 'c', name: 'Topf', about: 'x', purposes: ['kueche'] }];
  assert.deepEqual(v.search(l, { words: 'kuechen' }).map((t) => t.id), ['a']); assert.deepEqual(v.search(l, { purpose: 'kueche' }).map((t) => t.id), ['a', 'c']); assert.deepEqual(v.mixed(l).map((t) => t.id), ['b', 'a', 'c']); assert.deepEqual(v.options(l, {}, 'purpose', v.PURPOSES).filter((c) => c.count).map((c) => c.count), [1, 2]);
});
test('Thema „Zu zweit“ steht nach „Persönlich“ und lässt sich finden', async () => {
  const v = await import('../vorlagen.js'); assert.deepEqual(Object.keys(v.PURPOSES).slice(0, 2), ['persoenlich', 'paar']);
  const l = [{ id: 'a', name: 'Mond', about: 'x', purposes: ['persoenlich', 'paar'] }, { id: 'b', name: 'Meer', about: 'y', purposes: ['fotos'] }];
  for (const words of ['Pärchen', 'Paar', 'Liebe', 'zu zweit']) assert.deepEqual(v.search(l, { words }).map((t) => t.id), ['a'], words);
});
test('WLAN: Code entsteht neu, Texte folgen, nichts bleibt doppelt', () => {
  let l = r.build(r.setKind(r.start('haelften'), 'b', 'wifi')); const q = f.questions(l).find((x) => x.kind === 'wifi');
  l = drawQr(f.answer(l, q, { ssid: 'Gäste', password: 'abc12345' })); const n = l.length; assert.ok(n > 100); assert.equal(find(l, 'feld-b', 'netz').properties.text, 'Gäste');
  assert.equal(drawQr(l).length, n); assert.equal(withoutQr(l).filter((e) => e.type === 'widget_qr').length, 1); assert.equal(f.questions(l).filter((x) => x.kind === 'wifi')[0].value.password, 'abc12345');
  const m = qrModules(wifiText({ ssid: 'a;b', password: 'x' })); const g2 = m.map((row) => row.map(() => false)); for (const b of qrBlocks(m)) for (let j = 0; j < b.h; j++) for (let i = 0; i < b.w; i++) g2[b.y + j][b.x + i] = true; assert.deepEqual(g2, m); assert.equal(qrModules('x'.repeat(400)), null);
});

test('Thema und Stil lassen sich verbinden, leere Auswahl nennt den nächsten Weg', async () => {
  const v = await import('../vorlagen.js');
  const l = [{ id: 'a', name: 'A', about: '', purposes: ['kueche'], style: 'retro', photo: true }, { id: 'b', name: 'B', about: '', purposes: ['kueche'], style: 'edel' }, { id: 'c', name: 'C', about: '', purposes: ['buero'], style: 'edel' }];
  const ids = (f) => v.search(l, f).map((t) => t.id).join('');
  assert.equal(ids({ purpose: 'kueche', look: 'edel' }), 'b'); assert.equal(ids({ photo: 'mit' }), 'a'); assert.equal(ids({ photo: 'ohne' }), 'bc'); assert.equal(ids({ words: 'retro' }), 'a');
  assert.deepEqual(v.options(l, { look: 'edel' }, 'purpose', { kueche: 'Küche', buero: 'Büro' }).map((o) => o.count), [1, 1]);
  assert.deepEqual(v.nearest(l, { purpose: 'buero', look: 'retro' }), [{ key: 'purpose', count: 1 }, { key: 'look', count: 1 }]);
});
test('Beispieltermine rücken auf den nächsten solchen Tag', async () => {
  const { upcoming } = await import('../felder.js');
  const day = (d, now) => upcoming([{ type: 'widget_timer', properties: { target: { kind: 'date' }, targetDate: `${d}T00:00:00` } }], new Date(now))[0].properties.targetDate.slice(0, 10);
  assert.equal(day('2027-12-24', '2026-12-24T20:00'), '2026-12-24'); assert.equal(day('2027-12-24', '2026-12-25T08:00'), '2027-12-24'); assert.equal(day('2027-06-05', '2029-06-06T08:00'), '2030-06-05');
});

test('Vom Rahmen sortiert gespeichert gilt nicht als von Hand geändert', async () => {
  const r = await import('../rezept.js'); const sorted = (v) => (Array.isArray(v) ? v.map(sorted) : v && typeof v === 'object' ? Object.fromEntries(Object.keys(v).sort().map((k) => [k, sorted(v[k])])) : v);
  for (const style of ['klar', 'plakat', 'nacht']) assert.deepEqual(r.handmade(sorted(r.rebuild(r.start('vier', style), {}))), { changed: 0, removed: 0, added: 0 }, style);
});

test('Zweiter Ort bekommt eine eigene Frage und folgt nicht dem Rahmen', async () => {
  const f = await import('../felder.js'); const m = await import('../../model.js');
  const w = (id, slot) => ({ id, type: 'widget_weather', x: 0, y: 0, width: 9, height: 9, properties: { slot } });
  let l = f.applyKnown([w('a', 'ort'), w('b', 'ort-2'), w('c', 'feld-a'), w('d', 'ort-2')], { place: { name: 'Kiel', lat: 54, lon: 10 } });
  const lat = () => l.map((e) => e.properties.latitude); assert.deepEqual(lat(), [54, undefined, 54, undefined]);
  const [first, second] = f.questions(l); assert.equal(first.own, false); assert.equal(second.own, true); assert.equal(f.questions(l).length, 2);
  l = f.answer(l, second, { name: 'Passau', lat: 48, lon: 13 }); assert.deepEqual(lat(), [54, 48, 54, 48]); assert.equal(l[1].properties.usePlace, undefined);
  l = m.movePlace(l, { lat: 54, lon: 10 }, { name: 'Köln', lat: 50, lon: 7 }); assert.deepEqual(lat(), [50, 48, 50, 48]);
});
test('Datum: kleine und große Fassung vermischen sich nicht', async () => {
  const r = await import('../rezept.js'); const templates = (l) => l.filter((e) => e.type === 'widget_clock' && e.visible !== false).map((e) => e.properties.customTemplate);
  let l = r.rebuild(r.setLayout(r.setKind(r.start('vier', 'klar'), 'c', 'date'), 'vier'), {}); const small = templates(l); assert.equal(small.length, 1);
  l = r.rebuild(r.setLayout(r.read(l), 'spalten'), {}); assert.deepEqual(templates(l), ['%WEEKDAY%', '%dd%', '%MONTH_NAME%']);
  l = r.rebuild(r.setLayout(r.read(l), 'vier'), {}); assert.deepEqual(templates(l), small);
});
test('Symbol zum Auswählen: Frage trägt die Auswahl, Antwort tauscht nur das Zeichen', () => {
  const l = [{ id: 'a', type: 'text', x: 0, y: 0, width: 9, height: 9, properties: { text: 'x', fontFamily: 'Eink Symbole', slot: 'zeichen-1', ask: 'Zeichen', askPick: { x: 'Haus', y: 'Baum' } } }];
  const [q] = f.questions(l); assert.deepEqual(q.pick, { x: 'Haus', y: 'Baum' }); assert.equal(q.value, 'x');
  assert.deepEqual(f.answer(l, q, 'y')[0].properties, { ...l[0].properties, text: 'y' });
});
test('Englische Vorlagen: vollständig, mit Bildern und im Verzeichnis, Deutsch bleibt ohne Rest', async (t) => {
  const workshop = await import('../../../../templates/.werkstatt/english.mjs').catch(() => null);
  if (!workshop) return t.skip('the workshop is not part of the public project');
  const { readFileSync, existsSync } = await import('node:fs'); const { written } = await import('../vorlagen.js'); const { missing } = workshop;
  const dir = new URL('../../../../templates/', import.meta.url); const load = (f) => JSON.parse(readFileSync(new URL(f, dir), 'utf8')); const german = load('index.json'); const english = load('index.en.json');
  assert.deepEqual(english.map((x) => x.id), german.map((x) => x.id));
  for (const [i, x] of english.entries()) {
    const base = `${x.dir ? `${x.dir}/` : ''}${x.id}`; const file = load(`${base}.json`); const de = written(file, 'de'); const en = written(file, 'en');
    assert.ok(!('en' in de) && !('en' in en), x.id); assert.equal(de.name, german[i].name);
    if (!file.en) { assert.deepEqual(x, german[i]); continue; }
    assert.deepEqual([x.lang, x.name, x.about], ['en', en.name, en.about], x.id); assert.deepEqual(missing(file), [], x.id);
    for (const end of ['.en.webp', '.en-farbe.webp']) assert.ok(existsSync(new URL(base + end, dir)), base + end);
    const ids = new Set(file.elements.map((e) => e.id)); for (const id of Object.keys(file.en.elements)) assert.ok(ids.has(id), `${x.id}: ${id}`);
    assert.deepEqual(en.elements.map((e) => [e.id, e.type, e.x, e.y, e.width, e.height]), de.elements.map((e) => [e.id, e.type, e.x, e.y, e.width, e.height]));
  }
});
