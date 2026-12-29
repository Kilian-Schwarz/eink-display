// node --test assets/js/pages/.test/anlegen.test.mjs
// Anlegen und Speichern gegen einen gedachten Rahmen, dessen Antwort verloren gehen kann.
import '../../../../dev/sprache/deutsch.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';

const el = () => ({ style: {}, dataset: {}, classList: { add() {}, remove() {}, toggle() {} }, setAttribute() {}, append() {}, addEventListener() {}, replaceChildren() {}, querySelector: () => null });
globalThis.document ??= {}; Object.assign(globalThis.document, { createElement: el, createElementNS: el, addEventListener() {}, getElementById: () => null, querySelector: () => null, body: el() });
document.documentElement ??= { lang: 'de', dataset: {} };
globalThis.addEventListener ??= () => {}; globalThis.location ??= { hash: '', pathname: '/designer', href: 'http://x/designer' }; globalThis.sessionStorage ??= { getItem: () => null, setItem() {}, removeItem() {} };
const pages = new Map(); const calls = []; let lose = false; let sneak = null; let n = 0; let time = 0;
globalThis.fetch = async (path, { method = 'GET', body } = {}) => {
  const data = body && JSON.parse(body); const id = /designs\/([^/]+)$/.exec(path)?.[1]; let answer;
  if (method !== 'GET') calls.push([method, id || '']);
  if (method === 'PUT' && sneak) { const change = sneak; sneak = null; pages.set(id, { ...pages.get(id), ...change, updated_at: String(++time) }); }
  if (method === 'PUT' && data.base && data.base !== pages.get(id).updated_at) return new Response(JSON.stringify({ code: 'seite_geaendert' }), { status: 409, headers: { 'Content-Type': 'application/json' } });
  if (data) delete data.base;
  if (method === 'POST') { answer = { ...data, id: `d${++n}`, updated_at: String(++time) }; pages.set(answer.id, answer); } else if (method === 'PUT') { answer = { ...pages.get(id), ...data, id, updated_at: String(++time) }; pages.set(id, answer); } else answer = id ? pages.get(id) : { designs: [...pages.values()].map((p) => ({ id: p.id, name: p.name })) };
  if (lose && method !== 'GET') { lose = false; throw new TypeError('weg'); }
  return new Response(JSON.stringify(answer), { status: 200, headers: { 'Content-Type': 'application/json' } });
};
const { pageMaker, pageSaver } = await import('../data.js');
const { copyPage } = await import('../list.js');
const page = (text) => ({ name: 'Postkarte', canvas: { width: 800 }, elements: [{ id: 't', type: 'text', x: 0, y: 0, width: 9, height: 9, properties: { text } }] });
const reset = () => { pages.clear(); calls.length = 0; };

