// Eigener Hotspot: Rahmen ohne Internet betreiben, Zugang zeigen, Zeiten wählen, zurück ins WLAN.
import { h, fill } from '../core/dom.js';
import { api } from '../core/api.js';
import { choiceField, form, textField, timeRangeField } from '../core/fields.js';
import { button, card, confirmDialog, disclosure, notice, section } from '../core/ui.js';
import { plugTrick } from '../core/session.js';
import { wifiText } from '../pages/baukasten/qr.js';
import { ADDRESS, qrImage } from './qr.js';
import { openAccessCard } from './zugangskarte.js';

const PATH = '/api/device/hotspot';
/** Ohne leicht verwechselbare Zeichen (0 o, 1 l i). */
const LETTERS = 'abcdefghjkmnpqrstuvwxyz23456789';

/** Drei Blöcke zu vier Zeichen: gut abzutippen und nicht zu erraten. */
export function suggestPassword() {
  const out = [];
  while (out.length < 12) for (const b of crypto.getRandomValues(new Uint8Array(24))) if (b < 248 && out.length < 12) out.push(LETTERS[b % 31]);
  return [0, 4, 8].map((i) => out.slice(i, i + 4).join('')).join('-');
}
const bytes = (text) => new TextEncoder().encode(text).length;
export const nameProblem = (text) => (!text.trim() ? 'Bitte gib dem Hotspot einen Namen.' : bytes(text) > 32 ? 'Der Name ist zu lang. Nimm höchstens 32 Zeichen, Umlaute zählen doppelt.' : null);
export const passwordProblem = (text) => (/[^ -~]/.test(text) ? 'Bitte ohne Umlaute und Emojis, damit sich jedes Gerät verbinden kann.' : text.length < 8 || text.length > 63 ? 'Das Passwort braucht 8 bis 63 Zeichen.' : null);
const clock = (m) => `${String(Math.floor(m / 60)).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`;
const minutes = (t) => { const [a, b] = t.split(':').map(Number); return a * 60 + b; };

const PROBLEMS = {
  unused: 'Zehn Minuten lang hat sich niemand über den neuen Hotspot angemeldet. Darum gilt wieder die Einstellung von vorher.',
  start_failed: 'Der neue Hotspot ließ sich nicht starten. Darum gilt wieder die Einstellung von vorher.',
  storage: 'Die Umstellung ließ sich nicht speichern, vielleicht ist die Speicherkarte voll. Darum gilt wieder die Einstellung von vorher.',
};

/** Name, Passwort und Zeiten. value liefert die Angaben für den Rahmen. */
function fields(config) {
  const name = textField({ label: 'Name des Hotspots', value: config.ssid, hint: 'So heißt das WLAN in der Liste deines Handys.' });
  const password = textField({ label: 'WLAN-Passwort', value: config.password, hint: 'Nicht dasselbe wie das Passwort, mit dem du dich hier anmeldest. Vergessen ist nicht schlimm: Nach dreimal Stecker ziehen zeigt es das Display.' });
  for (const f of [name, password]) for (const [k, v] of [['autocapitalize', 'off'], ['autocorrect', 'off'], ['autocomplete', 'off'], ['spellcheck', 'false']]) f.input.setAttribute(k, v);
  password.append(h('div', { class: 'knopfreihe' }, button({ label: 'Neues vorschlagen', icon: 'refresh-cw', small: true, onClick: () => { password.value = suggestPassword(); password.setError(null); } })));
  const t = config.times;
  const range = timeRangeField({ label: 'Täglich senden', allDay: false, value: t.kind === 'daily' ? { from: clock(t.from), to: clock(t.to) } : { from: '17:00', to: '21:00' } });
  const show = () => { range.hidden = times.value !== 'daily'; };
  const times = choiceField({
    label: 'Wann ist der Hotspot an?', layout: 'liste', value: t.kind, onChange: () => show(),
    options: [
      { value: 'daily', label: 'Jeden Tag zu einer festen Zeit', text: 'Guter Mittelweg, zum Beispiel abends' },
      { value: 'after_power', label: 'Nur nach dem Einstecken', text: '30 Minuten lang, danach Stecker kurz ziehen. Braucht am wenigsten Strom' },
      { value: 'always', label: 'Immer', text: 'Jederzeit erreichbar. Braucht am meisten Strom' },
    ],
  });
  show();
  const note = h('p', { class: 'feld__hinweis' }, 'Nach jedem Einstecken ist er in jedem Fall 30 Minuten an, und solange du etwas einstellst, bleibt er an. Wie viel Strom das Senden kostet, ist an diesem Rahmen nicht gemessen. Sicher ist nur: Je kürzer, desto weniger.');
  return {
    list: [name, password, times, range, note],
    check: () => [nameProblem(name.value) && [name, nameProblem(name.value)], passwordProblem(password.value) && [password, passwordProblem(password.value)], times.value === 'daily' && range.problem() && [range, range.problem()]],
    get value() { return { ssid: name.value, password: password.value, times: times.value === 'daily' ? { kind: 'daily', from: minutes(range.value.from), to: minutes(range.value.to) } : { kind: times.value } }; },
  };
}

