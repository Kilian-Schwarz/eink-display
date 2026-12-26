// Rahmen der Oberfläche: Menü, Kopfzeile, Bereiche laden, Störungsanzeige.
import { h, fill, icon, loadCss } from './dom.js';
import { connection, isAway, reach } from './api.js';
import { createDraft, unsavedFor } from './draft.js';
import { setTimezone } from './format.js';
import { startRouter, navigate, link } from './router.js';
import { watchSession } from './session.js';
import { lendClock, offerCard } from './offline.js';
import { onStatus, refreshStatus } from './status.js';
import { guardImages } from './thumbs.js';
import { askUnsaved, button, closeAllDialogs, emptyState, notice, problem, spinner } from './ui.js';

const AREAS = {
  start: { title: 'Start', file: './start.js' },
  fotos: { title: 'Fotos', file: '../photos/index.js' },
  seiten: { title: 'Seiten', file: '../pages/index.js' },
  plan: { title: 'Plan', file: '../plan/index.js' },
  geraet: { title: 'Gerät', file: '../device/index.js' },
};
const $ = (id) => document.getElementById(id);
const main = $('inhalt');
const title = $('titel');
let active = null; // { area, control, view, drafts }

/** Kopfzeile der Ansicht: back = { label, href } führt zur übergeordneten Seite. */
function setHeader({ title: text, back, actions } = {}) {
  title.textContent = text;
  document.title = `${text} – Bilderrahmen`;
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
async function show(route) {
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
  const control = new AbortController();
  const mine = active = { area: route.area, control, view: null, drafts: [] };
  const root = h('div', { class: 'ansicht' });
  setHeader({ title: area.title });
  fill(main, root);
  focus();
  const slow = setTimeout(() => { if (active === mine && !root.firstChild) root.append(spinner()); }, 400);
  try {
    const module = await import(area.file);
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
    // import() scheitert auch bei fehlender Verbindung; dann hilft nur neu laden.
    fill(root, problem(error, { retry: () => (error instanceof TypeError ? location.reload() : show(route)) }));
  } finally { clearTimeout(slow); }
}

connection.addEventListener('change', () => {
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
  $('rahmenname').textContent = status.net?.name || 'Bilderrahmen';
});
for (const a of document.querySelectorAll('.haupt a')) a.prepend(icon(a.dataset.icon));
document.querySelector('.sprung').addEventListener('click', (event) => { event.preventDefault(); main.focus(); });
// Unerwartete Fehler nie verschlucken.
addEventListener('unhandledrejection', (event) => { if (event.reason?.kind === 'aborted') event.preventDefault(); });

guardImages();
lendClock();
offerCard();
watchSession();
isAway().catch(() => {});
startRouter({
  onRoute: show,
  mayLeave: (route) => { const drafts = unsavedFor(route.full); return drafts.length ? askUnsaved(drafts) : true; },
});
if (location.hash && !location.hash.startsWith('#start')) refreshStatus().catch(() => {});
