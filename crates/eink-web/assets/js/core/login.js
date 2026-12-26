import { h } from './dom.js';
import { api } from './api.js';
import { load } from './ui.js';
import { forgotten, loginForm, setupForm } from './session.js';

// Die Zieladresse (#fotos …) bleibt beim Umleiten auf /login erhalten.
const enter = () => location.replace(`/designer${location.hash === '#vergessen' ? '' : location.hash}`);
const area = document.getElementById('formular');

load(area, (signal) => api.get('/api/auth/status', { signal, session: false }), {
  render: (status) => {
    if (status.authenticated) { enter(); return h('p', null, 'Du bist schon angemeldet.'); }
    if (status.password_set) return h('div', { class: 'stapel' }, h('p', null, 'Melde dich an, um den Rahmen einzustellen.'), loginForm(enter), forgotten({ hotspot: status.hotspot, onDone: enter }));
    return h('div', { class: 'stapel' }, h('p', null, 'Lege ein Passwort fest. Damit kann nur deine Familie den Rahmen ändern.'), setupForm(enter));
  },
}).then(() => area.querySelector('input')?.focus());
