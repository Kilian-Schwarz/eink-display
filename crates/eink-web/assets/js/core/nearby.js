// Andere Rahmen im Heimnetz, zum Öffnen. Der Rahmen antwortet sofort mit dem, was er schon weiß,
// und sucht nebenher; darum wird ein paar Mal nachgefragt. Nichts gefunden oder ein Fehler: Es erscheint nichts.
import { api } from './api.js';
import { h, fill } from './dom.js';
import { button, row, section } from './ui.js';
import { t } from './sprache.js';

/** So nennt sich ein Rahmen ohne eigenen Namen. */
const product = 'Paper Pictures';
const AGAIN = 3000;
const TRIES = 5;
/** Nur eine Adresse aus Zahlen und nur http, was auch immer in der Antwort steht. */
const PLAIN = /^http:\/\/\d{1,3}(\.\d{1,3}){3}(:\d{1,5})?$/;

const valid = (frames) => (Array.isArray(frames) ? frames : []).filter((f) => typeof f?.name === 'string' && PLAIN.test(f.url));
/** Heißen zwei gleich, hilft nur die Adresse. Sonst null. */
const addressOf = (list, f) => (list.some((x) => x !== f && x.name === f.name) ? f.url.replace(/^http:\/\//, '') : null);

export function nearbyRows(frames) {
  const list = valid(frames);
  return list.map((f) => {
    const open = button({ label: t('Open'), href: f.url, small: true });
    open.setAttribute('aria-label', t('Open “{name}”', { name: f.name }));
    return row({ title: f.name, text: addressOf(list, f), end: open });
  });
}

/** Dieser Rahmen (name; url: wohin, wenn man ihn wählt) und die anderen: [{ name, url, address }]. Seine Adresse ist die, unter der die Seite offen ist. */
export function withOwn(own, frames) {
  const list = [{ name: own.name || product, url: `http://${location.host}` }, ...valid(frames)];
  return list.map((f, i) => ({ name: f.name, url: i ? f.url : own.url, address: addressOf(list, f) }));
}

/** show(rows, frames) wird nur gerufen, wenn sich die Liste ändert. */
export async function watchNearby(show, signal) {
  let last = '';
  for (let i = 0; i < TRIES && !signal?.aborted; i += 1) {
    if (i) await new Promise((r) => { setTimeout(r, AGAIN); });
    let now;
    try { now = await api.get('/api/neighbours', { signal, session: false }); } catch { return; }
    const seen = JSON.stringify(now.frames);
    // Während der Suche nichts wegnehmen, was gerade noch dastand.
    if (seen !== last && (now.frames?.length || !now.searching)) { last = seen; show(nearbyRows(now.frames), valid(now.frames)); }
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
