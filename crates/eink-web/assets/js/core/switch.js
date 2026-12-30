// Rahmenwechsel über dem Titel, zu Hause: erscheint nur, wenn es weitere Rahmen im Netz gibt. Aussehen wie im Portal (portal/rahmen.js).
import { api } from './api.js';
import { h, fill, icon } from './dom.js';
import { watchNearby, withOwn } from './nearby.js';
import { onStatus } from './status.js';
import { t } from './sprache.js';

/** Fragt nur beim Laden der Seite. Liefert das Ende der Suche. */
export function frameSwitch(place) {
  const name = h('span', { class: 'rahmenwahl__name' });
  const rows = h('ul');
  const list = h('nav', { class: 'menue rahmenwahl__liste', id: 'rahmenwahl', popover: 'auto', aria: { label: t('Switch frames') } }, rows);
  const trigger = h('button', { class: 'rahmenwahl rahmenwahl--knopf', type: 'button', popovertarget: 'rahmenwahl', aria: { expanded: 'false' } },
    icon('frame', { size: 20 }), name, icon('chevron-down', { size: 20 }), h('span', { class: 'nur-vorlesen' }, t(', switch frames')));
  const close = () => { if (list.matches(':popover-open')) list.hidePopover(); };
  let others = [];
  let drawn = '';
  let own;
  let net;
  const draw = () => {
    if (!others.length) { trigger.remove(); list.remove(); return; }
    const all = withOwn({ name: own, url: '#start' }, others);
    // Nur bei Änderungen neu, sonst verlöre die offene Liste bei jedem Zustand die Eingabemarke.
    if (drawn !== (drawn = JSON.stringify(all))) {
      name.textContent = all[0].name;
      fill(rows, all.map((f, i) => h('li', null, h('a', { class: 'menue__punkt', href: f.url, aria: { current: i ? null : 'true' }, on: { click: close } },
        h('span', { class: 'rahmenwahl__haken' }, !i && icon('check', { size: 20 })), h('span', null, f.name, f.address && h('small', null, f.address))))));
    }
    if (!trigger.isConnected) place.prepend(trigger, list);
  };
  // Derselbe Name wie in der Auswahl und auf den anderen Rahmen. Der aus dem Zustand ist der des Geräts im Netz.
  const ask = async () => {
    try { own = (await api.get('/api/auth/status', { session: false })).name; } catch { /* dann bleibt der bisherige */ }
    draw();
  };
  // Vor dem Öffnen, sonst steht die Liste ein Bild lang in der Ecke.
  list.addEventListener('beforetoggle', (event) => {
    if (event.newState !== 'open') return;
    const r = trigger.getBoundingClientRect();
    list.style.setProperty('--x', `${r.left}px`);
    list.style.setProperty('--y', `${r.bottom + 4}px`);
  });
  list.addEventListener('toggle', (event) => {
    const open = event.newState === 'open';
    trigger.setAttribute('aria-expanded', String(open));
    if (open) addEventListener('scroll', close, { once: true, passive: true }); else removeEventListener('scroll', close);
  });
  // Zurück im Browser holt die Seite samt offener Liste wieder hervor.
  addEventListener('pagehide', close);
  // Nach dem Umbenennen meldet der Zustand einen neuen Namen.
  onStatus((status) => { const before = net; net = status.net?.name; if (others.length && before && before !== net) ask(); });
  let named;
  return watchNearby((_, frames) => { others = frames; if (others.length) named ??= ask(); if (drawn || !others.length) draw(); });
}
