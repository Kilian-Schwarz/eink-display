import '../../../../dev/sprache/deutsch.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
globalThis.document ??= { addEventListener() {}, querySelectorAll: () => [] };
const { GROUPS, framesText, states, updateText, wifiText } = await import('../uebersicht.js');

const net = { mode: 'online', ssid: 'Beispielnetz', signal: 80 };
const base = {
  status: { offline: false, net, panel: { state: 'idle' } },
  saved: { sleep: { from: '23:00', to: '06:00' }, device_name: 'flur', place: null, auto_update: true },
  panel: { state: 'ready', display_type: 'waveshare_7in5_v2' }, update: { current: '2.0.0', available: null, state: 'idle' },
  frames: { peers: [] }, people: [], passwordSet: true,
};

test('jeder Abschnitt steht genau einmal in der Übersicht', () => {
  const all = GROUPS.flatMap(([, ids]) => ids);
  assert.equal(new Set(all).size, all.length);
  assert.equal(all.length, 22);
});

test('die Übersicht nennt, was gerade gilt', () => {
  const s = states(base);
  assert.equal(s.ruhezeit, 'Nachts Ruhe von 23:00 bis 06:00 Uhr');
  assert.equal(s.display, 'Schwarz-Weiß, 7,5 Zoll');
  assert.equal(s.name, 'flur, noch kein Ort gewählt');
  assert.equal(s.passwort, 'Festgelegt');
  assert.equal(s.geburtstage, 'Noch niemand eingetragen');
  const other = states({ ...base, saved: { ...base.saved, sleep: null }, passwordSet: false, panel: { state: 'no_hardware' }, update: null });
  assert.deepEqual([other.ruhezeit, other.passwort, other.display, 'update' in other], ['Ohne Nachtruhe', 'Noch keins festgelegt', 'Noch nicht eingerichtet', false]);
  assert.equal(states({ ...base, status: { ...base.status, panel: { state: 'error' } } }).display, 'Antwortet nicht');
});

test('Sprache: eine Angabe, solange Oberfläche und Display gleich sind', () => {
  const said = (language) => states({ ...base, saved: { ...base.saved, language } }).sprache;
  assert.deepEqual([said(undefined), said('de'), said('en')], ['Deutsch', 'Deutsch', 'Hier Deutsch, auf dem Display English']);
});

test('Update: bereit, läuft, gescheitert und ohne Internet', () => {
  const u = base.update;
  assert.equal(updateText(u, true), 'Version 2.0.0, Neues kommt nachts von selbst');
  assert.equal(updateText(u, false), 'Version 2.0.0, Neues spielst du selbst ein');
  assert.equal(updateText({ ...u, available: '2.1.0' }, true), 'Version 2.1.0 ist verfügbar');
  assert.equal(updateText({ ...u, available: '2.1.0', state: 'installing' }, true), 'Wird gerade eingespielt');
  assert.equal(updateText({ ...u, available: '2.1.0', state: 'failed' }, true), 'Hat nicht geklappt, Version 2.0.0 läuft weiter');
  assert.equal(updateText({ ...u, available: '2.1.0' }, true, true), 'Version 2.0.0');
});

test('WLAN und zweiter Rahmen', () => {
  assert.equal(wifiText({ net }), 'Verbunden mit „Beispielnetz“, guter Empfang');
  assert.equal(wifiText({ net: { mode: 'offline' } }), 'Nicht verbunden');
  assert.equal(wifiText({ net, offline: true }), 'Eigener Hotspot, ohne Internet');
  assert.equal(framesText({ peers: [] }), 'Noch keiner verbunden');
  assert.equal(framesText({ peers: [{ card: { name: 'Flur' } }, { card: { name: 'Küche' } }] }), 'Verbunden mit „Flur“ und „Küche“');
  assert.equal(framesText({ peers: [], pairing: {} }), 'Das Verbinden ist noch nicht fertig');
  assert.equal(framesText({ error: {} }), 'Gerade nicht zu erfahren');
});
