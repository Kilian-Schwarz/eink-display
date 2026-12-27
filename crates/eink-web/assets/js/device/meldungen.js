// Startseite zu Hause: was gerade eine Antwort braucht oder nicht läuft, dazu die Zeile „Von unterwegs“.
// Fragt beim Öffnen und beim Zurückkommen einmal. Im Takt nur, solange ein Einrichtungslink offen ist oder verbunden wird.
import { h, fill, icon } from '../core/dom.js';
import { api, isAway } from '../core/api.js';
import { switchField } from '../core/fields.js';
import { isOffline } from '../core/offline.js';
import { date, dayTime, shorten } from '../core/format.js';
import { button, card, notice } from '../core/ui.js';
import { loadFrames } from './frames.js';
import { answerTo, KEEP, questionParts } from './zentrale.js';

const LONG = 3600000; // kürzere Aussetzer behebt der Rahmen selbst
const BUSY = ['downloading', 'verifying', 'installing', 'restarting'];
const name = (text) => `„${shorten(text, 40)}“`;

/** Lage der Verbindung: neu, aus, verbindet, verbunden oder getrennt; null, wenn es sie hier nicht gibt. */
export function awayState(s) {
  if (!s) return null;
  if (!s.personen.length) return s.link || s.frage ? 'verbindet' : 'neu';
  if (!s.an) return 'aus';
  if (s.zustand === 'connected') return 'verbunden';
  return s.zustand === 'connecting' || s.zustand === 'vorraum' ? 'verbindet' : 'getrennt';
}
const WORD = { neu: 'aus', aus: 'aus', verbindet: 'wird verbunden', verbunden: 'verbunden', getrennt: 'getrennt' };

/** Was zu melden ist, Wichtiges zuerst: [{ id, kind, title, text, label, href, once }]. once: wegklickbar, bis sich der Wert ändert. */
export function reports({ zentrale: z, update: u, frames: f }, now = Date.now()) {
  const list = [];
  const add = (id, kind, title, text, label, href, once) => list.push({ id, kind, title, text, label, href, once });
  if (awayState(z) === 'getrennt') {
    const wait = z.zustand === 'waiting';
    add('unterwegs', wait ? 'info' : 'warning', 'Von unterwegs gerade nicht erreichbar', `${z.text}${wait ? ' Der Rahmen versucht es von selbst wieder.' : ''}`.trim(), 'Ansehen', '#geraet/zentrale');
  }
  for (const x of z?.personen || []) if (x.neu) add(`neu-${x.person}`, 'info', `${name(x.name)} hat jetzt Zugang von unterwegs`, 'Kam über eine Einladung dazu. Sieh nach, ob du die Person kennst.', 'Ansehen', '#geraet/zentrale');
  const p = f?.pairing;
  if (p && p.step !== 'joining') add('verbinden', 'info', 'Das Verbinden der Rahmen ist noch nicht fertig', '', 'Weitermachen', '#geraet/rahmen');
  for (const { card: c, state, last_ok: last } of f?.peers || []) {
    if (state === 'unreachable' && !(now - Date.parse(last) < LONG)) add(c.id, 'warning', `${name(c.name)} ist nicht erreichbar`, `${last ? `Zuletzt verbunden ${dayTime(last)}.` : 'Es gab noch keine Verbindung.'} Prüfe dort Strom und WLAN.`, 'Ansehen', '#geraet/rahmen');
    if (state === 'unknown') add(c.id, 'warning', `${name(c.name)} kennt diesen Rahmen nicht mehr`, 'Die beiden gleichen sich nicht mehr ab.', 'Ansehen', '#geraet/rahmen');
  }
  if (f?.lost?.length) add('streit', 'info', 'Zugleich an zwei Rahmen geändert', 'Sieh nach, welche Fassung gelten soll.', 'Ansehen', '#geraet/rahmen');
  if (u?.enabled) {
    if (BUSY.includes(u.state)) add('update', 'info', 'Ein Update läuft gerade', 'Lass den Stecker drin.', 'Ansehen', '#geraet/update');
    else if (u.state === 'failed') add('update', 'warning', 'Das Update hat nicht geklappt', `Der Rahmen läuft mit Version ${u.current} weiter.`, 'Ansehen', '#geraet/update');
    // Vor Mitternacht zählt die Nacht zum nächsten Tag, wie unter „Updates“.
    else if (u.available) add('update', 'info', `Version ${u.available} ist da`, u.next_try ? `Sie wird in der Nacht zum ${date(new Date(Date.parse(u.next_try) + LONG * 12))} von selbst eingespielt.` : 'Du kannst sie jetzt einspielen.', 'Zum Update', '#geraet/update', u.available);
  }
  return list;
}

