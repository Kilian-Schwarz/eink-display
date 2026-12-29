// Entwürfe: Was jemand eingegeben hat, bleibt, gleich was sich am Rahmen inzwischen getan hat.
import test from 'node:test';
import assert from 'node:assert/strict';

const store = new Map();
globalThis.location ??= { pathname: '/', hash: '' };
globalThis.sessionStorage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v), removeItem: (k) => store.delete(k) };
globalThis.addEventListener ??= () => {};
globalThis.document ??= Object.assign(new EventTarget(), { hidden: false });
const { createDraft, rebase } = await import('../draft.js');
const reopen = (key, value, more) => createDraft({ key, value, save: async () => {}, ...more });
const page = (text, photo, updated_at) => ({ name: 'Album', updated_at, elements: [{ id: 't', text }, { id: 'f', photo }] });

test('ein inzwischen hochgeladenes Foto ändert den Vorschlag, der Text bleibt trotzdem', () => {
  const d = reopen('neu:a', page('Vorlage', 'alt.jpg'));
  d.set({ elements: page('Mein Text', 'neu.jpg').elements });
  d.flush();
  const again = reopen('neu:a', page('Vorlage', 'neu.jpg'));
  assert.equal(again.value.elements[0].text, 'Mein Text');
  assert.ok(again.restored && again.dirty);
});
test('anderes Feld woanders geändert: beides gilt; dasselbe Feld: alter Ausgangsstand, damit beim Speichern gefragt wird', () => {
  const d = reopen('s1', page('a', 'x', 1)); d.set({ name: 'Mein Name' }); d.flush();
  const one = reopen('s1', page('b', 'x', 2));
  assert.deepEqual(one.value, { ...page('b', 'x', 2), name: 'Mein Name' });
  assert.equal(one.saved.updated_at, 2);
  const e = reopen('s2', page('a', 'x', 1)); e.set({ elements: page('meins', 'x').elements }); e.flush();
  const two = reopen('s2', page('fremd', 'x', 2));
  assert.equal(two.value.elements[0].text, 'meins');
  assert.equal(two.saved.updated_at, 1);
  two.discard();
  assert.deepEqual(two.value, page('fremd', 'x', 2)); // Verwerfen zeigt den Stand vom Rahmen, nicht den alten
});
test('Widerspruch, verworfen und zurückgeholt: Beim Speichern wird weiter gefragt', () => {
  const d = reopen('s5', page('a', 'x', 1)); d.set({ elements: page('meins', 'x').elements }); d.flush();
  const two = reopen('s5', page('fremd', 'x', 2));
  two.restore(two.discard());
  assert.equal(two.value.elements[0].text, 'meins');
  assert.equal(two.saved.updated_at, 1);
  two.discard();
  assert.deepEqual(two.value, page('fremd', 'x', 2));
});
test('kam das Speichern trotz fehlender Antwort an, bleibt nichts übrig', () => {
  const d = reopen('s3', page('a', 'x', 1)); d.set({ name: 'Neu' }); d.flush();
  const again = reopen('s3', { ...page('a', 'x', 2), name: 'Neu' });
  assert.ok(!again.restored && !again.dirty);
  assert.equal(store.size, [...store.keys()].filter((k) => !k.includes('s3')).length);
});
test('Schreiben während des Speicherns: Neues bleibt, zweites Speichern nimmt es mit', async () => {
  const sent = []; const go = [];
  const d = createDraft({ key: 's4', value: { name: 'a', updated_at: 1 }, save: (v) => { sent.push(v); return new Promise((ok) => { go.push(() => ok({ ...v, updated_at: v.updated_at + 1 })); }); } });
  let resets = 0; d.onReset(() => { resets++; });
  d.set({ name: 'b' });
  const first = d.save();
  d.set({ name: 'bc' });
  const second = d.save();
  go[0](); await first;
  assert.deepEqual(d.value, { name: 'bc', updated_at: 2 });
  assert.ok(d.dirty);
  await new Promise((r) => { setTimeout(r); });
  go[1](); assert.equal(await second, true);
  assert.deepEqual(sent.map((v) => v.name), ['b', 'bc']);
  assert.ok(!d.dirty);
  assert.equal(resets, 0); // ein neuer Zeitstempel allein baut keine Felder neu
});
test('rebase nimmt Gelöschtes und Ergänztes mit', () => {
  assert.deepEqual(rebase({ a: 1, b: 2 }, { a: 1 }, { a: 1, b: 2, c: 3 }), { a: 1, c: 3 });
});
const mark = (c) => `eink-marke-${c.repeat(72)}`;
const calendar = (text, m, updated_at) => ({ name: 'S', updated_at, elements: [{ id: 't', type: 'text', properties: { content: text } }, ...(m ? [{ id: 'k', type: 'widget_calendar', properties: { icalUrl: mark(m) } }] : [])] });
test('Neustart des Rahmens: neue Marken im zurückgeholten Entwurf, auch bei Widerspruch', () => {
  const d = reopen('m1', calendar('a', '1', 1)); d.set({ elements: calendar('meins', '1').elements }); d.flush();
  const same = reopen('m1', calendar('a', '2', 1));
  assert.deepEqual(same.value, calendar('meins', '2', 1));
  assert.deepEqual(same.saved, calendar('a', '2', 1));
  const clash = reopen('m1', calendar('fremd', '3', 2));
  assert.deepEqual(clash.value, calendar('meins', '3', 1));
  const gone = reopen('m1', calendar('fremd', '', 2)); // woanders gelöscht: Die alte Marke bleibt, das Speichern nennt den Verlust
  assert.deepEqual(gone.value, calendar('meins', '1', 1));
});
test('die letzten Zeichen sind gemerkt, wenn die Ansicht schließt oder die App in den Hintergrund geht', () => {
  const d = reopen('h1', { name: 'a' }); d.set({ name: 'ab' }); d.dispose();
  assert.equal(reopen('h1', { name: 'a' }).value.name, 'ab');
  const e = reopen('h2', { name: 'a' }); e.set({ name: 'abc' });
  document.hidden = true; document.dispatchEvent(new Event('visibilitychange')); document.hidden = false;
  assert.ok(store.get('entwurf:h2')?.includes('abc'));
});
