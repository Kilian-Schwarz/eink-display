import assert from 'node:assert/strict';
import { test } from 'node:test';
import '../../../../dev/dom.mjs';

const { lasting, warm } = await import('../vorladen.js');
const photo = (filename, rotate = 0) => ({ filename, rotate });
const base = { address: (n, r) => `${n}?r=${r}`, wait: async () => {}, shown: async () => {} };

test('nur Namen mit Prüfsumme', () => {
  for (const good of ['see-1a2b3c4d.jpg', 'see-1a2b3c4d-2.png']) assert.ok(lasting(good), good);
  for (const bad of ['see.jpg', 'bundled-dunes.jpg', 'see-1a2b3c4.jpg']) assert.ok(!lasting(bad), bad);
});
test('eines nach dem anderen, mit Drehung', async () => {
  const seen = []; let open = 0; let most = 0;
  const get = async (src) => { seen.push(src); most = Math.max(most, ++open); await null; return { ok: true, blob: async () => { open--; } }; };
  const n = await warm({ ...base, get, list: async () => [photo('a-00000001.jpg'), photo('bundled-x.jpg'), photo('b-00000002.jpg', 90)] });
  assert.deepEqual([n, seen, most], [2, ['a-00000001.jpg?r=0', 'b-00000002.jpg?r=90'], 1]);
});
test('beim ersten Fehler ist Schluss, und nichts wirft', async () => {
  let asked = 0;
  assert.equal(await warm({ ...base, get: async () => { asked++; return { ok: false }; }, list: async () => [photo('a-00000001.jpg'), photo('b-00000002.jpg')] }), 0);
  assert.equal(asked, 1);
  assert.equal(await warm({ ...base, list: async () => { throw new Error('401'); } }), 0);
});
