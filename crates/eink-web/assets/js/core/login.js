import { h } from './dom.js';
import { api } from './api.js';
import { load } from './ui.js';
import { forgotten, loginForm, resetForm, setupForm } from './session.js';
import { languageButton } from './sprachwahl.js';
import { nearbyBox } from './nearby.js';
import { watchKeyboard } from './tastatur.js';
import { t } from './sprache.js';

// Die Zieladresse (#fotos …) bleibt beim Umleiten auf /login erhalten.
const enter = () => location.replace(`/designer${location.hash === '#vergessen' ? '' : location.hash}`);
const area = document.getElementById('formular');
// QR-Code nach der Einrichtung: Sein Geheimnis meldet einmal an. Es bleibt nicht in der Adresse stehen.
const start = /^#start=([\w-]+)$/.exec(location.hash)?.[1];
if (start) history.replaceState(null, '', location.pathname);
const plain = location.search === '?plain';
const signIn = () => api.post('/api/auth/login', { start }, { session: false }).then(() => ({ authenticated: true, now: true }), () => api.get('/api/auth/status', { session: false }).then((s) => ({ ...s, late: true })));
let atHome = false;
watchKeyboard();

load(area, (signal) => (start ? signIn() : api.get('/api/auth/status', { signal, session: false })), {
  render: (status) => {
    // Bei mehreren Rahmen, etwa unter eink.local, muss klar sein, welcher das ist.
    if (status.name) { document.getElementById('titel').textContent = status.name; document.title = `${status.name} – ${document.title}`; }
    atHome = !status.hotspot;
    if (status.authenticated) { enter(); return h('p', null, status.now ? t('One moment') : t('You are already signed in.')); }
    // Dreimal eingesteckt: gleich das neue Passwort, sonst nichts.
    if (status.reset && !plain) return h('div', { class: 'stapel' }, h('h2', null, t('New password for the frame')), h('p', null, t('Enter the number from the display and make up a new password.')), resetForm(enter),
      h('p', null, h('a', { href: '/login?plain' }, t('Sign in with the old password'))), status.setup && h('p', null, h('a', { href: '/setup' }, t('Only change the Wi-Fi'))));
    if (status.password_set) return h('div', { class: 'stapel' }, h('p', null, status.late ? t('This code no longer works. Sign in with your frame password.') : t('Sign in to set up the frame.')), loginForm(enter), forgotten({ hotspot: status.hotspot, onDone: enter }));
    return h('div', { class: 'stapel' }, h('p', null, t('Choose a password. Then only your family can change the frame.')), setupForm(enter));
  },
}).then(() => area.after(languageButton(), ...(atHome ? [nearbyBox({ small: true })] : []))).then(() => area.querySelector('input')?.focus());
