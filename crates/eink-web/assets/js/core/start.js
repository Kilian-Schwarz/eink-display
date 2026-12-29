// Startseite: Was hängt jetzt im Rahmen, warum, und was kommt als Nächstes.
import { can, remote } from './basis.js';
import { api, connection, errorText, isAborted, url } from './api.js';
import { h, fill, icon } from './dom.js';
import { clock, dayOffset, dayTime, shorten, todayHere } from './format.js';
import { languageButton } from './sprachwahl.js';
import * as way from './way.js';
import { panelView, renderPage } from './panel.js';
import { endText, hasPickups, ownDays } from './pickups.js';
import { pageImage } from './thumbs.js';
import { clockHint } from './seconds.js';
import { isOffline } from './offline.js';
import { reportsCard, reportsHint } from './meldefrage.js';
import { placeCard, skipped } from './wohnort.js';
import { onStatus, refreshStatus, setStatus, showNow } from './status.js';
import { button, buttonRow, load, notice, openDialog, problem, section, skeleton } from './ui.js';
import { t } from './sprache.js';

/** Name einer Zielseite: { design: id } | { photo: name } | "builtin". label kommt vom Rahmen, falls vorhanden. */
/** Müllabfuhr: Kalender fehlt oder geht zu Ende. Wie weit eine Adresse reicht, weiß nur der Rahmen. */
async function bins(active, elements, where, hint, signal) {
  const all = elements.filter((e) => e.type === 'widget_pickups');
  if (!all.length) return [];
  const link = `#seiten/${encodeURIComponent(active.id)}`;
  if (all.some((e) => !hasPickups(e.properties))) return [hint(t('No trash calendar connected'), t('{where} shows no collections yet.', { where }), t('Connect trash calendar'), link)];
  const known = all.some((e) => !ownDays(e.properties).length) ? await renderPage({ design: active.id }, { clientId: 'start-tonnen', signal }).catch((error) => { if (isAborted(error)) throw error; return null; }) : null;
  const text = all.map((e) => endText(e.properties, known?.boxes?.find((b) => b.id === e.id), todayHere())).find(Boolean);
  return [text && hint(t('The new trash calendar is missing'), text, t('Open page'), link)];
}
/** Was der gezeigten Standardseite noch fehlt, sonst bliebe ihre Fläche ohne Erklärung leer. */
async function todo(designs, signal, placed) {
  if (remote) { // Fehlende Einstellungen lassen sich nur zu Hause ergänzen.
    const answer = await api.get('/api/photos?limit=1', { signal });
    return (answer.own ?? answer.total) ? [] : [notice({ kind: 'info', title: t('No photos of your own yet'), text: can('POST /api/photos') ? t('Send the first photo to the frame.') : t('As soon as someone sends photos, you will see them here.') })];
  }
  const active = designs?.find((d) => d.active);
  const [photos, page, prefs] = await Promise.all([
    api.get('/api/photos?limit=1', { signal }),
    active && api.get(url`/api/designs/${active.id}`, { signal }),
    api.get('/api/prefs', { signal }),
  ]);
  const elements = (page?.elements || []).filter((e) => e.visible !== false);
  const where = active && t('The page “{name}”', { name: shorten(active.name, 40) });
  const weather = elements.some((e) => ['widget_weather', 'widget_forecast', 'widget_umbrella'].includes(e.type));
  const update = !prefs.usage_notice_seen && prefs.usage_reports == null && can('PATCH /api/prefs') && !isOffline() && await api.get('/api/device/update', { signal }).catch(() => null);
  const reports = reportsHint(prefs, update) && reportsCard({ service: update.service, signal });
  // Diese Frage zuerst, daneben nur der Hinweis auf die Diagnosedaten; nach „Später“ kommt sie nicht wieder.
  if (!prefs.place && !skipped() && !isOffline()) return [placeCard({ signal, done: (said) => placed(said, weather) }), reports].filter(Boolean);
  const hint = (title, text, label, href) => notice({ kind: 'info', title, text, actions: button({ label, small: true, href }) });
  return [
    reports,
    !(photos.own ?? photos.total) && Object.assign(notice({ kind: 'info', title: t('No photos of your own yet'), text: t('Tap “Add photos”. Then the frame shows your pictures.') }), { photos: true }),
    elements.some((e) => e.type === 'widget_calendar' && !e.properties?.icalUrl && !e.properties?.calendars?.some?.((c) => c?.icalUrl)) && hint(t('No calendar connected'), t('{where} shows no events yet.', { where }), t('Connect calendar'), `#seiten/${encodeURIComponent(active.id)}`),
    ...await bins(active, elements, where, hint, signal),
    !prefs.place && !skipped() && weather && hint(t('No place set'), t('{where} needs your place for the weather.', { where }), t('Set place'), '#geraet'),
  ].filter(Boolean);
}

