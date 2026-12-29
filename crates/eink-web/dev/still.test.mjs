// node --test crates/eink-web/dev/still.test.mjs   Gestellte Uhr, keine echten Wartezeiten.
import { mock, test } from 'node:test';
import assert from 'node:assert/strict';
import { watchFrame } from '../assets/js/core/still.js';

const settle = async () => { for (let i = 0; i < 10; i++) await Promise.resolve(); };
/** Sekunde für Sekunde, damit auch neu gestellte Wecker klingeln. */
const pass = async (s) => { for (let i = 0; i < s; i++) { mock.timers.tick(1000); await settle(); } };
function begin(t, answer) {
  mock.timers.enable({ apis: ['setTimeout', 'Date'] });
  t.after(() => mock.timers.reset());
  const doc = globalThis.document = Object.assign(new EventTarget(), { hidden: false });
  const count = { ask: 0, look: 0, at: 0 };
  watchFrame({ ask: async () => { count.ask++; return answer(); }, look: async () => { count.look++; count.at ||= Date.now(); } });
  return { count, hide(hidden) { doc.hidden = hidden; doc.dispatchEvent(new Event('visibilitychange')); } };
}

test('der Ausfall fällt binnen 60 s auf, gleich wann er kommt', async (t) => {
  for (const s of [0, 1, 29, 30, 31, 59]) {
    let there = true;
    const { count } = begin(t, () => there);
    await pass(s);
    there = false;
    const gone = Date.now();
    await pass(60);
    assert.ok(count.at && count.at - gone <= 60000, `Ausfall nach ${s} s`);
    mock.timers.reset();
  }
});

test('ist alles gut, wird nur das Portal gefragt', async (t) => {
  const { count } = begin(t, () => true);
  await pass(600);
  assert.deepEqual([count.ask, count.look], [20, 0]);
});

test('eine verdeckte Seite fragt nie, beim Zurückkommen sofort', async (t) => {
  const { count, hide } = begin(t, () => true);
  await pass(10);
  hide(true);
  await pass(3600);
  assert.equal(count.ask, 0);
  hide(false);
  await pass(1);
  assert.equal(count.ask, 1);
  // Schnelles Hin und Her fragt nicht öfter.
  for (let i = 0; i < 10; i++) { hide(true); hide(false); }
  await pass(20);
  assert.equal(count.ask, 1);
  await pass(10);
  assert.equal(count.ask, 2);
});

test('scheitert die Nachfrage selbst, wird nachgesehen und weitergemacht', async (t) => {
  const { count } = begin(t, () => { throw new Error('weg'); });
  await pass(90);
  assert.deepEqual([count.ask, count.look], [3, 3]);
});

test('eine offene Seite hat für jede Absage des Portals einen Satz, auch wenn der Zugang weg ist', async () => {
  globalThis.location = { pathname: '/r/abc/' };
  const { STATES } = await import('../assets/js/core/basis.js');
  for (const code of ['anmelden', 'offline', 'zu_langsam', 'zu_alt', 'pause', 'gesperrt', 'wartet', 'kennt_dich_nicht', 'unbekannt']) assert.ok(STATES[code]?.[0] && STATES[code][1], code);
});
