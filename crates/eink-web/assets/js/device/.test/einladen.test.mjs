// „Person hinzufügen“ zu Hause: Bei mehreren Rahmen führt es gleich zur Einladung, nicht zu einem Link, der danach abgelehnt wird.
import { document, turn } from '../../../../dev/dom.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
document.documentElement.lang = 'en';
Object.assign(globalThis, { window: globalThis, matchMedia: () => ({ matches: false }), location: { pathname: '/', hash: '', origin: 'http://eink.local', host: 'eink.local' } });
const base = { an: true, zustand: 'connected', server: 'paper.example', vorgabe: 'paper.example', password_set: true, link: null, finden: true, personen: [{ person: 'p1', name: 'Kim', rolle: 'besitzer', geraete: [] }] };
Object.getPrototypeOf(document.createElement('div')).contains ??= () => false;
let state = base;
globalThis.fetch = async () => Response.json(state);
const { zentraleBody } = await import('../zentrale.js');
const draw = async (more) => {
  state = { ...base, ...more };
  const gone = new AbortController(); const el = zentraleBody({ signal: gone.signal, summary() {} });
  const open = document.createElement('details'); open.open = true; open.append(el); document.body.append(open); el.start(); await turn(20); gone.abort();
  return el.querySelectorAll('a, button').length ? [...el.querySelectorAll('a'), ...el.querySelectorAll('button')].map((x) => [x.textContent, x.getAttribute('href')]) : [];
};
test('ein Rahmen: ein Knopf wie bisher, auch bei einem Server, der nichts dazu sagt', async () => {
  for (const more of [{ nur_einladung: false }, {}]) {
    const all = await draw(more);
    assert.ok(all.some(([x]) => x === 'Add a person or phone') && !all.some(([x]) => x === 'Invite someone new'));
  }
});
test('mehrere Rahmen: neue Personen zur Einladung, das eigene Handy weiter über den Link', async () => {
  const all = await draw({ nur_einladung: true });
  assert.equal(all.find(([x]) => x === 'Invite someone new')?.[1], 'https://paper.example/#personen');
  assert.ok(all.some(([x]) => x === 'Connect your own phone') && !all.some(([x]) => x === 'Add a person or phone'));
});
test('Ende', () => { setTimeout(() => process.exit(), 50).unref(); });