/** Wohin der Knopf unter dem Displaybild führt: in die gezeigte Seite oder zum gezeigten Foto. Das eingebaute Datumsbild hat keinen Editor. */
export function editTarget(page, designs) {
  if (remote && (!page?.photo || !can('PATCH /api/photos/{f}'))) return null;
  if (page === 'builtin') return { label: t('Create your own page'), icon: 'plus', href: '#seiten/neu' };
  if (page?.photo) return { label: t('Edit this photo'), icon: 'pencil', href: `#fotos/bild/${encodeURIComponent(page.photo)}` };
  // Eine gelöschte Seite kann noch auf dem Rahmen stehen.
  if (page?.design && (!designs || designs.some((d) => d.id === page.design))) return { label: t('Edit this page'), icon: 'pencil', href: `#seiten/${encodeURIComponent(page.design)}` };
  return null;
}

export function pageTitle(page, designs, label) {
  if (page?.design) return designs?.find((d) => d.id === page.design)?.name || label || t('A page');
  if (page?.photo) return label ? t('Photo “{shorten}”', { shorten: shorten(label.replace(/\.\w{3,4}$/, ''), 40) }) : t('A photo');
  return t('Today’s date');
}
/** Steht am Display das Bild eines anderen Rahmens? Solange es noch wartet, steht dort das eigene. */
export const isFollowing = (status) => !!status?.following && !!status.shown && !(status.following.waits && status.shown.page !== 'builtin');
/** Name und Grund dessen, was gerade am Display steht. */
export function nowText(status, designs, plan) {
  const { shown, following: f, override } = status;
  if (isFollowing(status)) return { page: f.title || t('A photo'), reason: f.ended ? t('Last picture from {name}. It stays until the next own one, for one day at most.', { name: f.name }) : t('Follows {name}', { name: f.name }) };
  return { page: pageTitle(shown.page, designs, shown.label), reason: reasonText(shown.reason, { plan, override }) };
}
/** Grund in einem Satz, ohne Fachwort. */
export function reasonText(reason, { plan, override } = {}) {
  const name = plan?.entries?.find((e) => e.id === reason?.entry)?.name;
  const until = override?.until && dayTime(override.until);
  switch (reason?.kind) {
    case 'override': 
      if (override?.show?.hold) return until ? t('On hold until {until}', { until }) : t('On hold');
      return until ? t('Chosen by you until {until}', { until }) : t('Chosen by you');
    case 'occasion': return name ? t('Occasion “{name}”', { name }) : t('An occasion from your schedule');
    case 'weekly': return name ? t('Weekly schedule “{name}”', { name }) : t('From your weekly schedule');
    case 'default': return t('Your default page, as long as nothing else is scheduled');
    default: return t('Nothing set up yet');
  }
}

