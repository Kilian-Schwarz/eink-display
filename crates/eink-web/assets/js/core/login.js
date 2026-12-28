import { h } from './dom.js';
import { api } from './api.js';
import { load } from './ui.js';
import { forgotten, loginForm, setupForm } from './session.js';
import { languageButton } from './sprachwahl.js';
import { t } from './sprache.js';

// Die Zieladresse (#fotos …) bleibt beim Umleiten auf /login erhalten.
const enter = () => location.replace(`/designer${location.hash === '#vergessen' ? '' : location.hash}`);
const area = document.getElementById('formular');

load(area, (signal) => api.get('/api/auth/status', { signal, session: false }), {
  render: (status) => {
    if (status.authenticated) { enter(); return h('p', null, t('You are already signed in.')); }
    if (status.password_set) return h('div', { class: 'stapel' }, h('p', null, t('Sign in to set up the frame.')), loginForm(enter), forgotten({ hotspot: status.hotspot, onDone: enter }));
    return h('div', { class: 'stapel' }, h('p', null, t('Choose a password. Then only your family can change the frame.')), setupForm(enter));
  },
}).then(() => area.after(languageButton())).then(() => area.querySelector('input')?.focus());
