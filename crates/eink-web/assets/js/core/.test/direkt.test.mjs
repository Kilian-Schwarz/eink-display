// Direkte Verbindung mit nachgebautem RTCPeerConnection und einem Rahmen, der den Vertrag streng nimmt.
import '../../../../dev/sprache/deutsch.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';

globalThis.location = { pathname: '/r/abc12345/', hash: '' };
globalThis.document ??= Object.assign(new EventTarget(), { hidden: false });
globalThis.addEventListener ??= () => {};
const { far } = await import('../basis.js');
const { answered, direct, offered, Line } = await import('../direkt.js');
const { h } = await import('../dom.js');
const { api } = await import('../api.js');

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const OFFER = `v=0\r\na=group:BUNDLE 0\r\na=ice-ufrag:aB+/\r\na=ice-pwd:${'p'.repeat(24)}\r\na=fingerprint:sha-256 ${Array(32).fill('AB').join(':')}\r\na=mid:0\r\n`;
const ANSWER = { id: '0123456789abcdef', ufrag: 'abcd', pwd: 'q'.repeat(22), abdruck: '0f'.repeat(32), adressen: ['192.168.7.2:41234', '[fd00::1]:41234'], sekunden: 180 };
const PNG = [0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10, 1, 2, 3];

class Channel {
  readyState = 'connecting';
  bufferedAmount = 0;
  sent = [];
  constructor(frame) { this.frame = frame; }
  send(data) {
    if (this.readyState !== 'open') throw new Error('InvalidStateError');
    this.bufferedAmount += data.length;
    this.most = Math.max(this.most || 0, this.bufferedAmount);
    this.sent.push(data);
    if (!this.stuck) queueMicrotask(() => this.drain());
  }
  drain() {
    for (const data of this.sent.splice(0)) { this.bufferedAmount -= data.length; this.frame.hear(this, data); }
    this.onbufferedamountlow?.();
  }
  say(kind, nr, content = []) { if (this.readyState !== 'open') return; const m = new Uint8Array(5 + content.length); m[0] = kind; new DataView(m.buffer).setUint32(1, nr); m.set(content, 5); this.onmessage({ data: m.buffer }); }
  close() { if (this.readyState === 'closed') return; this.readyState = 'closed'; this.onclose?.(); }
}
/** answer(call) wird beim ENDE gerufen und liefert { s, t, r, body } oder null (schweigt). */
class Frame {
  calls = new Map();
  done = [];
  grants = true;
  most = 0;
  aborted = 0;
  answer = () => ({ s: 200, t: 'application/json', body: '{"ok":true}' });
  hear(ch, data) {
    const kind = data[0], nr = new DataView(data.buffer, data.byteOffset).getUint32(1), rest = data.slice(5);
    if (kind === 1) {
      assert.ok(nr > (this.last || 0), 'Nummer steigt'); this.last = nr;
      this.calls.set(nr, { nr, ch, head: JSON.parse(new TextDecoder().decode(rest)), got: 0, room: 128 * 1024, parts: [] });
      this.most = Math.max(this.most, this.calls.size); assert.ok(this.calls.size <= 8, 'höchstens acht');
      this.onhead?.(this.calls.get(nr));
      return;
    }
    const c = this.calls.get(nr);
    if (!c) return;
    if (kind === 2) {
      assert.ok(rest.length <= 16384 && rest.length > 0); c.got += rest.length; c.parts.push(rest); assert.ok(c.got <= c.room, 'nie mehr als erlaubt');
      this.onpiece?.(c);
      if (this.grants && c.room - c.got < 64 * 1024) { c.room += 64 * 1024; ch.say(5, nr, [0, 1, 0, 0]); }
    } else if (kind === 3) { assert.equal(c.got, c.head.l ?? 0); this.done.push(c); this.reply(c); } else if (kind === 4) { this.aborted++; this.calls.delete(nr); }
  }
  async reply(c) {
    const a = await this.answer(c);
    if (!a) return;
    const body = typeof a.body === 'string' ? new TextEncoder().encode(a.body) : a.body || [];
    this.calls.delete(c.nr);
    c.ch.say(1, c.nr, new TextEncoder().encode(JSON.stringify({ s: a.s, t: a.t, l: body.length, r: a.r })));
    if (body.length) c.ch.say(2, c.nr, body);
    c.ch.say(3, c.nr);
  }
}
let frame;
let pcs = [];
class Peer {
  iceConnectionState = 'new';
  constructor(config) { assert.equal(config, undefined, 'keine fremden Server'); pcs.push(this); }
  createDataChannel(name, options) { assert.deepEqual([name, options], ['eink', { negotiated: true, id: 0, ordered: true }]); return (this.channel = new Channel(frame)); }
  async createOffer() { return { type: 'offer', sdp: OFFER }; }
  async setLocalDescription(d) { this.localDescription = d; }
  async setRemoteDescription({ type, sdp }) { assert.equal(type, 'answer'); this.remote = sdp; if (Peer.dead) return; this.iceConnectionState = 'connected'; setTimeout(() => { this.channel.readyState = 'open'; this.channel.onopen?.(); }); }
  ice(state) { this.iceConnectionState = state; this.oniceconnectionstatechange?.(); }
  close() { this.channel?.close(); }
}
let server;
globalThis.fetch = async (address, init = {}) => {
  if (init.signal?.aborted) throw new DOMException('x', 'AbortError');
  server.push(`${init.method || 'GET'} ${address}`);
  if (/\/direkt$/.test(address)) { fetch.body = init.body; return fetch.direkt?.() || Response.json(ANSWER); }
  if (/\/weiter$/.test(address)) return fetch.weiter?.() || new Response(null, { status: 204 });
  return Response.json({ server: true });
};
/** XMLHttpRequest nur für den Rückfall beim Hochladen. */
globalThis.XMLHttpRequest = class { upload = {}; open(m, a) { server.push(`${m} ${a}`); } getResponseHeader() { return null; } abort() {} send() { queueMicrotask(() => { this.status = 200; this.responseText = '{"filename":"x.jpg"}'; this.onload(); }); } };

