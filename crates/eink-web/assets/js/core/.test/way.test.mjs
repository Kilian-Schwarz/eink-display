// Der Rückweg endet, wenn jemand woanders hingeht.
import test from 'node:test';
import assert from 'node:assert/strict';

const store = new Map();
globalThis.location ??= { pathname: '/', hash: '' };
globalThis.sessionStorage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v), removeItem: (k) => store.delete(k) };
const way = await import('../way.js');
const { parse } = await import('../router.js');
const go = (hash) => way.visit(parse(hash));
const begin = () => way.begin({ slot: 'neu', label: 'x', known: ['alt'], hash: '#plan/neu?schritt=was' });

test('beim Anlegen und auf der neuen Seite bleibt der Rückweg, danach endet er', () => {
  begin(); go('#seiten/neu'); go('#seiten/neu/albumseite'); go('#seiten/d-1?neu=ja'); go('#seiten/d-1/gestalten');
  assert.ok(way.pending('d-1'));
  for (const away of ['#fotos', '#start', '#plan', '#seiten', '#seiten/ordner/f1']) { begin(); go(away); assert.equal(way.pending(), null, away); }
});
test('Fertiges wartet nur auf sein Ziel', () => {
  begin(); way.finish({ show: 1 }); go('#plan/neu?schritt=was'); assert.deepEqual(way.take('neu'), { show: 1 });
  begin(); way.finish({ show: 1 }); go('#fotos'); assert.equal(way.take('neu'), null);
});
