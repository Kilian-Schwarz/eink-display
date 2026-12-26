// Anmelden, auch mitten in der Arbeit: Läuft die Sitzung ab, erscheint ein Dialog über der Ansicht.
// Danach läuft die unterbrochene Anfrage weiter, nichts geht verloren.
import { api, ApiError, onSessionExpired } from './api.js';
import { h } from './dom.js';
import { passwordField, textField, form } from './fields.js';
import { disclosure, openDialog } from './ui.js';

export function loginForm(onDone) {
  const password = passwordField({ label: 'Passwort' });
  return form({
    fields: [password], submit: 'Anmelden', busy: 'Einen Moment',
    check: () => [!password.value && [password, 'Bitte gib das Passwort ein.']],
    onSubmit: async () => {
      try { await api.post('/api/auth/login', { password: password.value }, { session: false }); } catch (error) {
        if (error.kind !== 'session') throw error; // 401 heißt hier: Passwort falsch
        password.setError('Das Passwort stimmt nicht. Prüfe Groß- und Kleinschreibung.');
        password.input.select();
        return;
      }
      onDone();
    },
  });
}

export function setupForm(onDone) {
  const password = passwordField({ label: 'Neues Passwort', hint: 'Mindestens 8 Zeichen', autocomplete: 'new-password' });
  return form({
    fields: [password], submit: 'Passwort festlegen', busy: 'Wird festgelegt',
    check: () => [password.value.length < 8 && [password, 'Das Passwort braucht mindestens 8 Zeichen.']],
    onSubmit: async () => {
      await api.post('/api/auth/setup', { password: password.value }, { session: false });
      await api.post('/api/auth/login', { password: password.value }, { session: false });
      onDone();
    },
  });
}

/** Neues Passwort mit dem Code vom Display. Geht nur über den Hotspot des Rahmens. */
function resetForm(onDone) {
  const code = textField({ label: 'Code vom Display', inputmode: 'numeric', hint: 'Sechs Ziffern' });
  code.input.setAttribute('autocomplete', 'one-time-code');
  const password = passwordField({ label: 'Neues Passwort', hint: 'Mindestens 8 Zeichen', autocomplete: 'new-password' });
  return form({
    fields: [code, password], submit: 'Neues Passwort speichern', busy: 'Wird gespeichert',
    check: () => [!/^\d{6}$/.test(code.value.replace(/\s/g, '')) && [code, 'Der Code hat sechs Ziffern.'], password.value.length < 8 && [password, 'Das Passwort braucht mindestens 8 Zeichen.']],
    onSubmit: async () => { await api.post('/api/auth/reset', { code: code.value, password: password.value }, { session: false }); onDone(); },
  });
}

/** Der Weg ohne WLAN. Zeiten: gemessen am Zero W, siehe SETTLED in eink-device/src/service.rs. */
export const plugTrick = 'Zieh den Stecker, steck ihn wieder ein und warte 2 Minuten. Mach das dreimal hintereinander.';

/** „Passwort vergessen?“: zwei verschiedene Passwörter, zwei Wege. hotspot: Diese Seite läuft über den Hotspot. */
export function forgotten({ hotspot, onDone }) {
  const el = disclosure({ title: 'Passwort vergessen?', children: h('div', { class: 'stapel' },
    h('p', null, `${plugTrick} Danach zeigt das Display 15 Minuten lang alles, was du brauchst. Deine Fotos und Seiten bleiben.`),
    h('h2', null, 'WLAN-Passwort des Hotspots'),
    h('p', null, 'Es steht dann auf dem Display, mit QR-Code zum Verbinden.'),
    h('h2', null, 'Passwort zum Anmelden'),
    hotspot
      ? [h('p', null, 'Auf dem Display steht ein Code. Gib ihn hier ein und wähle ein neues Passwort. Alle anderen Geräte müssen sich danach neu anmelden.'), resetForm(onDone)]
      : h('p', null, 'Verbinde dein Handy mit dem WLAN, das auf dem Display steht, und öffne http://10.42.0.1/login im Browser. Unter „Passwort vergessen?“ gibst du dort den Code vom Display ein.')) });
  if (location.hash === '#vergessen') el.open = true;
  return el;
}

/** Meldet ab und öffnet die Anmeldeseite. */
export async function logout() {
  await api.post('/api/auth/logout', undefined, { session: false }).catch((error) => { if (!(error instanceof ApiError) || error.kind !== 'session') throw error; });
  location.assign('/login');
}

export function watchSession() {
  onSessionExpired(async () => {
    const dialog = openDialog({
      title: 'Bitte melde dich wieder an',
      body: (d) => h('div', { class: 'stapel' }, h('p', null, 'Du warst länger nicht hier. Danach geht es an derselben Stelle weiter.'), loginForm(() => d.close(true))),
    });
    return (await dialog.result) === true;
  });
}
