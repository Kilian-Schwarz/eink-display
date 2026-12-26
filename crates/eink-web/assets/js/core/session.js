// Anmelden, auch mitten in der Arbeit: Läuft die Sitzung ab, erscheint ein Dialog über der Ansicht.
// Danach läuft die unterbrochene Anfrage weiter, nichts geht verloren.
import { api, ApiError, onSessionExpired } from './api.js';
import { h } from './dom.js';
import { passwordField, form } from './fields.js';
import { openDialog } from './ui.js';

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
