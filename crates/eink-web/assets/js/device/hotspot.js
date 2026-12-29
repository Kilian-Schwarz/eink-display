// Eigener Hotspot: Rahmen ohne Internet betreiben, Zugang zeigen, Zeiten wählen, zurück ins WLAN.
import { t, tn } from '../core/sprache.js';
import { h, fill } from '../core/dom.js';
import { api } from '../core/api.js';
import { choiceField, form, textField, timeRangeField } from '../core/fields.js';
import { button, card, confirmDialog, disclosure, notice, openDialog, section } from '../core/ui.js';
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
  unused: t('Nobody signed in within ten minutes.'),
  start_failed: t('The new hotspot could not be started.'),
  storage: t('It could not be saved. Perhaps the memory card is full.'),
};

/** Name, Passwort und Zeiten. value liefert die Angaben für den Rahmen. */
function fields(config) {
  const name = textField({ label: t('Hotspot name'), value: config.ssid });
  const password = textField({ label: t('Wi-Fi password|hotspot'), value: config.password, hint: t('Only for this Wi-Fi, not for signing in here.') });
  for (const f of [name, password]) for (const [k, v] of [['autocapitalize', 'off'], ['autocorrect', 'off'], ['autocomplete', 'off'], ['spellcheck', 'false']]) f.input.setAttribute(k, v);
  password.append(h('div', { class: 'knopfreihe' }, button({ label: t('Suggest a new one'), icon: 'refresh-cw', small: true, onClick: () => { password.value = suggestPassword(); password.setError(null); } })));
  const at = config.times;
  const range = timeRangeField({ label: t('Daily hours'), allDay: false, value: at.kind === 'daily' ? { from: clock(at.from), to: clock(at.to) } : { from: '17:00', to: '21:00' } });
  const show = () => { range.hidden = times.value !== 'daily'; };
  const times = choiceField({
    label: t('When is the hotspot on?'), layout: 'liste', value: at.kind, onChange: () => show(), hint: t('Plugging in the frame always turns it on for 30 minutes.'),
    options: [
      { value: 'daily', label: t('Every day at a set time'), text: t('For example in the evening') },
      { value: 'after_power', label: t('Only after plugging in'), text: t('Uses the least power') },
      { value: 'always', label: t('Always'), text: t('Uses the most power') },
    ],
  });
  show();
  return {
    list: [name, password, times, range],
    check: () => [nameProblem(name.value) && [name, nameProblem(name.value)], passwordProblem(password.value) && [password, passwordProblem(password.value)], times.value === 'daily' && range.problem() && [range, range.problem()]],
    get value() { return { ssid: name.value, password: password.value, times: times.value === 'daily' ? { kind: 'daily', from: minutes(range.value.from), to: minutes(range.value.to) } : { kind: times.value } }; },
  };
}

const timesText = (times) => (times.kind === 'daily' ? t('The hotspot is on every day from {from} to {to}.', { from: clock(times.from), to: clock(times.to) }) : times.kind === 'always' ? t('The hotspot is now always on.') : t('The hotspot is on for 30 minutes each time you plug in the frame.'));
const brief = (times) => (times.kind === 'daily' ? timesText(times) : times.kind === 'always' ? t('Always') : t('Only after plugging in'));
const LEAVES = t('Your phone loses the connection. Then scan the code on the display and sign in within 10 minutes, otherwise the current setting returns.');

/** Umstellen mit klarer Ansage vorher und Anleitung danach. */
function change(value, away) {
  confirmDialog({
    title: t('Switch to the hotspot?'),
    text: LEAVES,
    confirm: t('Switch now'), busy: t('One moment'),
    onConfirm: () => apply(value, away),
  });
}
async function apply(value, away) {
  await api.post(PATH, value);
  away({ title: t('Continue with the new hotspot'), text: t('Scan the code on the display. Then open {ADDRESS} and sign in with the frame’s password within 10 minutes.', { ADDRESS }) });
}

