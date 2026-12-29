// Ersteinrichtung: Das Passwort ist gesetzt, aber die Anmeldung danach blieb aus.
import { document, find, press, type } from '../../../../dev/dom.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';

globalThis.location ??= { pathname: '/login', hash: '', href: 'http://rahmen/login' };
document.documentElement.lang = 'en';
const { setupForm } = await import('../session.js');

let real; let drop; let calls;
globalThis.fetch = async (path, { body } = {}) => {
  const { password } = body ? JSON.parse(body) : {};
  calls.push(path.split('/').at(-1));
  if (path.endsWith('/status')) return Response.json({ password_set: !!real });
  if (path.endsWith('/setup')) { if (real) return Response.json({ message: 'password already set' }, { status: 403 }); real = password; return Response.json({ ok: true }); }
  if (drop) { drop = false; throw new TypeError('Load failed'); }
  return password === real ? Response.json({ ok: true }) : Response.json({ message: 'invalid password' }, { status: 401 });
};
function open() {
  let done = 0; real = null; drop = true; calls = [];
  document.body.replaceChildren(setupForm(() => { done++; }));
  return () => done;
}
const input = () => document.querySelector('input');

test('zweiter Versuch mit demselben Passwort meldet an', async () => {
  const done = open(); type(input(), 'sonnenblume');
  await press('Set password'); assert.equal(done(), 0);
  await press('Set password'); assert.equal(done(), 1);
  assert.deepEqual(calls, ['setup', 'login', 'setup', 'status', 'login']);
});
test('zweiter Versuch mit einem anderen Passwort führt zur Anmeldung', async () => {
  const done = open(); type(input(), 'sonnenblume'); await press('Set password');
  type(input(), 'ganz anders'); await press('Set password');
  assert.ok(!find('Set password') && document.body.textContent.includes('already has a password'));
  type(input(), 'sonnenblume'); await press('Sign in'); assert.equal(done(), 1);
});
test('eine andere Ablehnung bleibt eine', async () => {
  const done = open(); const old = globalThis.fetch;
  globalThis.fetch = async (path) => (path.endsWith('/status') ? Response.json({ password_set: false }) : Response.json({}, { status: 403 }));
  try { type(input(), 'sonnenblume'); await press('Set password'); } finally { globalThis.fetch = old; }
  assert.ok(done() === 0 && find('Set password') && document.body.textContent.includes('refused'));
});
