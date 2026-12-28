// Anmelden, auch mitten in der Arbeit: Läuft die Sitzung ab, erscheint ein Dialog über der Ansicht.
// Danach läuft die unterbrochene Anfrage weiter, nichts geht verloren.
import { api, ApiError, onSessionExpired } from './api.js';
import { h } from './dom.js';
import { passwordField, textField, form } from './fields.js';
import { disclosure, openDialog } from './ui.js';
import { t } from './sprache.js';

export function loginForm(onDone) {
  const password = passwordField({ label: t('Password') });
  return form({
    fields: [password], submit: t('Sign in'), busy: t('One moment'),
    check: () => [!password.value && [password, t('Please enter the password.')]],
    onSubmit: async () => {
      try { await api.post('/api/auth/login', { password: password.value }, { session: false }); } catch (error) {
        if (error.kind !== 'session') throw error; // 401 heißt hier: Passwort falsch
        password.setError(t('That password is not right. Check upper and lower case.'));
        password.input.select();
        return;
      }
      onDone();
    },
  });
}

export function setupForm(onDone) {
  const password = passwordField({ label: t('New password'), hint: t('At least 8 characters'), autocomplete: 'new-password' });
  return form({
    fields: [password], submit: t('Set password'), busy: t('Setting password'),
    check: () => [password.value.length < 8 && [password, t('The password needs at least 8 characters.')]],
    onSubmit: async () => {
      await api.post('/api/auth/setup', { password: password.value }, { session: false });
      await api.post('/api/auth/login', { password: password.value }, { session: false });
      onDone();
    },
  });
}

/** Neues Passwort mit dem Code vom Display. Geht nur über den Hotspot des Rahmens. */
function resetForm(onDone) {
  const code = textField({ label: t('Code on the display'), inputmode: 'numeric', hint: t('Six digits') });
  code.input.setAttribute('autocomplete', 'one-time-code');
  const password = passwordField({ label: t('New password'), hint: t('At least 8 characters'), autocomplete: 'new-password' });
  return form({
    fields: [code, password], submit: t('Save new password'), busy: t('Saving'),
    check: () => [!/^\d{6}$/.test(code.value.replace(/\s/g, '')) && [code, t('The code has six digits.')], password.value.length < 8 && [password, t('The password needs at least 8 characters.')]],
    onSubmit: async () => { await api.post('/api/auth/reset', { code: code.value, password: password.value }, { session: false }); onDone(); },
  });
}

/** Der Weg ohne WLAN. Zeiten: gemessen am Zero W, siehe SETTLED in eink-device/src/service.rs. */
export const plugTrick = t('Unplug the frame, plug it back in and wait 2 minutes. Do this three times in a row.');

/** „Passwort vergessen?“: zwei verschiedene Passwörter, zwei Wege. hotspot: Diese Seite läuft über den Hotspot. */
export function forgotten({ hotspot, onDone }) {
  const el = disclosure({ title: t('Forgot your password?'), children: h('div', { class: 'stapel' },
    h('p', null, t('{plugTrick} The display then shows everything you need for 15 minutes. Your photos and pages stay.', { plugTrick })),
    h('h2', null, t('Wi-Fi password of the hotspot')),
    h('p', null, t('The display shows it, with a QR code to connect.')),
    h('h2', null, t('Password for signing in')),
    hotspot
      ? [h('p', null, t('The display shows a code. Enter it here and choose a new password. All other devices then have to sign in again.')), resetForm(onDone)]
      : h('p', null, t('Connect your phone to the Wi-Fi shown on the display and open http://10.42.0.1/login in the browser. Enter the code from the display there under “Forgot your password?”.'))) });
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
      title: t('Please sign in again'),
      body: (d) => h('div', { class: 'stapel' }, h('p', null, t('You have been away for a while. After this you carry on where you left off.')), loginForm(() => d.close(true))),
    });
    return (await dialog.result) === true;
  });
}