function warnings(status) {
  const list = [];
  if (status.panel.state === 'error') list.push(notice({ kind: 'warning', title: t('The display reports an error'), text: t('The frame keeps trying by itself. If that does not help, unplug it briefly and plug it back in.') }));
  if (!status.clock.synced) list.push(notice({ kind: 'info', title: t('The frame does not know the time yet'), text: t('It gets the time from the internet. Until then the old picture stays.') }));
  const failing = status.sources.filter((s) => s.failing_since);
  if (failing.length) list.push(notice({ kind: 'warning', title: t('{x1}: no new data', { x1: failing.map((s) => s.key_label).join(', ') }), text: t('Since {failing_since}. The frame shows the last data it got.', { failing_since: dayTime(failing[0].failing_since) }), actions: button({ label: t('View pages'), small: true, href: '#seiten' }) }));
  if (status.storage.free_mb < 200) list.push(notice({ kind: 'warning', title: t('Storage is almost full'), text: t('Empty the trash to make room for new photos.'), actions: button({ label: t('Go to trash'), small: true, href: '#fotos/papierkorb' }) }));
  return list;
}

/**
 * Verteilt die Hinweise: { above, below }. Über dem Bild steht höchstens einer, damit „Fotos hinzufügen“ am Handy ohne Scrollen zu sehen ist.
 * Was an der gezeigten Seite fehlt, geht vor, „Von unterwegs“ kommt zuletzt. Steht oben schon die Zeile „Von unterwegs“, reicht für fehlende Fotos der Platz unter dem Knopf.
 */
export function hintOrder(list, tip, line) {
  const first = list.find((x) => x.first);
  if (first) return { above: first, below: list.filter((x) => x.stays) };
  // Solange eigene Fotos fehlen, ist das der einzige Vorschlag.
  if (list.some((x) => x.photos)) tip = null;
  const all = [...list.filter((x) => !x.photos), ...list.filter((x) => x.photos), tip].filter(Boolean);
  return line && all[0]?.photos ? { above: null, below: all } : { above: all[0], below: all.slice(1) };
}

/**
 * Solange ein Finger auf der Seite liegt, wird nichts verschoben: Rutscht der Knopf darunter weg, geht der Tipp verloren oder trifft einen anderen.
 * Liefert run(name, fn): fn läuft gleich oder nach dem Loslassen, je Name nur das Letzte.
 */
export function steady(el, signal) {
  let down = false; let timer;
  const waiting = new Map();
  const free = () => {
    clearTimeout(timer); down = false;
    const all = [...waiting.values()]; waiting.clear();
    if (!signal.aborted) for (const fn of all) fn();
  };
  const soon = (ms) => { if (down) { clearTimeout(timer); timer = setTimeout(free, ms); } };
  el.addEventListener('pointerdown', () => { down = true; soon(3000); }, { signal, capture: true });
  // Am Handy kommt der Klick erst kurz nach dem Loslassen.
  addEventListener('pointerup', () => soon(350), { signal, capture: true });
  addEventListener('click', () => soon(0), { signal, capture: true });
  addEventListener('pointercancel', () => soon(0), { signal, capture: true });
  return (name, fn) => { if (down) { waiting.delete(name); waiting.set(name, fn); } else fn(); };
}