/** Umstellen mit klarer Ansage vorher und Anleitung danach. */
function change(value, away) {
  confirmDialog({
    title: 'Auf den Hotspot umstellen?',
    text: `Dein Handy verliert gleich die Verbindung. Verbinde es dann mit dem WLAN „${value.ssid}“ und melde dich innerhalb von 10 Minuten an. Meldet sich niemand an, gilt wieder die Einstellung von jetzt.`,
    confirm: 'Jetzt umstellen', busy: 'Einen Moment',
    onConfirm: async () => {
      await api.post(PATH, value);
      away({ title: 'Weiter mit dem neuen Hotspot', text: `Das Display zeigt gleich einen QR-Code. Scanne ihn oder verbinde dein Handy mit „${value.ssid}“. Öffne dann ${ADDRESS} im Browser und melde dich innerhalb von 10 Minuten mit dem Passwort des Rahmens an. Erst dann bleibt es dabei.` });
    },
  });
}

function access(config) {
  const qr = qrImage(wifiText(config), `QR-Code für das WLAN ${config.ssid}`);
  return h('div', { class: 'device-zugang' }, qr, h('dl', { class: 'device-zahlen' },
    h('div', null, h('dt', null, 'WLAN'), h('dd', null, config.ssid)),
    h('div', null, h('dt', null, 'Passwort'), h('dd', null, config.password)),
    h('div', null, h('dt', null, 'Adresse'), h('dd', null, ADDRESS))));
}

