// Andere Rahmen zu Hause: Auswahl unter eink.local und Wechsel über dem Titel.
import { document } from '../../../../dev/dom.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';

const went = [];
globalThis.location = { pathname: '/frames', hash: '', host: 'kueche.local', href: 'http://kueche.local/frames', replace: (to) => went.push(to) };
globalThis.addEventListener ??= () => {};
globalThis.window ??= {}; // ohne Bildschirmtastatur
Object.getPrototypeOf(document.createElement('div')).hidePopover = () => {};
document.documentElement.lang = 'en';
const evil = '<img src=x onerror=alert(1)>';
let answers = []; let name = 'Küche'; let asked = 0;
globalThis.fetch = async (path) => {
  if (path.endsWith('/auth/status')) return Response.json({ name, password_set: true });
  if (!path.endsWith('/neighbours')) throw new Error(path);
  asked += 1;
  const a = answers.length > 1 ? answers.shift() : answers[0];
  return a ? Response.json(a) : Response.json({ message: 'not found' }, { status: 404 });
};
// Der Takt der Nachfragen, ohne zu warten.
const real = globalThis.setTimeout;
globalThis.setTimeout = (fn, ms, ...rest) => real(fn, ms === 3000 ? 0 : ms, ...rest);

const { nearbyRows, withOwn } = await import('../nearby.js');
const { frameSwitch } = await import('../switch.js');
const { setStatus } = await import('../status.js');
const all = (el, tag) => [...(el.tag === tag ? [el] : []), ...el.children.flatMap((c) => all(c, tag))];
const links = (el) => all(el, 'a').map((a) => [a.getAttribute('href'), a.textContent]);
const flur = { name: 'Flur', url: 'http://192.168.1.21' };

const turn = (ms) => new Promise((r) => { real(r, ms); });
let nr = 0;
async function choose(hash = '') {
  went.length = 0; asked = 0; location.hash = hash;
  const area = document.createElement('div');
  area.setAttribute('id', 'auswahl');
  document.body.replaceChildren(area);
  await import(`../choose.js?${nr += 1}`);
  for (let i = 0; i < 40; i += 1) await new Promise((r) => { real(r, 2); });
  return document.body;
}
async function change(...list) {
  answers = list; asked = 0;
  const place = document.createElement('div');
  place.append(document.createElement('main'));
  document.body.replaceChildren(place);
  await frameSwitch(place);
  return place;
}

test('Auswahl: dieser Rahmen über seinen Namen, die anderen über ihre Adresse', async () => {
  answers = [{ frames: [flur], searching: false }];
  assert.deepEqual(links(await choose()), [['/', 'Küche'], [flur.url, 'Flur']]);
  assert.deepEqual([went, asked], [[], 1]);
});
test('Auswahl: ein später Fund kommt dazu', async () => {
  answers = [{ frames: [flur], searching: true }, { frames: [{ name: 'Bad', url: 'http://192.168.1.20' }, flur], searching: false }];
  assert.deepEqual(links(await choose()).map(([, text]) => text), ['Küche', 'Bad', 'Flur']);
  assert.equal(asked, 2);
});
test('Auswahl: niemand sonst da oder keine Auskunft, dann gleich weiter', async () => {
  for (const list of [[{ frames: [], searching: false }], [{ frames: [flur], searching: true }, { frames: [], searching: false }], [null]]) {
    answers = list; await choose();
    assert.deepEqual(went, ['/']);
  }
});
test('Auswahl: ein Ziel hinter # leitet weiter und fragt nicht', async () => {
  answers = [{ frames: [flur], searching: false }];
  await choose('#fotos/album/a');
  assert.deepEqual([went, asked], [['/#fotos/album/a'], 0]);
});
test('Gleiche Namen bekommen die Adresse, auch der eigene', () => {
  assert.deepEqual(withOwn({ name: 'Flur', url: '/' }, [flur]).map((f) => f.address), ['kueche.local', '192.168.1.21']);
  assert.deepEqual(withOwn({ name: '', url: '/' }, [flur]).map((f) => [f.name, f.address]), [['Paper Pictures', null], ['Flur', null]]);
});
test('Bösartiges bleibt Text, andere Adressen als Zahlen über http fallen weg', async () => {
  const bad = ['javascript:alert(1)', 'https://192.168.1.9', 'http://boese.example', 'http://192.168.1.9/pfad', 'http://a@192.168.1.9'].map((url) => ({ name: 'x', url }));
  answers = [{ frames: [...bad, { name: evil, url: 'http://192.168.1.22:5000' }, null, { url: flur.url }], searching: false }];
  const page = await choose();
  assert.deepEqual(links(page), [['/', 'Küche'], ['http://192.168.1.22:5000', evil]]);
  assert.equal(all(page, 'img').length, 0);
  assert.equal(nearbyRows(bad).length, 0);
  const place = await change(...answers); await turn(20);
  assert.equal(links(place)[1][1], evil);
  assert.equal(all(place, 'img').length, 0);
});
test('Wechsel: allein erscheint nichts, unterwegs auch nicht', async () => {
  for (const answer of [{ frames: [], searching: false }, null]) assert.equal((await change(answer)).children.length, 1);
});
test('Wechsel: Name dieses Rahmens, die Liste und kein Dauer-Abfragen', async () => {
  const place = await change({ frames: [], searching: true }, { frames: [flur], searching: false });
  assert.equal(asked, 2);
  await turn(20);
  const [trigger, list, main] = place.children;
  assert.deepEqual([trigger.tag, list.tag, main.tag], ['button', 'nav', 'main']);
  setStatus({ net: { name: 'kueche' } });
  assert.equal(trigger.textContent, 'Küche, switch frames');
  assert.deepEqual([trigger.getAttribute('popovertarget'), trigger.getAttribute('aria-expanded'), list.getAttribute('aria-label')], [list.id, 'false', 'Switch frames']);
  assert.deepEqual(links(list), [['#start', 'Küche'], [flur.url, 'Flur']]);
  assert.deepEqual(all(list, 'a').map((a) => a.getAttribute('aria-current')), ['true', null]);
  const before = all(list, 'a')[1];
  setStatus({ net: { name: 'kueche' } }); await turn(20);
  assert.equal(all(list, 'a')[1], before, 'gleicher Stand baut nichts neu');
  name = 'Flur'; setStatus({ net: { name: 'flur' } }); await turn(20);
  assert.deepEqual(links(list), [['#start', 'Flurkueche.local'], [flur.url, 'Flur192.168.1.21']]);
  await turn(30);
  assert.equal(asked, 2);
});