export async function mount(root, ctx) {
  const { signal } = ctx;
  const calm = steady(root, signal);
  let designs = null;
  let plan = null;
  let shownHash = null;
  let held = false;
  let watching = remote; // Anfragen und Zugang von unterwegs gibt es nur zu Hause
  let waiting = false; // erster Ladeversuch ist an der Verbindung gescheitert
  ctx.setHeader({ title: t('On the frame now') });

  const panel = panelView({ alt: t('Current picture on the frame') });
  const panelProblem = h('div');
  const sign = h('div', { class: 'schild' });
  const progressLine = h('div', { class: 'schild__verlauf' });
  const alerts = h('div', { class: 'stapel' });
  const ticking = clockHint({ signal });
  const missing = h('div', { class: 'stapel' });
  const [top, line, tip] = [h('div', { class: 'stapel' }), h('div'), h('div')];
  const more = h('div', { class: 'stapel' });
  let hints = null; // bis bekannt ist, was fehlt
  const arrange = (list = hints) => { hints = list?.filter((x) => !x.done); if (!hints) return; const { above, below } = hintOrder(hints, tip.firstChild && tip, line.firstChild); calm('hinweise', () => { fill(missing, above); fill(more, below); }); };
  const next = h('div', { class: 'naechstes' });
  const add = button({ label: t('Add photos'), icon: 'image-plus', kind: 'main', href: '#fotos/hinzufuegen' });
  const other = button({ label: t('Show something else'), icon: 'shuffle', onClick: () => { choose(); } });
  const hold = button({ label: t('Hold picture'), icon: 'pause', busy: t('One moment'), onClick: () => change(held ? null : { show: { hold: true } }) });

  add.hidden = !can('POST /api/photos'); other.hidden = !can('POST /api/show_now');
  hold.hidden = true; // bis bekannt ist, was gezeigt wird
  const later = section({ title: t('Up next'), children: next });
  later.hidden = true;

  // Nur die letzte Wahl wird begleitet. Sonst meldete die vorige später, das Bild habe nicht gewechselt.
  let following;
  signal.addEventListener('abort', () => following?.abort());
  const change = async (override) => {
    following?.abort();
    following = new AbortController();
    const mine = following.signal;
    const ok = await showNow(override, (s) => {
      if (!mine.aborted) fill(progressLine, notice({ kind: s.phase === 'error' ? 'error' : s.phase === 'done' ? 'success' : 'info', text: s.text }));
    }, { signal: mine });
    if (ok) await upcoming();
  };

  const describe = (status) => {
    const { shown, override } = status;
    held = !!override;
    hold.setLabel(override ? t('Back to schedule') : t('Hold picture'));
    hold.querySelector('svg').replaceWith(icon(override ? 'play' : 'pause', { size: 20 }));
    fill(alerts, warnings(status));
    ticking.update(status);
    hold.hidden = !shown || !can('POST /api/show_now');
    later.hidden = !shown;
    if (!shown) { fill(sign, h('h2', null, t('No picture yet')), h('p', null, t('Add photos or create a page, then the frame shows them.'))); return; }
    const now = nowText(status, designs, plan);
    const edit = !isFollowing(status) && editTarget(shown.page, designs);
    fill(sign, h('h2', null, now.page), h('p', null, now.reason), h('p', { class: 'schild__zeit' }, t('On display since {since}', { since: dayTime(shown.since) })),
      edit && button(edit));
    if (shown.hash !== shownHash) {
      shownHash = shown.hash;
      panel.show('/api/shown.png', { signal, alt: t('On the frame: {page}', { page: now.page }) }).then(() => fill(panelProblem), (error) => {
        shownHash = null;
        if (!isAborted(error)) fill(panelProblem, problem(error, { title: t('The picture could not be loaded'), retry: () => refreshStatus({ signal }) }));
      });
    }
  };

  const upcoming = () => load(next, async (s) => {
    const now = new Date();
    const answer = await api.get(`/api/plan/timeline?from=${encodeURIComponent(now.toISOString())}&days=7`, { signal: s });
    return answer.segments.filter((x) => new Date(x.from) > now).slice(0, 4);
  }, {
    signal,
    placeholder: () => skeleton('zeilen', 3),
    empty: (list) => !list.length && h('div', { class: 'stapel' }, h('p', null, t('No change is scheduled for the next 7 days. This picture stays.')), can('PUT /api/plan') && buttonRow(button({ label: t('Schedule something'), icon: 'calendar-plus', href: '#plan' }))),
    render: (list) => {
      const preview = pageImage(list[0].target, { alt: t('Preview of the next picture'), signal });
      const caption = h('div', { class: 'naechstes__text' }, h('strong', null, dayTime(list[0].from)), h('span', null, pageTitle(list[0].target, designs, list[0].label)), h('small', null, reasonText(list[0].reason, { plan })));
      return [
        h('a', { class: 'naechstes__bild', href: '#plan' }, preview, caption),
        h('ol', { class: 'naechstes__liste' }, list.slice(1).map((x) => h('li', null, h('time', { datetime: x.from }, dayOffset(x.from) === 0 ? clock(x.from) : dayTime(x.from)), h('span', null, pageTitle(x.target, designs, x.label))))),
      ];
    },
  });

  const choose = async () => {
    const [{ contentPicker }, { loadData }] = [await import('../plan/pick.js'), await import('../plan/store.js')];
    openDialog({
      title: t('What should the frame show?'), wide: true,
      text: t('The picture stays until your schedule brings the next change.'),
      body: (d) => {
        const area = h('div');
        load(area, loadData, { signal, placeholder: () => skeleton('kacheln', 6), render: (data) => contentPicker(data, { ask: false, now: true, back: { slot: 'start', label: t('Show now'), park: () => d.close() }, onPick: (show) => { d.close(); change({ show }); } }) });
        return area;
      },
    });
  };
  const slides = button({ label: t('New slideshow'), icon: 'images', busy: t('One moment'), onClick: async () => { const { launchSlideshow } = await import('../diashow/launch.js'); await launchSlideshow({ say: (node) => fill(progressLine, node) }); } });
  slides.hidden = remote;

  root.append(h('div', { class: 'start' },
    top,
    alerts,
    ticking,
    missing,
    line,
    h('div', { class: 'start__jetzt' }, h('div', { class: 'start__bild' }, panel, panelProblem), h('div', { class: 'start__schild' }, sign, progressLine, h('div', { class: 'start__knoepfe' }, add, slides, other, hold))),
    more,
    later,
    !can('POST /update_settings') && h('p', null, languageButton())));

  const stop = onStatus((status) => { if (!signal.aborted) calm('zustand', () => describe(status)); });
  signal.addEventListener('abort', stop);
  const begin = async () => {
    fill(panelProblem);
    // Namen sind Zugabe: Fehlen sie, zeigt die Seite trotzdem das Bild.
    const [status, d, p] = await Promise.allSettled([api.get('/api/status', { signal }), api.get('/api/designs', { signal }), api.get('/api/plan', { signal })]);
    if (signal.aborted) return;
    if (d.status === 'fulfilled') designs = d.value.designs;
    if (p.status === 'fulfilled') plan = p.value.plan;
    if (status.status === 'rejected') {
      // Bei Funkstille steht der Knopf schon oben in der Störungsmeldung.
      if (connection.lost) fill(sign, h('h2', null, t('No picture from the frame')), h('p', null, t('It appears as soon as the frame answers again.')));
      else fill(sign, problem(status.reason, { retry: begin }));
      waiting = true;
      return;
    }
    waiting = false;
    setStatus(status.value);
    const made = way.take('start');
    if (made) change({ show: made.show });
    const suggest = (said) => todo(designs, signal, (saved, weather) => {
      suggest(saved);
      if (saved && weather && !held) change(null); // gleich neu zeichnen, mit Pause des Displays und Rückmeldung
    }).then((list) => { arrange(list); if (said) calm('gesagt', () => missing.prepend(said)); }, () => arrange([])); // nur Hinweise, ohne sie geht alles
    suggest();
    // Zugabe: Ohne sie zeigt die Startseite trotzdem alles andere.
    if (!watching) { watching = true; import('../device/meldungen.js').then((m) => m.watch({ signal, top, line, tip, calm, changed: () => arrange() })).catch(() => {}); }
    await upcoming();
  };
  const reconnected = () => { if (waiting && !connection.lost) begin(); };
  connection.addEventListener('change', reconnected);
  fill(sign, skeleton('zeilen', 2));
  panel.show('/api/shown.png', { signal }).catch(() => {}); // schon einmal, der Zustand kommt gleich
  await begin();
  const back = () => { if (!document.hidden) refreshStatus({ signal }).catch(() => {}); };
  document.addEventListener('visibilitychange', back);
  return { unmount: () => { document.removeEventListener('visibilitychange', back); connection.removeEventListener('change', reconnected); } };
}