const store = (id) => `eink-gelesen-${id}`;
const read = (id) => { try { return localStorage.getItem(store(id)); } catch { return null; } };
const gone = (id, value) => () => { try { localStorage.setItem(store(id), value); } catch { /* dann eben beim nächsten Mal wieder */ } };

/** top: Anfragen und Meldungen, line: Zustandszeile, tip: Hinweis, solange „Von unterwegs“ nie eingerichtet war. changed() läuft, wenn sich line oder tip ändert. */
export async function watch({ signal, top, line, tip, changed = () => {} }) {
  if (await isAway() || signal.aborted) return;
  const asks = h('div', { class: 'stapel' });
  const rest = h('div', { class: 'stapel' });
  const keep = switchField({ ...KEEP, value: false });
  let asking = null;
  let shown = '';
  let timer;
  let turn = 0;
  const optional = (path) => api.get(path, { signal }).catch(() => null);

  function question(z) {
    const f = z.frage;
    if ((f?.nr ?? null) === asking) return;
    // Eine abgelaufene Anfrage verschwindet, die Antwort auf eine beantwortete bleibt stehen.
    asking = f?.nr ?? null;
    keep.value = false;
    fill(asks, f && card(h('h2', null, 'Jemand wartet auf deine Antwort'), questionParts(z, keep, async (nr, ja) => {
      turn++;
      const next = await answerTo(nr, ja, keep.value, signal).catch((error) => { if (error.code === 'vorbei') return null; look(); throw error; });
      asking = null;
      fill(asks, notice(!next ? { kind: 'info', text: 'Diese Anfrage gibt es nicht mehr. Es wurde nichts erlaubt.' } : ja ? { kind: 'success', text: `${f.name} kann den Rahmen jetzt von unterwegs nutzen.` } : { kind: 'info', text: `Abgelehnt. ${f.name} hat keinen Zugang bekommen.` }));
      asks.firstChild.tabIndex = -1;
      asks.firstChild.focus({ preventScroll: true }); // die Knöpfe sind weg
      await look();
    })));
    top.hidden = !asks.firstChild && !rest.firstChild;
  }

  function draw({ zentrale: z, ...more }) {
    if (z) question(z);
    const list = reports({ zentrale: z, ...more }).filter((x) => !x.once || read(x.id) !== x.once);
    const state = awayState(z);
    const fresh = state === 'neu' && !read('unterwegs');
    const mark = JSON.stringify([list, state, fresh]);
    if (mark === shown) return;
    shown = mark;
    fill(rest, list.map((x) => notice({ kind: x.kind, title: x.title, text: x.text, actions: button({ label: x.label, small: true, href: x.href }), onClose: x.once && gone(x.id, x.once) })));
    top.hidden = !asks.firstChild && !rest.firstChild;
    const row = state && h('a', { class: `fernzeile fernzeile--${state}`, href: '#geraet/zentrale' }, h('span', null, 'Von unterwegs: ', h('strong', null, WORD[state])), icon('chevron-right', { size: 18 }));
    fill(line, !fresh && row);
    fill(tip, fresh && notice({
      title: 'Den Rahmen auch unterwegs nutzen', text: 'Fotos schicken und nachsehen, was er zeigt, ohne zu Hause zu sein.',
      actions: button({ label: 'Einrichten', small: true, href: '#geraet/zentrale' }), onClose: () => { gone('unterwegs', '1')(); fill(line, row); fill(tip); changed(); },
    }));
    changed();
  }

  async function look() {
    clearTimeout(timer);
    const mine = ++turn;
    const online = !isOffline(); // mit eigenem Hotspot gibt es beides nicht
    const [zentrale, update, frames] = await Promise.all([online && optional('/api/zentrale'), online && optional('/api/device/update'), loadFrames(signal).catch(() => null)]);
    if (signal.aborted || mine !== turn) return;
    draw({ zentrale, update, frames });
    follow(zentrale);
  }
  /** Nur solange jemand gerade verbindet; der Link läuft von selbst ab. */
  function follow(z) {
    clearTimeout(timer);
    if (!z || document.hidden || !(z.frage || z.link || (z.an && z.zustand === 'connecting'))) return;
    timer = setTimeout(look, 3000);
  }
  fill(top, asks, rest);
  top.hidden = true;
  signal.addEventListener('abort', () => clearTimeout(timer));
  document.addEventListener('visibilitychange', () => { clearTimeout(timer); if (!document.hidden) look(); }, { signal });
  await look();
}
