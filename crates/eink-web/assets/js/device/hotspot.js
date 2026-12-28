// Eigener Hotspot: Rahmen ohne Internet betreiben, Zugang zeigen, Zeiten wählen, zurück ins WLAN.
import { t, tn } from '../core/sprache.js';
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
export const nameProblem = (text) => (!text.trim() ? t('Please give the hotspot a name.') : bytes(text) > 32 ? t('The name is too long. Use 32 characters at most; accented letters count twice.') : null);
export const passwordProblem = (text) => (/[^ -~]/.test(text) ? t('Please leave out accented letters and emojis so that every device can connect.') : text.length < 8 || text.length > 63 ? t('The password needs 8 to 63 characters.') : null);
const clock = (m) => `${String(Math.floor(m / 60)).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`;
const minutes = (text) => { const [a, b] = text.split(':').map(Number); return a * 60 + b; };

const PROBLEMS = {
  unused: t('Nobody signed in through the new hotspot for ten minutes. That is why the previous setting is back.'),
  start_failed: t('The new hotspot could not be started. That is why the previous setting is back.'),
  storage: t('The change could not be saved, perhaps because the memory card is full. That is why the previous setting is back.'),
};

/** Name, Passwort und Zeiten. value liefert die Angaben für den Rahmen. */
function fields(config) {
  const name = textField({ label: t('Hotspot name'), value: config.ssid, hint: t('This is what the Wi-Fi is called in your phone’s list.') });
  const password = textField({ label: t('Wi-Fi password|hotspot'), value: config.password, hint: t('Not the same as the password you sign in with here. Forgetting it is no problem: Unplug the frame three times and the display shows it.') });
  for (const f of [name, password]) for (const [k, v] of [['autocapitalize', 'off'], ['autocorrect', 'off'], ['autocomplete', 'off'], ['spellcheck', 'false']]) f.input.setAttribute(k, v);
  password.append(h('div', { class: 'knopfreihe' }, button({ label: t('Suggest a new one'), icon: 'refresh-cw', small: true, onClick: () => { password.value = suggestPassword(); password.setError(null); } })));
  const at = config.times;
  const range = timeRangeField({ label: t('Daily hours'), allDay: false, value: at.kind === 'daily' ? { from: clock(at.from), to: clock(at.to) } : { from: '17:00', to: '21:00' } });
  const show = () => { range.hidden = times.value !== 'daily'; };
  const times = choiceField({
    label: t('When is the hotspot on?'), layout: 'liste', value: at.kind, onChange: () => show(),
    options: [
      { value: 'daily', label: t('Every day at a set time'), text: t('A good compromise, for example in the evening') },
      { value: 'after_power', label: t('Only after plugging in'), text: t('For 30 minutes, after that briefly unplug the frame. Uses the least power') },
      { value: 'always', label: t('Always'), text: t('Reachable at any time. Uses the most power') },
    ],
  });
  show();
  const note = h('p', { class: 'feld__hinweis' }, t('Whatever you choose, it is on for 30 minutes each time you plug in the frame, and it stays on while you change settings. How much power it uses has not been measured on this frame. One thing is certain: the shorter, the less.'));
  return {
    list: [name, password, times, range, note],
    check: () => [nameProblem(name.value) && [name, nameProblem(name.value)], passwordProblem(password.value) && [password, passwordProblem(password.value)], times.value === 'daily' && range.problem() && [range, range.problem()]],
    get value() { return { ssid: name.value, password: password.value, times: times.value === 'daily' ? { kind: 'daily', from: minutes(range.value.from), to: minutes(range.value.to) } : { kind: times.value } }; },
  };
}

/** Umstellen mit klarer Ansage vorher und Anleitung danach. */
function change(value, away) {
  confirmDialog({
    title: t('Switch to the hotspot?'),
    text: t('Your phone is about to lose the connection. Then connect it to the Wi-Fi “{ssid}” and sign in within 10 minutes. If nobody signs in, the current setting returns.', { ssid: value.ssid }),
    confirm: t('Switch now'), busy: t('One moment'),
    onConfirm: async () => {
      await api.post(PATH, value);
      away({ title: t('Continue with the new hotspot'), text: t('The display will show a QR code in a moment. Scan it or connect your phone to “{ssid}”. Then open {ADDRESS} in your browser and sign in with the frame’s password within 10 minutes. Only then does the change stay.', { ssid: value.ssid, ADDRESS }) });
    },
  });
}

function access(config) {
  const qr = qrImage(wifiText(config), t('QR code for the Wi-Fi {ssid}', { ssid: config.ssid }));
  return h('div', { class: 'device-zugang' }, qr, h('dl', { class: 'device-zahlen' },
    h('div', null, h('dt', null, t('Wi-Fi')), h('dd', null, config.ssid)),
    h('div', null, h('dt', null, t('Password')), h('dd', null, config.password)),
    h('div', null, h('dt', null, t('Address')), h('dd', null, ADDRESS))));
}