test('Beim Anlegen weitergetippt: dieselbe Seite bekommt den letzten Text', async () => {
  reset(); const m = pageMaker(undefined, Promise.resolve([])); await m.save(page('Eins')); await m.save(page('Eins zwei'));
  assert.deepEqual(calls.map(([x]) => x), ['POST', 'PUT']); assert.equal(pages.size, 1); assert.equal(pages.get(m.id).elements[0].properties.text, 'Eins zwei');
});
test('Antwort verloren: Der zweite Versuch findet die Seite, statt sie doppelt anzulegen', async () => {
  reset(); const m = pageMaker(undefined, Promise.resolve([])); lose = true; await assert.rejects(m.save(page('A')), (e) => e.uncertain); await m.save(page('B'));
  assert.equal(pages.size, 1); assert.equal(pages.get(m.id).elements[0].properties.text, 'B');
});
test('Eine gleiche Seite von früher wird dabei nie überschrieben', async () => {
  reset(); pages.set('alt', { ...page('A'), id: 'alt' }); const m = pageMaker(undefined, Promise.resolve(['alt'])); lose = true; await assert.rejects(m.save(page('A'))); await m.save(page('B'));
  assert.equal(pages.get('alt').elements[0].properties.text, 'A'); assert.notEqual(m.id, 'alt'); assert.equal(pages.size, 2);
});
test('Speichern ohne Antwort und noch einmal: keine Rückfrage zu einem anderen Gerät', async () => {
  reset(); pages.set('s', { ...page('alt'), id: 's', updated_at: 'a' }); const saved = { ...pages.get('s') }; const save = pageSaver('s', () => ({ saved }), undefined);
  lose = true; await assert.rejects(save({ ...page('neu') })); await save({ ...page('neu') }); await assert.doesNotReject(save({ ...saved, ...page('neu') }));
  assert.equal(pages.get('s').elements[0].properties.text, 'neu');
});
test('Ein anderes Gerät ist zwischen Nachsehen und Speichern schneller: beides bleibt', async () => {
  reset(); pages.set('s', { ...page('alt'), id: 's', updated_at: 'a' }); const saved = structuredClone(pages.get('s'));
  sneak = { name: 'Neuer Name' }; await pageSaver('s', () => ({ saved }), undefined)({ ...saved, elements: page('neu').elements });
  assert.equal(pages.get('s').name, 'Neuer Name'); assert.equal(pages.get('s').elements[0].properties.text, 'neu'); assert.equal('base' in pages.get('s'), false);
});
test('Schon vorher woanders umbenannt: ohne Rückfrage zusammengeführt', async () => {
  reset(); pages.set('s', { ...page('alt'), id: 's', updated_at: 'a' }); const saved = structuredClone(pages.get('s'));
  pages.set('s', { ...saved, name: 'Neuer Name', updated_at: 'b' }); await pageSaver('s', () => ({ saved }), undefined)({ ...saved, elements: page('neu').elements });
  assert.equal(pages.get('s').name, 'Neuer Name'); assert.equal(pages.get('s').elements[0].properties.text, 'neu');
});
test('Kopie: Antwort verloren und noch einmal, es gibt eine; danach noch eine Kopie sind zwei', async () => {
  reset(); pages.set('s', { ...page('alt'), id: 's' }); const draft = { value: page('alt'), saved: { id: 's' } };
  const ctx = { link: (...x) => x.join('/'), navigate() {}, route: { path: ['s'] } }; const copy = () => copyPage(ctx, draft).catch((e) => { if (e.uncertain) throw e; });
  lose = true; await assert.rejects(copy()); assert.equal(pages.size, 2); await copy(); assert.equal(pages.size, 2); await copy(); assert.equal(pages.size, 3);
});
test('Unterwegs sind bei jedem Lesen andere Marken da: allein das ist kein Widerspruch', async () => {
  const at = (text, n) => { const p = page(text); p.elements[0].properties.icalUrl = `eink-marke-${String(n).repeat(72)}`; return p; };
  reset(); const saved = { ...at('alt', 1), id: 's', updated_at: 'a' }; pages.set('s', { ...at('alt', 2), id: 's', name: 'Neuer Name', updated_at: 'b' });
  await pageSaver('s', () => ({ saved }), undefined)({ ...saved, elements: at('neu', 1).elements });
  assert.equal(pages.get('s').name, 'Neuer Name'); assert.deepEqual(pages.get('s').elements, at('neu', 2).elements);
});
const { templateCopies } = await import('../baukasten/eigene.js');
/** Rahmen mit eigenen Vorlagen; lose: So viele Antworten auf ein Anlegen gehen verloren, nachdem es geschehen ist. */
const withTemplates = async (run) => {
  const before = globalThis.fetch; const tpl = { id: 'v', name: 'Postkarte', about: 'für Oma', element_count: 1 }; const list = [tpl]; const net = { lose: 0, list };
  globalThis.fetch = async (path, options = {}) => {
    if (!/\/api\/templates/.test(path)) { lose = options.method === 'POST' && net.lose-- > 0; return before(path, options); }
    let answer = list;
    if (options.method === 'POST') { answer = { ...tpl, id: `v${list.length + 1}`, name: 'Kopie von Postkarte' }; list.push(answer); if (net.lose-- > 0) throw new TypeError('weg'); } else if (/templates\/v$/.test(path)) answer = { ...tpl, canvas: { width: 800 }, elements: page('A').elements };
    return new Response(JSON.stringify(answer), { status: 200, headers: { 'Content-Type': 'application/json' } });
  };
  try { reset(); await run(tpl, net); } finally { globalThis.fetch = before; lose = false; }
};
test('Vorlage bearbeiten: Antwort verloren und noch einmal getippt, es gibt einen Entwurf', () => withTemplates(async (tpl, net) => {
  const { draft } = templateCopies(); net.lose = 1;
  await assert.rejects(draft(tpl), (e) => e.uncertain); assert.equal(pages.size, 1);
  assert.equal(await draft(tpl), [...pages.keys()][0]); assert.equal(pages.size, 1);
  await draft(tpl); assert.equal(pages.size, 2, 'danach bewusst noch einer');
}));
test('Vorlage kopieren: Antwort verloren und noch einmal getippt, es gibt eine Kopie', () => withTemplates(async (tpl, net) => {
  const { copy } = templateCopies(); net.lose = 1;
  await assert.rejects(copy(tpl), (e) => e.uncertain); assert.equal(net.list.length, 2);
  assert.equal(await copy(tpl), 'v2'); assert.equal(net.list.length, 2);
  assert.equal(await copy(tpl), 'v3', 'danach bewusst noch eine');
}));