/** state: Antwort von GET /api/device/hotspot. away: ersetzt die Seite durch eine Anleitung. */
export function hotspotSection({ state, away, signal }) {
  const top = h('div', { class: 'stapel' });
  const trial = () => fill(top,
    state.trial_s != null && notice({ kind: 'warning', title: 'Die Umstellung läuft auf Probe', text: `Verbinde dich mit „${state.config.ssid}“ und melde dich dort an. Noch etwa ${Math.max(1, Math.ceil(state.trial_s / 60))} Minuten, sonst gilt wieder die Einstellung von vorher.` }),
    state.trial_s == null && state.problem && notice({ kind: 'warning', title: 'Die letzte Umstellung wurde zurückgenommen', text: PROBLEMS[state.problem] }),
    state.own && state.home_failed && notice({ kind: 'warning', title: 'Dein WLAN war nicht erreichbar', text: 'Der Rahmen hat es nicht gefunden oder das Passwort hat sich geändert. Darum läuft wieder der eigene Hotspot. Unter „Zurück ins WLAN“ kannst du es neu versuchen oder ein anderes auswählen.' }));
  trial();
  if (state.trial_s != null) {
    const timer = setInterval(() => { if (!document.hidden) api.get(PATH, { signal }).then((s) => { state = s; trial(); if (s.trial_s == null) clearInterval(timer); }, () => {}); }, 15000);
    signal.addEventListener('abort', () => clearInterval(timer));
  }
  const done = h('div', { class: 'stapel' });
  const say = (title, text) => fill(done, notice({ kind: 'success', title, text }));

  if (!state.own) {
    // Ohne eigenen Betrieb steht hier das Passwort des Einrichtungs-Hotspots: lieber ein frischer Vorschlag.
    const f = fields({ ssid: state.config.ssid || 'Bilderrahmen', password: suggestPassword(), times: { kind: 'daily', from: 1020, to: 1260 } });
    return h('div', { class: 'stapel' }, top, disclosure({
      title: 'Ohne Internet nutzen', summary: 'Nur über den eigenen Hotspot des Rahmens',
      children: [
        h('p', null, 'Der Rahmen verlässt dein WLAN und macht ein eigenes auf. Fotos, Seiten, Plan und Kalenderblatt gehen weiter. Wetter, verbundene Kalender, Home Assistant, Updates und der Zugriff von unterwegs brauchen Internet und pausieren.'),
        form({ fields: f.list, submit: 'Auf Hotspot umstellen', check: f.check, onSubmit: () => change(f.value, away) }),
      ],
    }));
  }

  const f = fields(state.config);
  const edit = form({
    fields: f.list, submit: 'Hotspot ändern', busy: 'Wird gespeichert', check: f.check,
    onSubmit: async () => {
      fill(done);
      const next = f.value;
      if (next.ssid !== state.config.ssid || next.password !== state.config.password) { change(next, away); return; }
      await api.post(PATH, next);
      state = { ...state, config: next };
      say('Zeiten gespeichert', next.times.kind === 'daily' ? `Der Hotspot ist täglich von ${clock(next.times.from)} bis ${clock(next.times.to)} Uhr an.` : next.times.kind === 'always' ? 'Der Hotspot ist jetzt immer an.' : 'Der Hotspot ist nach jedem Einstecken 30 Minuten an.');
    },
  });
  const show = button({ label: 'Auf dem Display zeigen', icon: 'monitor', busy: 'Einen Moment', onClick: async () => { await api.post(`${PATH}/show`); say('Kommt gleich aufs Display', 'Dort stehen Name, Passwort und QR-Code. Wer davor steht, kann sie lesen.'); } });
  const home = () => confirmDialog({
    title: 'Wieder mit dem WLAN zu Hause verbinden?',
    text: 'Dein Handy verliert die Verbindung zum Hotspot. Verbinde es danach wieder mit deinem WLAN. Findet der Rahmen es nicht, macht er seinen Hotspot wieder auf.',
    confirm: 'Mit WLAN verbinden', busy: 'Einen Moment',
    onConfirm: async () => { await api.post(`${PATH}/leave`); away({ title: 'Weiter am Bilderrahmen', text: 'Der Rahmen verbindet sich mit deinem WLAN. Nach ein bis zwei Minuten zeigt das Display, unter welcher Adresse du ihn erreichst.' }); },
  });
  const other = () => confirmDialog({
    title: 'Ein WLAN auswählen?',
    text: 'Der Rahmen startet dafür die Einrichtung und dein Handy verliert die Verbindung. Das Display zeigt dir, wie es weitergeht.',
    confirm: 'WLAN auswählen', busy: 'Einen Moment',
    onConfirm: async () => { await api.post('/api/device/wifi/change'); away({ title: 'Weiter am Bilderrahmen', text: 'Schau auf das Display. Nach etwa einer Minute zeigt es ein WLAN mit QR-Code. Scanne ihn und wähle auf der Seite, die sich öffnet, dein WLAN.' }); },
  });
  return section({ title: 'WLAN und Hotspot', text: 'Der Rahmen läuft ohne Internet, nur über seinen eigenen Hotspot.', children: h('div', { class: 'stapel' }, top,
    card(access(state.config), h('div', { class: 'knopfreihe' }, show, button({ label: 'Zugangskarte drucken', icon: 'qr-code', onClick: () => openAccessCard(state.config) })), done,
      h('p', { class: 'feld__hinweis' }, `Passwort vergessen und kein Handy kommt mehr ins WLAN? ${plugTrick} Dann steht das Passwort auf dem Display. Druck dir das am besten gleich als Karte aus.`)),
    disclosure({ title: 'Name, Passwort und Zeiten ändern', children: edit }),
    disclosure({ title: 'Zurück ins WLAN', summary: 'Damit Wetter, Kalender und Updates wieder gehen', children: h('div', { class: 'knopfreihe' },
      state.home_known && button({ label: 'Mit dem WLAN zu Hause verbinden', icon: 'wifi', onClick: home }),
      button({ label: state.home_known ? 'Anderes WLAN auswählen' : 'WLAN auswählen', kind: state.home_known ? 'quiet' : 'plain', icon: 'wifi', onClick: other })) })) });
}
