// Andere Rahmen im Heimnetz, zum Öffnen. Der Rahmen antwortet sofort mit dem, was er schon weiß,
// und sucht nebenher; darum wird ein paar Mal nachgefragt. Nichts gefunden oder ein Fehler: Es erscheint nichts.
import { api } from './api.js';
import { h, fill } from './dom.js';
import { button, row, section } from './ui.js';
import { t } from './sprache.js';

const AGAIN = 3000;
const TRIES = 5;
/** Nur eine Adresse aus Zahlen und nur http, was auch immer in der Antwort steht. */
const PLAIN = /^http:\/\/\d{1,3}(\.\d{1,3}){3}(:\d{1,5})?$/;

export function nearbyRows(frames) {
  const list = (Array.isArray(frames) ? frames : []).filter((f) => typeof f?.name === 'string' && PLAIN.test(f.url));
  // Heißen zwei gleich, hilft nur die Adresse.
  const twice = (name) => list.filter((f) => f.name === name).length > 1;
  return list.map((f) => {
    const open = button({ label: t('Open'), href: f.url, small: true });
    open.setAttribute('aria-label', t('Open “{name}”', { name: f.name }));
    return row({ title: f.name, text: twice(f.name) && f.url.slice(7), end: open });
  });
}

/** show(rows) wird nur gerufen, wenn sich die Liste ändert. */
export async function watchNearby(show, signal) {
  let last = '';
  for (let i = 0; i < TRIES && !signal?.aborted; i += 1) {
    if (i) await new Promise((r) => { setTimeout(r, AGAIN); });
    let now;
    try { now = await api.get('/api/neighbours', { signal, session: false }); } catch { return; }
    const seen = JSON.stringify(now.frames);
    // Während der Suche nichts wegnehmen, was gerade noch dastand.
    if (seen !== last && (now.frames?.length || !now.searching)) { last = seen; show(nearbyRows(now.frames)); }
    if (!now.searching) return;
  }
}

/** Die Liste mit Überschrift, unsichtbar, solange niemand gefunden ist. small: unter dem Anmelden. here: Name dieses Rahmens. */
export function nearbyBox({ small, here, signal } = {}) {
  const list = h('div', { class: small ? 'zeilenliste' : 'karte zeilenliste' });
  const box = section({ title: t('Other frames in your network'), text: here && t('You are on “{name}”.', { name: here }), children: list });
  if (small) box.classList.add('nachbarn');
  box.hidden = true;
  watchNearby((rows) => { fill(list, rows); box.hidden = !rows.length; }, signal);
  return box;
}
