// Passwort und Home Assistant.
import { t } from '../core/sprache.js';
import { h, fill } from '../core/dom.js';
import { api, ApiError } from '../core/api.js';
import { form, passwordField, textField } from '../core/fields.js';
import { setupForm } from '../core/session.js';
import { button, card, confirmDialog, notice, section } from '../core/ui.js';
import { setUpNext } from './zentrale.js';

/** first: Es gibt noch keins. Dann fragt der Abschnitt nicht nach dem alten und ruft first() nach dem Festlegen. */
export function passwordSection(first) {
  if (first) {
    const box = h('div', { class: 'stapel' });
    fill(box, setupForm(() => { first(); fill(box, notice({ kind: 'success', title: t('Password set'), text: t('From now on, everyone signs in with it.'), actions: button({ label: t('Continue to “Use away from home”'), small: true, href: '#geraet/zentrale', onClick: setUpNext }) })); }));
    return section({ title: t('Password'), text: t('Not set yet. Everyone who is allowed to change the frame signs in with it.'), children: card(box) });
  }
  const old = passwordField({ label: t('Current password') });
  const next = passwordField({ label: t('New password'), hint: t('At least 8 characters'), autocomplete: 'new-password' });
  const done = h('div', { class: 'stapel' });
  const body = form({
    fields: [old, next], submit: t('Change password'), busy: t('Changing'),
    check: () => [!old.value && [old, t('Please enter the current password.')], next.value.length < 8 && [next, t('The new password needs at least 8 characters.')]],
    onSubmit: async () => {
      fill(done);
      try {
        // 401 heißt hier meist "altes Passwort falsch"; darum keine Anmeldung im Dialog.
        await api.post('/api/auth/password', { old: old.value, new: next.value }, { session: false });
      } catch (error) {
        if (error.kind !== 'session') throw error;
        if (!(await api.get('/api/auth/status', { session: false })).authenticated) throw error;
        old.setError(t('The current password is not correct. Check upper and lower case.'));
        old.input.focus();
        return;
      }
      old.value = ''; next.value = '';
      fill(done, notice({ kind: 'success', title: t('Password changed'), text: t('Other devices need to sign in again.') }));
    },
  });
  return section({ title: t('Password'), text: t('Everyone who is allowed to change the frame signs in with it.'), children: card(body, done) });
}

export function hassForm(config, sources) {
  let current = config;
  const url = textField({ label: t('Home Assistant address'), type: 'url', inputmode: 'url', hint: t('Starts with http:// or https://, for example http://homeassistant.local:8123'), value: config.base_url });
  const token = passwordField({ label: t('Access key'), autocomplete: 'off', hint: t('In Home Assistant: your profile, Security, “Long-lived access tokens”.') });
  const done = h('div', { class: 'stapel' });
  const stored = h('p', { class: 'feld__hinweis' });
  const note = () => { stored.textContent = current.token_set ? t('A key is saved. Leave this field empty to keep it.') : ''; };
  note();
  token.append(stored);
  const failing = sources.find((s) => /home assistant/i.test(s.key_label) && s.failing_since);
  const body = form({
    fields: [url, token], submit: t('Connect Home Assistant'), busy: t('Saving'),
    check: () => [!/^https?:\/\/[^\s/]+/.test(url.value.trim()) && [url, t('The address starts with http:// or https://.')],
      !token.value && !(current.token_set && url.value.trim() === current.base_url) && [token, t('Please paste the access key.')]],
    onSubmit: async () => {
      fill(done);
      current = await api.post('/api/hass/config', { base_url: url.value.trim(), token: token.value.trim() });
      if (!current) throw new ApiError('invalid', t('The frame did not reply.'));
      token.value = ''; note();
      fill(done, notice({ kind: 'success', title: t('Saved'), text: t('The frame gets the values with the next update of its data. If that does not work, you will see it at the top of “Settings”.') }));
      showCut();
    },
  });
  const cut = h('div', { class: 'knopfreihe' }, button({ label: t('Remove connection'), kind: 'quiet', icon: 'trash-2', onClick: () => { confirmDialog({
    title: t('Disconnect Home Assistant?'), text: t('The address and key are deleted from the frame. Fields with values from Home Assistant stay on your pages but no longer show anything.'),
    confirm: t('Remove connection'), danger: true,
    onConfirm: async () => {
      current = await api.post('/api/hass/config', { base_url: '', token: '' });
      url.value = ''; token.value = ''; note(); showCut();
      fill(done, notice({ kind: 'success', title: t('Disconnected'), text: t('The address and key are deleted.') }));
    },
  }); } }));
  const showCut = () => { cut.hidden = !current.base_url; };
  showCut();
  return [failing && notice({ kind: 'warning', text: t('Home Assistant is not answering. The frame cannot check self-signed certificates (https without a valid certificate). In that case, use the http address in your home network.') }), body, cut, done];
}
