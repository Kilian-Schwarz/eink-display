// Startseite zu Hause: was gerade eine Antwort braucht oder nicht läuft, dazu die Zeile „Von unterwegs“.
// Fragt beim Öffnen und beim Zurückkommen einmal. Im Takt nur, solange ein Einrichtungslink offen ist oder verbunden wird.
import { t, tx } from '../core/sprache.js';
import { h, fill, icon } from '../core/dom.js';
import { api, isAway } from '../core/api.js';
import { isOffline } from '../core/offline.js';
import { date, dayTime, shorten } from '../core/format.js';
import { button, notice } from '../core/ui.js';
import { loadFrames } from './frames.js';
import { setUpNext } from './zentrale.js';

const LONG = 3600000; // kürzere Aussetzer behebt der Rahmen selbst
const BUSY = ['downloading', 'verifying', 'installing', 'restarting'];
const name = (text) => t('“{name}”', { name: shorten(text, 40) });

/** Lage der Verbindung: neu, aus, verbindet, verbunden oder getrennt; null, wenn es sie hier nicht gibt. */
export function awayState(s) {
  if (!s) return null;
  if (!s.personen.length) return s.link ? 'verbindet' : 'neu';
  if (!s.an) return 'aus';
  if (s.zustand === 'connected') return 'verbunden';
  return s.zustand === 'connecting' || s.zustand === 'vorraum' ? 'verbindet' : 'getrennt';
}
const WORD = { neu: t('off'), aus: t('off'), verbindet: t('connecting'), verbunden: t('connected'), getrennt: t('disconnected') };

/** Was zu melden ist, Wichtiges zuerst: [{ id, kind, title, text, label, href, once }]. once: wegklickbar, bis sich der Wert ändert. */
export function reports({ zentrale: z, update: u, frames: f }, now = Date.now()) {
  const list = [];
  const add = (id, kind, title, text, label, href, once) => list.push({ id, kind, title, text, label, href, once });
  if (awayState(z) === 'getrennt') {
    const wait = z.zustand === 'waiting';
    add('unterwegs', wait ? 'info' : 'warning', t('Not reachable away from home right now'), [z.text, wait && t('The frame will try again by itself.')].filter(Boolean).join(' '), t('View|verb'), '#geraet/zentrale');
  }
  for (const x of z?.personen || []) if (x.neu) add(`neu-${x.person}`, 'info', t('{name} now has access away from home', { name: name(x.name) }), x.per_link ? t('Connected with the link from this frame.') : t('Joined through an invitation. Check whether you know this person.'), t('View|verb'), '#geraet/zentrale');
  const p = f?.pairing;
  if (p && p.step !== 'joining') add('verbinden', 'info', t('Connecting the frames is not finished yet'), '', t('Continue'), '#geraet/rahmen');
  for (const { card: c, state, last_ok: last } of f?.peers || []) {
    if (state === 'unreachable' && !(now - Date.parse(last) < LONG)) add(c.id, 'warning', t('{name} is not reachable', { name: name(c.name) }), last ? t('Last connected {time}. Check its power and Wi-Fi.', { time: dayTime(last) }) : t('It has never connected so far. Check its power and Wi-Fi.'), t('View|verb'), '#geraet/rahmen');
    if (state === 'unknown') add(c.id, 'warning', t('{name} no longer knows this frame', { name: name(c.name) }), t('The two no longer stay in sync.'), t('View|verb'), '#geraet/rahmen');
  }
  if (f?.lost?.length) add('streit', 'info', t('Changed on two frames at the same time'), t('Choose which version should apply.'), t('View|verb'), '#geraet/rahmen');
  if (u?.enabled) {
    if (BUSY.includes(u.state)) add('update', 'info', t('An update is running'), t('Keep the frame plugged in.'), t('View|verb'), '#geraet/update');
    else if (u.state === 'failed') add('update', 'warning', t('The update did not work'), t('The frame keeps running with version {current}.', { current: u.current }), t('View|verb'), '#geraet/update');
    // Vor Mitternacht zählt die Nacht zum nächsten Tag, wie unter „Updates“.
    else if (u.available) add('update', 'info', t('Version {available} is here', { available: u.available }), u.next_try ? t('It will install by itself during the night before {date}.', { date: date(new Date(Date.parse(u.next_try) + LONG * 12)) }) : t('You can install it now.'), t('Go to update'), '#geraet/update', u.available);
  }
  return list;
}

const store = (id) => `eink-gelesen-${id}`;
const read = (id) => { try { return localStorage.getItem(store(id)); } catch { return null; } };
const gone = (id, value) => () => { try { localStorage.setItem(store(id), value); } catch { /* dann eben beim nächsten Mal wieder */ } };

/** top: Meldungen, line: Zustandszeile, tip: Hinweis, solange „Von unterwegs“ nie eingerichtet war. changed() läuft, wenn sich line oder tip ändert. calm(name, fn) wartet, solange ein Finger auf der Seite liegt. */
export async function watch({ signal, top, line, tip, changed = () => {}, calm = (_, fn) => fn() }) {
  if (await isAway() || signal.aborted) return;
  const rest = h('div', { class: 'stapel' });
  let shown = '';
  let timer;
  let turn = 0;
  const optional = (path) => api.get(path, { signal }).catch(() => null);

  function draw({ zentrale: z, ...more }) {
    const list = reports({ zentrale: z, ...more }).filter((x) => !x.once || read(x.id) !== x.once);
    const state = awayState(z);
    const fresh = state === 'neu' && !read('unterwegs');
    const mark = JSON.stringify([list, state, fresh]);
    if (mark === shown) return;
    shown = mark;
    fill(rest, list.map((x) => notice({ kind: x.kind, title: x.title, text: x.text, actions: button({ label: x.label, small: true, href: x.href }), onClose: x.once && gone(x.id, x.once) })));
    top.hidden = !rest.firstChild;
    const row = state && h('a', { class: `fernzeile fernzeile--${state}`, href: '#geraet/zentrale' }, h('span', null, tx('Away from home: {state}', { state: h('strong', null, WORD[state]) })), icon('chevron-right', { size: 18 }));
    fill(line, !fresh && row);
    fill(tip, fresh && notice({
      title: t('Use the frame away from home too'), text: t('Send photos and see what it shows without being at home.'),
      actions: button({ label: t('Set up'), small: true, href: '#geraet/zentrale', onClick: setUpNext }), onClose: () => { gone('unterwegs', '1')(); fill(line, row); fill(tip); changed(); },
    }));
    changed();
  }

  async function look() {
    clearTimeout(timer);
    const mine = ++turn;
    const online = !isOffline(); // mit eigenem Hotspot gibt es beides nicht
    const [zentrale, update, frames] = await Promise.all([online && optional('/api/zentrale'), online && optional('/api/device/update'), loadFrames(signal).catch(() => null)]);
    if (signal.aborted || mine !== turn) return;
    calm('meldungen', () => draw({ zentrale, update, frames }));
    follow(zentrale);
  }
  /** Nur solange jemand gerade verbindet; der Link läuft von selbst ab. */
  function follow(z) {
    clearTimeout(timer);
    if (!z || document.hidden || !(z.link || (z.an && z.zustand === 'connecting'))) return;
    timer = setTimeout(look, 3000);
  }
  fill(top, rest);
  top.hidden = true;
  signal.addEventListener('abort', () => clearTimeout(timer));
  document.addEventListener('visibilitychange', () => { clearTimeout(timer); if (!document.hidden) look(); }, { signal });
  await look();
}