/** state: Antwort von GET /api/device/hotspot. away: ersetzt die Seite durch eine Anleitung. */
export function hotspotSection({ state, away, signal }) {
  const top = h('div', { class: 'stapel' });
  const trial = () => fill(top,
    state.trial_s != null && notice({ kind: 'warning', title: t('The change is on trial'), text: tn(Math.max(1, Math.ceil(state.trial_s / 60)), 'Connect to “{wifi}” and sign in there. You have about {n} minute left, then the previous setting returns.', 'Connect to “{wifi}” and sign in there. You have about {n} minutes left, then the previous setting returns.', { wifi: state.config.ssid }) }),
    state.trial_s == null && state.problem && notice({ kind: 'warning', title: t('The last change was undone'), text: PROBLEMS[state.problem] }),
    state.own && state.home_failed && notice({ kind: 'warning', title: t('Your Wi-Fi could not be reached'), text: t('The frame did not find it, or the password has changed. That is why its own hotspot is running again. Under “Back to Wi-Fi” you can try again or choose a different one.') }));
  trial();
  if (state.trial_s != null) {
    const timer = setInterval(() => { if (!document.hidden) api.get(PATH, { signal }).then((s) => { state = s; trial(); if (s.trial_s == null) clearInterval(timer); }, () => {}); }, 15000);
    signal.addEventListener('abort', () => clearInterval(timer));
  }
  const done = h('div', { class: 'stapel' });
  const say = (title, text) => fill(done, notice({ kind: 'success', title, text }));

  if (!state.own) {
    // Ohne eigenen Betrieb steht hier das Passwort des Einrichtungs-Hotspots: lieber ein frischer Vorschlag.
    const f = fields({ ssid: state.config.ssid || 'E-Ink Display', password: suggestPassword(), times: { kind: 'daily', from: 1020, to: 1260 } });
    return h('div', { class: 'stapel' }, top, disclosure({
      title: t('Use without internet'), summary: t('Only through the frame’s own hotspot'),
      children: [
        h('p', null, t('The frame leaves your Wi-Fi and opens its own. Photos, pages, schedule and date page keep working. Weather, connected calendars, Home Assistant, updates and access away from home need internet and pause.')),
        form({ fields: f.list, submit: t('Switch to hotspot'), check: f.check, onSubmit: () => change(f.value, away) }),
      ],
    }));
  }

  const f = fields(state.config);
  const edit = form({
    fields: f.list, submit: t('Change hotspot'), busy: t('Saving'), check: f.check,
    onSubmit: async () => {
      fill(done);
      const next = f.value;
      if (next.ssid !== state.config.ssid || next.password !== state.config.password) { change(next, away); return; }
      await api.post(PATH, next);
      state = { ...state, config: next };
      say(t('Times saved'), next.times.kind === 'daily' ? t('The hotspot is on every day from {from} to {to}.', { from: clock(next.times.from), to: clock(next.times.to) }) : next.times.kind === 'always' ? t('The hotspot is now always on.') : t('The hotspot is on for 30 minutes each time you plug in the frame.'));
    },
  });
  const show = button({ label: t('Show on the display'), icon: 'monitor', busy: t('One moment'), onClick: async () => { await api.post(`${PATH}/show`); say(t('Coming up on the display'), t('It shows the name, password and QR code. Anyone standing in front of it can read them.')); } });
  const home = () => confirmDialog({
    title: t('Connect to your home Wi-Fi again?'),
    text: t('Your phone loses the connection to the hotspot. Connect it to your own Wi-Fi again afterwards. If the frame does not find that Wi-Fi, it opens its hotspot again.'),
    confirm: t('Connect to Wi-Fi'), busy: t('One moment'),
    onConfirm: async () => { await api.post(`${PATH}/leave`); away({ title: t('Continue at the frame'), text: t('The frame is connecting to your Wi-Fi. After one or two minutes the display shows the address where you can reach it.') }); },
  });
  const other = () => confirmDialog({
    title: t('Choose a Wi-Fi network?'),
    text: t('The frame starts its setup for this, and your phone loses the connection. The display shows you what to do next.'),
    confirm: t('Choose Wi-Fi'), busy: t('One moment'),
    onConfirm: async () => { await api.post('/api/device/wifi/change'); away({ title: t('Continue at the frame'), text: t('Look at the display. After about a minute it shows a Wi-Fi with a QR code. Scan it and choose your own Wi-Fi on the page that opens.') }); },
  });
  return section({ title: t('Wi-Fi and hotspot'), text: t('The frame runs without internet, only through its own hotspot.'), children: h('div', { class: 'stapel' }, top,
    card(access(state.config), h('div', { class: 'knopfreihe' }, show, button({ label: t('Print access card'), icon: 'qr-code', onClick: () => openAccessCard(state.config) })), done,
      h('p', { class: 'feld__hinweis' }, t('Forgot the password and no phone can join the Wi-Fi anymore? {plugTrick} The display then shows the password. It is best to print this as a card right away.', { plugTrick }))),
    disclosure({ title: t('Change name, password and times'), children: edit }),
    disclosure({ title: t('Back to Wi-Fi'), summary: t('So that weather, calendars and updates work again'), children: h('div', { class: 'knopfreihe' },
      state.home_known && button({ label: t('Connect to your home Wi-Fi'), icon: 'wifi', onClick: home }),
      button({ label: state.home_known ? t('Choose a different Wi-Fi') : t('Choose Wi-Fi'), kind: state.home_known ? 'quiet' : 'plain', icon: 'wifi', onClick: other })) })) });
}
