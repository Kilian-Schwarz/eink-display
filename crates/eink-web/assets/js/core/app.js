// Rahmen der Oberfläche: Menü, Kopfzeile, Bereiche laden, Störungsanzeige.
import { h, fill, icon, loadCss } from './dom.js';
import { ApiError, connection, frameReady, isAway, reach } from './api.js';
import { can, far, mayChange, remote, STATES } from './basis.js';
import { createDraft, unsavedFor } from './draft.js';
import { setTimezone } from './format.js';
import { startRouter, navigate, link } from './router.js';
import { watchSession } from './session.js';
import { lendClock, offerCard } from './offline.js';
import { onStatus, refreshStatus } from './status.js';
import { watchFrame } from './still.js';
import { guardImages } from './thumbs.js';
import { askUnsaved, button, closeAllDialogs, emptyState, notice, problem, spinner, standby } from './ui.js';

const AREAS = {
  start: { title: 'Start', file: './start.js' },
  fotos: { title: 'Fotos', file: '../photos/index.js' },
  seiten: { title: 'Seiten', file: '../pages/index.js' },
  plan: { title: 'Plan', file: '../plan/index.js' },
  geraet: { title: 'Gerät', file: '../device/index.js' },
};
const product = 'E-Ink Display';
/** Unterwegs fehlt manches. Statt toter Knöpfe steht dort, wo es geht. */
function onlyHome({ area, path }) {
  if (!remote) return null;
  const old = mayChange() && far.wege < 2 && ['Aktualisiere den Rahmen', 'Mit der neuen Fassung geht das auch von unterwegs. Öffne ihn zu Hause unter „Gerät“, „Updates“.'];
  const looking = ['Du darfst nur ansehen', 'Wer den Haushalt verwaltet, kann dir erlauben, etwas zu ändern.'];
  if (area === 'geraet' && !can('GET /settings')) return old || looking;
  if (area === 'seiten' && path[0] && path[0] !== 'ordner' && !can('GET /api/designs/{id}')) return old || looking;
  if (area === 'fotos' && path[0] === 'hinzufuegen' && !can('POST /api/photos')) return ['Du darfst nur ansehen', 'Wer den Haushalt verwaltet, kann dir erlauben, Fotos zu schicken.'];
  if (area === 'plan' && path[0] === 'verlauf' && !can('GET /api/plan/history')) return old || looking;
  if (area === 'plan' && path[0] && path[0] !== 'kalender' && !can('PUT /api/plan')) return ['Du darfst nur ansehen', 'Wer den Haushalt verwaltet, kann dir erlauben, den Plan zu ändern.'];
  return null;
}
const $ = (id) => document.getElementById(id);
const main = $('inhalt');
const title = $('titel');
let active = null; // { area, control, view, drafts }

/** Kopfzeile der Ansicht: back = { label, href } führt zur übergeordneten Seite. */
function setHeader({ title: text, back, actions } = {}) {
  title.textContent = text;
  document.title = `${text} – ${remote && far.name ? `${far.name} – ` : ''}${product}`;
  fill($('zurueck'), back && h('a', { class: 'zurueck', href: back.href }, icon('chevron-left', { size: 20 }), back.label));
  fill($('kopfaktionen'), actions);
}

function leave() {
  if (!active) return;
  active.control.abort();
  for (const d of active.drafts) d.dispose();
  try { active.view?.unmount?.(); } catch (error) { console.error(error); }
  active = null;
}

let first = true;
let last = '';
let current = null;
async function show(route) {
  current = route;
  const from = last;
  last = location.hash;
  closeAllDialogs();
  const area = AREAS[route.area];
  for (const a of document.querySelectorAll('.haupt a')) {
    if (a.dataset.area === route.area) a.setAttribute('aria-current', 'page'); else a.removeAttribute('aria-current');
  }
  if (active?.area === route.area && active.view?.update?.(route)) return;
  leave();
  const focus = () => { if (first) first = false; else { scrollTo(0, 0); title.focus({ preventScroll: true }); } };
  if (!area) {
    setHeader({ title: 'Seite nicht gefunden' });
    fill(main, emptyState({ icon: 'search', title: 'Hier ist nichts', text: 'Vielleicht ist der Link veraltet.', action: button({ label: 'Zur Startseite', kind: 'main', href: '#start' }) }));
    focus();
    return;
  }
  const away = onlyHome(route);
  if (away) {
    setHeader({ title: area.title });
    fill(main, emptyState({ icon: 'house', title: away[0], text: away[1], action: button({ label: route.area === 'geraet' ? 'Zur Startseite' : 'Zurück', kind: 'main', href: route.area === 'geraet' ? '#start' : `#${route.area}` }) }));
    focus();
    return;
  }
  const control = new AbortController();
  const mine = active = { area: route.area, control, view: null, drafts: [] };
  const root = h('div', { class: 'ansicht' });
  setHeader({ title: area.title });
  fill(main, root);
  focus();
  const slow = setTimeout(() => { if (active === mine && !root.firstChild) root.append(spinner()); }, 400);
  try {
    const module = await import(area.file).catch((error) => { console.error(error); throw new ApiError('offline', 'Dieser Bereich ließ sich nicht laden. Prüfe dein Internet und versuche es noch einmal.', { code: 'laden' }); });
    if (active !== mine) return;
    clearTimeout(slow);
    root.replaceChildren();
    const ctx = {
      route, from, signal: control.signal, navigate, link, loadCss,
      setHeader: (options) => { if (active === mine) setHeader(options); },
      draft: (options) => { const d = createDraft({ scope: route.full, ...options }); mine.drafts.push(d); return d; },
    };
    mine.view = await module.mount(root, ctx) || {};
  } catch (error) {
    if (active !== mine || control.signal.aborted) return;
    // Nach einem gescheiterten import() hilft nur neu laden. Unterwegs geschieht das von selbst, sobald wieder etwas antwortet.
    const again = () => (error.code === 'laden' ? location.reload() : show(route));
    if (remote && error.code === 'laden') await refreshStatus().catch(() => {});
    if (active !== mine) return;
    fill(root, standby(error, again) || problem(error, { retry: again }));
  } finally { clearTimeout(slow); }
}