const line = () => { const pc = new Peer(); pc.channel = new Channel(frame); pc.channel.readyState = 'open'; pc.iceConnectionState = 'connected'; return new Line(pc, pc.channel); };
/** Frische Verbindung über den ganzen Aufbau. */
async function fresh() {
  for (const pc of pcs) pc.close();
  frame = new Frame(); server = []; pcs = []; Peer.dead = false; fetch.direkt = null;
  globalThis.RTCPeerConnection = Peer;
  Object.assign(far, { direkt: true, role: 'besitzer', wege: 2 });
  document.dispatchEvent(new Event('visibilitychange')); // wieder da: sofort neu
  direct.start();
  for (let i = 0; i < 100 && !direct.on; i++) await wait(5);
  assert.ok(direct.on, 'steht');
  server = [];
}

test('ohne RTC, bei altem Server oder altem Rahmen bleibt alles beim Server', async () => {
  server = [];
  delete globalThis.RTCPeerConnection;
  far.direkt = true; direct.start();
  globalThis.RTCPeerConnection = Peer;
  far.direkt = false; direct.start();
  await wait(10);
  assert.deepEqual([direct.on, server, pcs.length], [false, [], 0]);
  await direct.fetch('/api/albums');
  assert.deepEqual(server, ['GET /r/abc12345/api/albums']);
  assert.equal(await direct.upload('/api/photos', new FormData()), null);
});
test('das SDP: nur drei Werte hin, feste Vorlage zurück', () => {
  assert.deepEqual(offered(OFFER), { ufrag: 'aB+/', pwd: 'p'.repeat(24), abdruck: 'ab'.repeat(32) });
  const sdp = answered(ANSWER, '0');
  for (const x of ['a=ice-lite', 'a=setup:passive', 'a=fingerprint:sha-256 0F:0F', '192.168.7.2 41234 typ host', 'fd00::1 41234 typ host']) assert.ok(sdp.includes(x), x);
  for (const bad of [{ ufrag: 'a\r\nb=1' }, { id: 'x' }, { pwd: 'kurz' }, { adressen: [] }, { adressen: ['rahmen.local:41234'] }, { adressen: ['192.168.7.2:41234 typ relay'] }, { abdruck: '0F'.repeat(32) }]) assert.throws(() => answered({ ...ANSWER, ...bad }), undefined, JSON.stringify(bad));
  assert.throws(() => answered(null));
});
test('lesen und schreiben gehen am Server vorbei; Fehler des Rahmens sehen aus wie über den Server', async () => {
  await fresh();
  assert.deepEqual(JSON.parse(fetch.body), offered(OFFER));
  frame.answer = (c) => ({ s: 200, t: 'application/json', body: JSON.stringify({ m: c.head.m, p: c.head.p }) });
  assert.deepEqual(await (await direct.fetch('/api/photos?limit=1')).json(), { m: 'GET', p: '/api/photos?limit=1' });
  assert.equal((await direct.fetch('/api/plan', { method: 'PUT', body: '{"ä":1}' })).status, 200);
  assert.deepEqual([frame.done[1].head.t, frame.done[1].head.l], ['application/json', 8]);
  assert.deepEqual(server, []);
  // Dieser Weg gehört dem Server selbst.
  await direct.fetch('/api2'); assert.deepEqual(server, ['GET /api2']); server = [];
  frame.answer = () => ({ s: 429, t: 'application/json', r: 30, body: '{"code":"pause","message":"<b>"}' });
  const said = await direct.fetch('/api/status');
  assert.deepEqual([said.status, said.headers.get('Retry-After'), (await said.json()).code], [429, '30', 'rahmen']);
  frame.answer = () => ({ s: 302, t: 'text/html', body: 'x' });
  assert.equal((await direct.fetch('/api/status')).status, 502);
  frame.answer = () => ({ s: 204 });
  assert.equal((await direct.fetch('/api/albums/a', { method: 'DELETE' })).status, 204);
  frame.answer = () => ({ s: 200, t: 'image/svg+xml', body: '<svg/>' });
  await direct.fetch('/api/shown.png'); assert.deepEqual(server, ['GET /r/abc12345/api/shown.png']); // dann eben über den Server
});
test('Abriss: Lesen wird wiederholt, Schreiben nur, wenn sicher nichts angekommen ist', async () => {
  await fresh();
  frame.answer = () => { pcs.at(-1).close(); return null; };
  assert.deepEqual(await (await direct.fetch('/api/status')).json(), { server: true });
  await fresh();
  frame.answer = () => { pcs.at(-1).close(); return null; };
  await assert.rejects(direct.fetch('/api/plan', { method: 'PUT', body: '{}' }), { done: true });
  assert.deepEqual(server, [], 'nie doppelt schreiben');
  await fresh();
  frame.answer = () => { pcs.at(-1).close(); return null; };
  await direct.fetch('/api/render', { method: 'POST', body: '{}', again: true });
  assert.deepEqual(server, ['POST /r/abc12345/api/render']);
  await fresh();
  frame.grants = false; // mehr, als ohne Zustimmung geht: Das Ende kann nicht unterwegs sein
  frame.onpiece = () => pcs.at(-1).close();
  await direct.fetch('/api/plan', { method: 'PUT', body: 'x'.repeat(200_000) });
  assert.deepEqual([server, frame.done.length], [['PUT /r/abc12345/api/plan'], 0]);
  // Der Rahmen kennt die Sitzung nicht mehr: nicht ausgeführt, der Server sagt, was los ist.
  await fresh();
  frame.answer = () => ({ s: 401, body: '{}' });
  await direct.fetch('/api/plan', { method: 'PUT', body: '{}' });
  assert.deepEqual([server, direct.on], [['PUT /r/abc12345/api/plan'], false]);
});
test('api.js: unklarer Ausgang bleibt unklar', async () => {
  await fresh();
  frame.answer = () => { pcs.at(-1).close(); return null; };
  await assert.rejects(api.put('/api/plan', {}), { kind: 'offline', uncertain: true });
  assert.deepEqual(server, []);
});
const form = (n) => { const f = new FormData(); f.append('file', new Blob([new Uint8Array(n).fill(7)]), 'x.jpg'); return f; };
test('Hochladen: hält sich an PLATZ und füllt den Puffer nicht', async () => {
  await fresh();
  const seen = [];
  frame.answer = () => ({ s: 200, t: 'application/json', body: '{}' });
  assert.equal(await direct.upload('/api/photos', form(300_000)), null, 'Großes nimmt der Server');
  direct.most = Infinity;
  const said = await direct.upload('/api/photos', form(1_000_000), { onProgress: (x) => seen.push(x) });
  assert.equal(said.status, 200);
  assert.match(frame.done[0].head.t, /^multipart\/form-data; boundary=/);
  assert.ok(frame.done[0].got > 1_000_000 && pcs.at(-1).channel.most <= 256 * 1024 + 16389 && seen.at(-1) <= 1 && seen.at(-1) > 0.5);
  // Ohne Zustimmung ist nach 128 KB Schluss, und Abbrechen kommt durch.
  frame.grants = false;
  const control = new AbortController();
  const running = direct.upload('/api/photos', form(500_000), { signal: control.signal });
  await wait(50);
  assert.equal([...frame.calls.values()][0].got, 128 * 1024);
  control.abort();
  await assert.rejects(running, { name: 'AbortError' });
  await wait(5);
  assert.deepEqual([frame.aborted, frame.calls.size, frame.done.length, server], [1, 0, 1, []]);
});
test('Hochladen: voller Puffer hält an, bis er sich leert', async () => {
  frame = new Frame(); frame.answer = () => ({ s: 200, body: '{}' });
  const l = line(); l.channel.stuck = true;
  // So viel Platz, dass nur der Puffer bremst.
  const running = l.ask('/api/photos', { method: 'POST', type: 'x', body: new Uint8Array(900_000) });
  [...l.calls.values()][0].room = 1e9; l.wake();
  await wait(20);
  assert.ok(l.channel.bufferedAmount >= 256 * 1024 && l.channel.bufferedAmount < 300 * 1024, String(l.channel.bufferedAmount));
  frame.hear = ((hear) => function (ch, d) { const c = this.calls.get(new DataView(d.buffer).getUint32(1)); if (c) c.room = 1e9; hear.call(this, ch, d); })(frame.hear);
  l.channel.stuck = false; l.channel.drain();
  assert.equal((await running).status, 200);
  l.close();
});
test('Hochladen: Abriss mittendrin geht von vorn über den Server, nach dem Ende nicht', async () => {
  await fresh();
  frame.onpiece = (c) => { if (c.got > 300_000) pcs.at(-1).close(); };
  assert.equal(await direct.upload('/api/photos', form(900_000)), null);
  assert.equal(frame.done.length, 0);
  await fresh();
  frame.answer = () => { pcs.at(-1).close(); return null; };
  await assert.rejects(direct.upload('/api/photos', form(10)), { done: true });
  // Ablehnung vor dem Ende: Die Antwort zählt, der Rest geht nicht mehr hinaus.
  await fresh();
  frame.onpiece = (c) => { if (c.got > 50_000 && !c.said) { c.said = true; frame.reply(c); } };
  frame.answer = () => ({ s: 413, body: '{"code":"too_large"}' });
  const said = await direct.upload('/api/photos', form(5_000_000));
  assert.equal(said.status, 413);
});
test('Zeitlimits: gestörter Weg nach 4 s, stockender Upload nach stall', async (ctx) => {
  await fresh();
  ctx.mock.timers.enable({ apis: ['setInterval', 'Date'], now: Date.now() });
  frame.answer = () => null;
  const running = direct.fetch('/api/status');
  const writing = direct.fetch('/api/plan', { method: 'PUT', body: '{}' });
  await wait(5);
  pcs.at(-1).iceConnectionState = 'disconnected';
  ctx.mock.timers.tick(2000); assert.deepEqual(server, []);
  ctx.mock.timers.tick(1500); assert.deepEqual(server, ['GET /r/abc12345/api/status'], 'Lesendes fragt schon den Server');
  assert.equal(pcs.at(-1).channel.readyState, 'open');
  ctx.mock.timers.tick(1000);
  assert.deepEqual(await (await running).json(), { server: true });
  await assert.rejects(writing, { done: true });
  ctx.mock.timers.reset();
  await fresh();
  ctx.mock.timers.enable({ apis: ['setInterval', 'Date'], now: Date.now() });
  frame.answer = () => null;
  const stuck = direct.upload('/api/photos', form(10), { stall: 30000 });
  await wait(20);
  ctx.mock.timers.tick(31000);
  await assert.rejects(stuck, { stalled: true, done: true });
  assert.ok(direct.on, 'die Verbindung selbst ist gut');
  ctx.mock.timers.reset();
});
test('gestörter Weg: neue Anfragen nehmen gleich den Server, danach wieder den direkten', async () => {
  await fresh();
  const seen = []; const on = () => seen.push(direct.on); direct.addEventListener('change', on);
  pcs.at(-1).ice('disconnected');
  await direct.fetch('/api/status'); assert.equal(server.length, 1);
  pcs.at(-1).ice('connected');
  await direct.fetch('/api/status'); assert.equal(server.length, 1);
  pcs.at(-1).ice('failed');
  assert.deepEqual(seen, [false, true, false]);
  direct.removeEventListener('change', on);
});
test('höchstens sechs zugleich, Bilder zuletzt und höchstens drei; ein wartendes lässt sich abbrechen', async () => {
  frame = new Frame(); frame.answer = () => null;
  const l = line();
  const order = []; frame.onhead = (c) => order.push(c.head.p);
  const all = [];
  for (let i = 0; i < 5; i++) all.push(l.ask(`/image/${i}`, { picture: true }).catch(() => 'weg'));
  const control = new AbortController();
  for (let i = 0; i < 5; i++) all.push(l.ask(`/api/${i}`, i === 4 ? { signal: control.signal } : {}).catch((e) => e.name));
  await wait(5);
  assert.deepEqual(order, ['/image/0', '/image/1', '/image/2', '/api/0', '/api/1', '/api/2']);
  control.abort();
  assert.equal(await all[9], 'AbortError');
  frame.answer = () => ({ s: 200, t: 'image/png', body: PNG });
  for (const c of [...frame.calls.values()]) frame.reply(c);
  await Promise.all(all);
  assert.deepEqual(order.slice(6), ['/api/3', '/image/3', '/image/4']);
  assert.equal(frame.most, 6);
  l.close();
});
test('Unsinn vom Rahmen beendet die Verbindung', async () => {
  for (const bad of [(ch, nr) => ch.say(9, nr), (ch, nr) => ch.say(2, nr, [1]), (ch, nr) => ch.say(3, nr), (ch, nr) => ch.say(1, nr, [123]), (ch, nr) => { ch.say(1, nr, new TextEncoder().encode('{"s":200,"l":5}')); ch.say(3, nr); }]) {
    frame = new Frame(); const l = line(); frame.answer = (c) => { bad(c.ch, c.nr); return null; };
    await assert.rejects(l.ask('/api/status'), { done: true });
    assert.ok(l.closed);
  }
});
test('Bilder: nur PNG und JPEG als Blob; Absagen und Unsinn kommen als Angabe', async () => {
  await fresh();
  frame.answer = () => ({ s: 200, t: 'image/png', body: PNG });
  const { blob } = await direct.picture('/api/media/images/thumb/a.jpg?r=0');
  assert.deepEqual([blob.type, blob.size, server.length], ['image/png', PNG.length, 0]);
  frame.answer = () => ({ s: 503, t: 'application/json', r: 7, body: '{"code":"busy"}' });
  assert.deepEqual(await direct.picture('/image/b.jpg'), { status: 503, code: 'rahmen', after: 7 });
  frame.answer = () => ({ s: 200, t: 'image/png', body: '<svg onload=1>' });
  assert.deepEqual(await direct.picture('/image/b.jpg'), { status: 502, code: 'falsche_antwort' });
});
test('Die Leitung schweigt, der Browser merkt nichts: Lesen geht nach kurzer Frist über den Server, dann gilt sie als weg', async () => {
  for (const [ask, most] of [[() => direct.picture('/image/a.jpg'), 2200], [() => direct.fetch('/api/status'), 3200]]) {
    await fresh();
    frame.answer = () => null;
    const begun = Date.now();
    await ask();
    assert.ok(Date.now() - begun < most, String(Date.now() - begun));
    assert.equal(server.length, 1);
    await wait(1200);
    assert.equal(direct.on, false, 'nicht mehr direkt');
  }
});
test('Langsam, aber hörbar: keine zweite Anfrage. Antwortet der Rahmen nach der Frist doch, bleibt die Leitung', async () => {
  await fresh();
  const slow = direct.fetch('/api/plan');
  await wait(5);
  frame.answer = () => null;
  const picture = direct.picture('/image/a.jpg');
  await wait(5);
  const c = frame.done.at(-1);
  for (let i = 0; i < 6; i++) { await wait(500); c.ch.say(...(i ? [2, c.nr, PNG] : [1, c.nr, new TextEncoder().encode('{"s":200,"t":"image/png"}')])); }
  c.ch.say(3, c.nr);
  assert.ok((await picture).blob && (await slow).ok);
  assert.equal(server.length, 0);
  frame.answer = (x) => wait(1700).then(() => ({ s: 200, t: 'image/png', body: PNG, x }));
  await direct.picture('/image/b.jpg');
  await wait(1200);
  assert.deepEqual([server.length, direct.on], [1, true]);
});
test('Schweigt die Leitung, wird Schreibendes weder verdoppelt noch abgebrochen', async () => {
  await fresh();
  frame.answer = () => null;
  let over = false;
  const control = new AbortController();
  direct.fetch('/api/plan', { method: 'PUT', body: '{}', signal: control.signal }).catch(() => { over = true; });
  await direct.fetch('/api/status');
  await wait(1200);
  assert.deepEqual([over, direct.on, server], [false, false, ['GET /r/abc12345/api/status']]);
  control.abort();
  await wait(5);
  assert.ok(over && pcs.at(-1).channel.readyState === 'closed');
});
test('Bilder nehmen den direkten Weg nur, solange er nicht deutlich langsamer ist', async () => {
  await fresh();
  const real = globalThis.fetch;
  for (const pc of pcs) pc.close();
  globalThis.fetch = async (a, i) => { server.push(a); await real(a, i); return new Response(new Blob([new Uint8Array(PNG)], { type: 'image/png' })); };
  for (let i = 0; i < 4; i++) await direct.picture('/image/x.jpg');
  globalThis.fetch = real;
  await fresh();
  frame.answer = () => wait(200).then(() => ({ s: 200, t: 'image/png', body: PNG }));
  assert.ok(direct.near);
  for (let i = 0; i < 6; i++) await direct.picture('/image/x.jpg');
  assert.deepEqual([direct.on, direct.near], [true, false]);
});
test('Verlängern jede Minute; sagt der Server nein, ist Schluss, schweigt er, nicht', async (ctx) => {
  ctx.mock.timers.enable({ apis: ['setInterval'] });
  await fresh();
  const weiter = 'POST /r/abc12345/direkt/0123456789abcdef/weiter';
  ctx.mock.timers.tick(60000); await wait(5);
  assert.deepEqual([server, direct.on], [[weiter], true]);
  fetch.weiter = () => { throw new TypeError('kein Netz'); };
  ctx.mock.timers.tick(60000); await wait(5);
  assert.ok(direct.on);
  fetch.weiter = () => new Response('{"code":"gesperrt"}', { status: 403 });
  ctx.mock.timers.tick(60000); await wait(5);
  assert.equal(direct.on, false);
  server = []; ctx.mock.timers.tick(600000); await wait(5);
  assert.deepEqual(server, []);
  fetch.weiter = null;
});
test('verborgen: nach 30 s zu, aber nicht mitten in einer Übertragung; wieder sichtbar baut es neu auf', async (ctx) => {
  await fresh();
  ctx.mock.timers.enable({ apis: ['setTimeout'] });
  const rest = async () => { for (let i = 0; i < 20; i++) await new Promise(setImmediate); };
  frame.answer = () => new Promise((go) => { frame.go = () => go({ s: 200, body: '{}' }); });
  const running = direct.fetch('/api/albums');
  await rest();
  document.hidden = true; document.dispatchEvent(new Event('visibilitychange'));
  ctx.mock.timers.tick(31000); assert.ok(direct.on, 'läuft noch');
  frame.go(); await running;
  ctx.mock.timers.tick(31000); assert.equal(direct.on, false);
  server = []; ctx.mock.timers.tick(3600000); await rest(); assert.deepEqual(server, [], 'verborgen kein Versuch');
  ctx.mock.timers.reset();
  document.hidden = false; document.dispatchEvent(new Event('visibilitychange'));
  await wait(50);
  assert.ok(direct.on);
});
test('Aufbau scheitert oder dauert zu lange: Die Seite merkt nichts', async () => {
  for (const pc of pcs) pc.close();
  far.direkt = true; pcs = []; server = [];
  fetch.direkt = () => new Response('{}', { status: 404 });
  document.dispatchEvent(new Event('visibilitychange'));
  await wait(20);
  assert.deepEqual([direct.on, server], [false, ['POST /r/abc12345/direkt']]);
  assert.equal((await direct.fetch('/api/status')).status, 200);
});
test('Ende', () => { far.direkt = false; for (const pc of pcs) pc.close(); setTimeout(() => process.exit(), 50).unref(); });