/** Erstes Umstellen: Name, Passwort und Zeiten sind vorgeschlagen und stehen eingeklappt dabei. f bleibt über das Schließen hinaus. */
function firstChange(f, away) {
  const own = disclosure({ title: t('Change name, password and times'), summary: brief(f.value.times), children: h('div', { class: 'felder' }, f.list) });
  own.addEventListener('change', () => { own.querySelector('summary small').textContent = brief(f.value.times); });
  const dialog = openDialog({
    title: t('Switch to the hotspot?'), text: LEAVES,
    body: form({
      fields: [own], submit: t('Switch now'), busy: t('One moment'), footer: button({ label: t('Cancel'), onClick: () => dialog.close() }),
      check: () => {
        for (const field of f.list) field.setError?.(null);
        const wrong = f.check();
        if (wrong.some(Boolean)) own.open = true;
        return wrong;
      },
      onSubmit: async () => { const { value } = f; await apply(value, away); dialog.close(); },
    }),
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
    state.own && state.home_failed && notice({ kind: 'warning', title: t('Your Wi-Fi could not be reached'), text: t('Try again under “Back to Wi-Fi” or choose a different one.') }));
  trial();
  if (state.trial_s != null) {
    const timer = setInterval(() => { if (!document.hidden) api.get(PATH, { signal }).then((s) => { state = s; trial(); if (s.trial_s == null) clearInterval(timer); }, () => {}); }, 15000);
    signal.addEventListener('abort', () => clearInterval(timer));
  }
  const done = h('div', { class: 'stapel' });
  const say = (title, text) => fill(done, notice({ kind: 'success', title, text }));

  let first; // Daneben getippt und neu geöffnet: Getipptes und der Vorschlag stehen noch da.
  if (!state.own) {
    // Ohne eigenen Betrieb steht hier das Passwort des Einrichtungs-Hotspots: lieber ein frischer Vorschlag.
    return h('div', { class: 'stapel' }, top, disclosure({
      title: t('Use without internet'), summary: t('Only through the frame’s own hotspot'),
      children: [
        h('p', null, t('Without internet there is no weather, calendar, updates or access away from home.')),
        h('div', { class: 'knopfreihe' }, button({ label: t('Switch to hotspot'), kind: 'main', onClick: () => firstChange(first ||= fields({ ssid: state.config.ssid || 'Paper Pictures', password: suggestPassword(), times: { kind: 'daily', from: 1020, to: 1260 } }), away) })),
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
      say(t('Times saved'), timesText(next.times));
    },
  });
  const show = button({ label: t('Show on the display'), icon: 'monitor', busy: t('One moment'), onClick: async () => { await api.post(`${PATH}/show`); say(t('Coming up on the display'), t('Anyone standing in front of it can read the password.')); } });
  const home = () => confirmDialog({
    title: t('Connect to your home Wi-Fi again?'),
    text: t('Then connect your phone to your own Wi-Fi as well. If the frame does not find it, its hotspot opens again.'),
    confirm: t('Connect to Wi-Fi'), busy: t('One moment'),
    onConfirm: async () => { await api.post(`${PATH}/leave`); away({ title: t('Continue at the frame'), text: t('In one or two minutes the display shows the frame’s new address.') }); },
  });
  const other = () => confirmDialog({
    title: t('Choose a Wi-Fi network?'),
    text: t('Your phone loses the connection. The display shows you what to do next.'),
    confirm: t('Choose Wi-Fi'), busy: t('One moment'),
    onConfirm: async () => { await api.post('/api/device/wifi/change'); away({ title: t('Continue at the frame'), text: t('In about a minute the display shows a QR code. Scan it and choose your Wi-Fi.') }); },
  });
  return section({ title: t('Wi-Fi and hotspot'), text: t('The frame runs without internet, only through its own hotspot.'), children: h('div', { class: 'stapel' }, top,
    card(access(state.config), h('div', { class: 'knopfreihe' }, show, button({ label: t('Print access card'), icon: 'qr-code', onClick: () => openAccessCard(state.config) })), done,
      h('p', { class: 'feld__hinweis' }, t('Forgot the password? {plugTrick} The display then shows it.', { plugTrick }))),
    disclosure({ title: t('Change name, password and times'), children: edit }),
    disclosure({ title: t('Back to Wi-Fi'), summary: t('So that weather, calendars and updates work again'), children: h('div', { class: 'knopfreihe' },
      state.home_known && button({ label: t('Connect to your home Wi-Fi'), icon: 'wifi', onClick: home }),
      button({ label: state.home_known ? t('Choose a different Wi-Fi') : t('Choose Wi-Fi'), kind: state.home_known ? 'quiet' : 'plain', icon: 'wifi', onClick: other })) })) });
}
