// Rahmen der Oberfläche: Menü, Kopfzeile, Bereiche laden, Störungsanzeige.
import { h, fill, icon, loadCss } from './dom.js';
import { api, ApiError, connection, frameReady, isAway, reach, sending } from './api.js';
import { can, far, mayChange, remote, STATES } from './basis.js';
import { createDraft, unsavedFor } from './draft.js';
import { setTimezone } from './format.js';
import { startRouter, navigate, link } from './router.js';
import { watchSession } from './session.js';
import { lendClock, offerCard } from './offline.js';
import { onStatus, refreshStatus } from './status.js';
import { watchFrame } from './still.js';
import { watchKeyboard } from './tastatur.js';
import { warm } from './vorladen.js';
import { visit } from './way.js';
import { frameSwitch } from './switch.js';
import { guardImages } from './thumbs.js';
import { askUnsaved, button, closeAllDialogs, emptyState, notice, problem, spinner, standby } from './ui.js';
import { t } from './sprache.js';

const AREAS = {
  start: { title: t('Home'), file: './start.js' },
  fotos: { title: t('Photos'), file: '../photos/index.js' },
  seiten: { title: t('Pages'), file: '../pages/index.js' },
  plan: { title: t('Schedule'), file: '../plan/index.js' },
  geraet: { title: t('Settings'), file: '../device/index.js' },
};
const product = 'Paper Pictures';
/** Unterwegs fehlt manches. Statt toter Knöpfe steht dort, wo es geht. */
function onlyHome({ area, path }) {
  if (!remote) return null;
  const old = mayChange() && far.wege < 2 && [t('Update the frame'), t('With the new version this also works away from home. Open the frame at home under “Settings”, “Updates”.')];
  const looking = [t('You have view-only access'), t('The household manager can allow you to make changes.')];
  if (area === 'geraet' && !can('GET /settings')) return old || looking;
  if (area === 'seiten' && path[0] && path[0] !== 'ordner' && !can('GET /api/designs/{id}')) return old || looking;
  if (area === 'fotos' && path[0] === 'hinzufuegen' && !can('POST /api/photos')) return [t('You have view-only access'), t('The household manager can allow you to send photos.')];
  if (area === 'plan' && path[0] === 'verlauf' && !can('GET /api/plan/history')) return old || looking;
  if (area === 'plan' && path[0] && path[0] !== 'kalender' && !can('PUT /api/plan')) return [t('You have view-only access'), t('The household manager can allow you to change the schedule.')];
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
  visit(route);
  const area = AREAS[route.area];
  for (const a of document.querySelectorAll('.haupt a')) {
    if (a.dataset.area === route.area) a.setAttribute('aria-current', 'page'); else a.removeAttribute('aria-current');
  }
  if (active?.area === route.area && active.view?.update?.(route)) return;
  leave();
  const focus = () => { if (first) first = false; else { scrollTo(0, 0); title.focus({ preventScroll: true }); } };
  if (!area) {
    setHeader({ title: t('Page not found') });
    fill(main, emptyState({ icon: 'search', title: t('There is nothing here'), text: t('The link may be out of date.'), action: button({ label: t('Go to Home'), kind: 'main', href: '#start' }) }));
    focus();
    return;
  }
  const away = onlyHome(route);
  if (away) {
    setHeader({ title: area.title });
    fill(main, emptyState({ icon: 'house', title: away[0], text: away[1], action: button({ label: route.area === 'geraet' ? t('Go to Home') : t('Back'), kind: 'main', href: route.area === 'geraet' ? '#start' : `#${route.area}` }) }));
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
    const module = await import(area.file).catch((error) => { console.error(error); throw new ApiError('offline', t('This section could not be loaded. Check your internet and try again.'), { code: 'laden' }); });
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
  const [title, text, again, all, imprint] = STATES[connection.code] || [t('No answer came'), t('Check your internet. What you see may be out of date.'), true];
  return notice({ kind: 'warning', title, text, actions: [
    again && button({ label: t('Once more'), icon: 'refresh-cw', busy: t('Checking'), onClick: () => refreshStatus().catch(() => {}) }),
    imprint && button({ label: t('Legal notice'), href: '/impressum' }),
    all && button({ label: t('All frames'), href: '/#rahmen' })] });
}
function waitState() {
  return connection.waiting === 'langsam'
    ? notice({ title: t('The connection is slow right now'), text: t('It is taking longer than usual. Wait a moment or try again later, your entries stay here.') })
    : h('div', { class: 'verbindet' }, spinner(far.name ? t('Connecting “{name}”. One moment please.', { name: far.name }) : t('Connecting the frame. One moment please.')));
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
// Neue Rechte oder neue Fassung: Ansicht neu aufbauen, aber nie über Ungespeichertes hinweg. Auch ein offener Dialog,
// ein Feld mit Eingabemarke und etwas, das gerade gesendet wird, gehen vor; dann später.
let renewal;
function renewView() {
  clearTimeout(renewal);
  if (!current) return;
  const field = document.activeElement?.matches('input, textarea, select, [contenteditable]');
  if (unsavedFor().length || sending() || field || document.querySelector('dialog[open], .menue:popover-open')) { renewal = setTimeout(renewView, 5000); return; }
  leave();
  show(current);
}
connection.addEventListener('rechte', renewView);
connection.addEventListener('change', () => {
  if (remote) lookAgain();
  if (remote) { fill($('stoerung'), connection.lost ? farState() : connection.waiting && waitState()); return; }
  fill($('stoerung'), connection.lost && notice({
    kind: 'warning', title: t('No connection to the frame'),
    text: reach.away
      ? t('Reload the page. If that does not help, your internet is down or the frame at home is switched off or without Wi-Fi.')
      : t('Check that it has power and that your device is on the same Wi-Fi. What you see may be out of date.'),
    actions: [reach.away && button({ label: t('Reload page'), icon: 'refresh-cw', onClick: () => location.reload() }),
      button({ label: t('Try again'), icon: reach.away ? undefined : 'refresh-cw', busy: t('Checking'), onClick: () => refreshStatus().catch(() => {}) })],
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
watchKeyboard();
if (!remote) { lendClock(); offerCard(); watchSession(); frameSwitch(document.querySelector('.seite')); }
// Steht die Störung schon oben, fragt lookAgain.
else watchFrame({ ask: async () => connection.lost || frameReady(), look: refreshStatus });
isAway().then((away) => away || warm({
  list: async (limit) => (await api.get(`/api/photos?limit=${limit}`)).photos,
  address: async (...photo) => (await import('../photos/common.js')).thumb(...photo),
})).catch(() => {});
startRouter({
  onRoute: show,
  mayLeave: (route) => { const drafts = unsavedFor(route.full); return drafts.length ? askUnsaved(drafts) : true; },
});
if (location.hash && !location.hash.startsWith('#start')) refreshStatus().catch(() => {});
