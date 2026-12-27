// Passwort und Home Assistant.
import { h, fill } from '../core/dom.js';
import { api, ApiError } from '../core/api.js';
import { form, passwordField, textField } from '../core/fields.js';
import { setupForm } from '../core/session.js';
import { button, card, confirmDialog, notice, section } from '../core/ui.js';

/** first: Es gibt noch keins. Dann fragt der Abschnitt nicht nach dem alten und ruft first() nach dem Festlegen. */
export function passwordSection(first) {
  if (first) {
    const box = h('div', { class: 'stapel' });
    fill(box, setupForm(() => { first(); fill(box, notice({ kind: 'success', title: 'Passwort festgelegt', text: 'Ab jetzt melden sich alle damit an.', actions: button({ label: 'Weiter zu „Von unterwegs nutzen“', small: true, href: '#geraet/zentrale' }) })); }));
    return section({ title: 'Passwort', text: 'Noch keins festgelegt. Damit melden sich alle an, die den Rahmen einstellen dürfen.', children: card(box) });
  }
  const old = passwordField({ label: 'Jetziges Passwort' });
  const next = passwordField({ label: 'Neues Passwort', hint: 'Mindestens 8 Zeichen', autocomplete: 'new-password' });
  const done = h('div', { class: 'stapel' });
  const body = form({
    fields: [old, next], submit: 'Passwort ändern', busy: 'Wird geändert',
    check: () => [!old.value && [old, 'Bitte gib das jetzige Passwort ein.'], next.value.length < 8 && [next, 'Das neue Passwort braucht mindestens 8 Zeichen.']],
    onSubmit: async () => {
      fill(done);
      try {
        // 401 heißt hier meist "altes Passwort falsch"; darum keine Anmeldung im Dialog.
        await api.post('/api/auth/password', { old: old.value, new: next.value }, { session: false });
      } catch (error) {
        if (error.kind !== 'session') throw error;
        if (!(await api.get('/api/auth/status', { session: false })).authenticated) throw error;
        old.setError('Das jetzige Passwort stimmt nicht. Prüfe Groß- und Kleinschreibung.');
        old.input.focus();
        return;
      }
      old.value = ''; next.value = '';
      fill(done, notice({ kind: 'success', title: 'Passwort geändert', text: 'Andere Geräte müssen sich neu anmelden.' }));
    },
  });
  return section({ title: 'Passwort', text: 'Damit melden sich alle an, die den Rahmen einstellen dürfen.', children: card(body, done) });
}

export function hassForm(config, sources) {
  let current = config;
  const url = textField({ label: 'Adresse von Home Assistant', type: 'url', inputmode: 'url', hint: 'Beginnt mit http:// oder https://, zum Beispiel http://homeassistant.local:8123', value: config.base_url });
  const token = passwordField({ label: 'Zugangsschlüssel', autocomplete: 'off', hint: 'In Home Assistant: dein Profil, Sicherheit, „Langlebige Zugriffstoken“.' });
  const done = h('div', { class: 'stapel' });
  const stored = h('p', { class: 'feld__hinweis' });
  const note = () => { stored.textContent = current.token_set ? 'Ein Schlüssel ist gespeichert. Lass das Feld leer, um ihn zu behalten.' : ''; };
  note();
  token.append(stored);
  const failing = sources.find((s) => /home assistant/i.test(s.key_label) && s.failing_since);
  const body = form({
    fields: [url, token], submit: 'Home Assistant verbinden', busy: 'Wird gespeichert',
    check: () => [!/^https?:\/\/[^\s/]+/.test(url.value.trim()) && [url, 'Die Adresse beginnt mit http:// oder https://.'],
      !token.value && !(current.token_set && url.value.trim() === current.base_url) && [token, 'Bitte füge den Zugangsschlüssel ein.']],
    onSubmit: async () => {
      fill(done);
      current = await api.post('/api/hass/config', { base_url: url.value.trim(), token: token.value.trim() });
      if (!current) throw new ApiError('invalid', 'Der Rahmen hat nichts zurückgemeldet.');
      token.value = ''; note();
      fill(done, notice({ kind: 'success', title: 'Gespeichert', text: 'Beim nächsten Abruf holt der Rahmen die Werte. Klappt das nicht, steht es unter „Gerät“ ganz oben.' }));
      showCut();
    },
  });
  const cut = h('div', { class: 'knopfreihe' }, button({ label: 'Verbindung entfernen', kind: 'quiet', icon: 'trash-2', onClick: () => { confirmDialog({
    title: 'Home Assistant trennen?', text: 'Adresse und Schlüssel werden vom Rahmen gelöscht. Felder mit Werten aus Home Assistant bleiben auf deinen Seiten, zeigen aber nichts mehr.',
    confirm: 'Verbindung entfernen', danger: true,
    onConfirm: async () => {
      current = await api.post('/api/hass/config', { base_url: '', token: '' });
      url.value = ''; token.value = ''; note(); showCut();
      fill(done, notice({ kind: 'success', title: 'Getrennt', text: 'Adresse und Schlüssel sind gelöscht.' }));
    },
  }); } }));
  const showCut = () => { cut.hidden = !current.base_url; };
  showCut();
  return [failing && notice({ kind: 'warning', text: 'Home Assistant antwortet nicht. Selbst ausgestellte Zertifikate (https ohne gültiges Zertifikat) kann der Rahmen nicht prüfen. Nimm dann die http-Adresse im Heimnetz.' }), body, cut, done];
}