function farState() {
  const [title, text, again, all, imprint] = STATES[connection.code] || ['Es kam keine Antwort', 'Prüfe dein Internet. Was du siehst, kann veraltet sein.', true];
  return notice({ kind: 'warning', title, text, actions: [
    again && button({ label: 'Noch einmal', icon: 'refresh-cw', busy: 'Wird geprüft', onClick: () => refreshStatus().catch(() => {}) }),
    imprint && button({ label: 'Impressum', href: '/impressum' }),
    all && button({ label: 'Alle Rahmen', href: '/#rahmen' })] });
}
function waitState() {
  return connection.waiting === 'langsam'
    ? notice({ title: 'Die Leitung ist gerade langsam', text: 'Es dauert länger als sonst. Warte einen Moment oder versuche es später noch einmal, deine Eingaben bleiben stehen.' })
    : h('div', { class: 'verbindet' }, spinner(`${far.name ? `„${far.name}“` : 'Der Rahmen'} wird verbunden. Einen Moment bitte.`));
}
/** Unterwegs von selbst nachsehen, bis der Rahmen wieder antwortet: nach 5 s, dann seltener, höchstens alle 30 s. */
let looking;
function lookAgain(ms = 5000) {
  clearTimeout(looking);
  if (!connection.lost || ['kennt_dich_nicht', 'unbekannt'].includes(connection.code)) return; // das behebt nur ein neuer Link
  looking = setTimeout(async () => {
    if (!document.hidden) { await refreshStatus().catch(() => {}); if (!connection.lost) await frameReady().catch(() => {}); }
    lookAgain(Math.min(30000, ms * 1.5));
  }, ms);
}
// Neue Rechte oder neue Fassung: Ansicht neu aufbauen, aber nie über Ungespeichertes hinweg.
connection.addEventListener('rechte', () => { if (!unsavedFor().length && current) { leave(); show(current); } });
connection.addEventListener('change', () => {
  if (remote) lookAgain();
  if (remote) { fill($('stoerung'), connection.lost ? farState() : connection.waiting && waitState()); return; }
  fill($('stoerung'), connection.lost && notice({
    kind: 'warning', title: 'Keine Verbindung zum Rahmen',
    text: reach.away
      ? 'Lade die Seite neu. Bleibt es so, ist dein Internet weg oder der Rahmen zu Hause ausgeschaltet oder ohne WLAN.'
      : 'Prüfe, ob er Strom hat und dein Gerät im selben WLAN ist. Was du siehst, kann veraltet sein.',
    actions: [reach.away && button({ label: 'Seite neu laden', icon: 'refresh-cw', onClick: () => location.reload() }),
      button({ label: 'Erneut versuchen', icon: reach.away ? undefined : 'refresh-cw', busy: 'Wird geprüft', onClick: () => refreshStatus().catch(() => {}) })],
  }));
});
onStatus((status) => {
  if (status.clock?.timezone) setTimezone(status.clock.timezone);
  if (!remote) $('rahmenname').textContent = status.net?.name || product; // unterwegs steht der Name über dem Titel
});
for (const a of document.querySelectorAll('.haupt a')) a.prepend(icon(a.dataset.icon));
document.querySelector('.sprung').addEventListener('click', (event) => { event.preventDefault(); main.focus(); });
// Unerwartete Fehler nie verschlucken.
addEventListener('unhandledrejection', (event) => { if (event.reason?.kind === 'aborted') event.preventDefault(); });

guardImages();
if (!remote) { lendClock(); offerCard(); watchSession(); }
// Steht die Störung schon oben, fragt lookAgain.
else watchFrame({ ask: async () => connection.lost || frameReady(), look: refreshStatus });
isAway().catch(() => {});
startRouter({
  onRoute: show,
  mayLeave: (route) => { const drafts = unsavedFor(route.full); return drafts.length ? askUnsaved(drafts) : true; },
});
if (location.hash && !location.hash.startsWith('#start')) refreshStatus().catch(() => {});
