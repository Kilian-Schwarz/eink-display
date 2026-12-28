import '../../../../dev/sprache/deutsch.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
globalThis.document ??= { addEventListener() {}, querySelectorAll: () => [] };
const { ways } = await import('../verbinden.js');
const { search } = await import('../baukasten/vorlagen.js');

const page = (id, elements = [], active = false) => ({ id, name: id, elements, active });
const cal = (icalUrl) => ({ type: 'widget_calendar', properties: { icalUrl } });
const hrefs = (...a) => ways(...a).map((w) => w.href);

test('ohne passendes Feld: auf der gezeigten Seite ergänzen oder neue Seite', () => {
  assert.deepEqual(hrefs('kalender', [page('a', [], true), page('b')], 'b'), ['#seiten/b/gestalten?dazu=widget_calendar', '#seiten/neu?suche=Termine']);
  assert.deepEqual(hrefs('muell', [page('a', [], true), page('b')], undefined), ['#seiten/a/gestalten?dazu=widget_pickups', '#seiten/neu/muellabfuhr']);
  assert.deepEqual(hrefs('muell', [], undefined), ['#seiten/neu/muellabfuhr']);
});

test('eine Seite mit leerem Feld steht vor einer, die schon verbunden ist', () => {
  const list = [page('voll', [cal('https://beispiel.de/a.ics')]), page('leer', [cal('')])];
  assert.deepEqual(hrefs('kalender', list, 'leer'), ['#seiten/leer', '#seiten/voll', '#seiten/neu?suche=Termine']);
  assert.match(ways('kalender', list)[0].text, /fehlt/);
});

test('ein ausgeblendetes Feld zählt nicht', () => {
  assert.equal(hrefs('kalender', [page('a', [{ ...cal(''), visible: false }])], 'a')[0], '#seiten/a/gestalten?dazu=widget_calendar');
});

test('die Suche „Termine“ findet genau die Vorlagen mit Kalenderfeld, und die Müllvorlage gibt es', async () => {
  const base = new URL('../../../templates/', import.meta.url);
  const list = JSON.parse(await readFile(new URL('index.json', base), 'utf8'));
  const want = [];
  for (const t of list) if ((await readFile(new URL(`${t.dir ? `${t.dir}/` : ''}${t.id}.json`, base), 'utf8')).includes('"widget_calendar"')) want.push(t.id);
  assert.deepEqual(search(list, { words: 'Termine' }).map((t) => t.id).sort(), want.sort());
  assert.ok(list.some((t) => t.id === 'muellabfuhr'));
});
