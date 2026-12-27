// Startseite: Was hängt jetzt im Rahmen, warum, und was kommt als Nächstes.
import { can, remote } from './basis.js';
import { api, connection, errorText, isAborted, url } from './api.js';
import { h, fill, icon } from './dom.js';
import { dayTime, time, day, shorten, todayHere } from './format.js';
import * as way from './way.js';
import { panelView, renderPage } from './panel.js';
import { endText, hasPickups, ownDays } from './pickups.js';
import { pageImage } from './thumbs.js';
import { clockHint } from './seconds.js';
import { onStatus, refreshStatus, setStatus, showNow } from './status.js';
import { button, buttonRow, load, notice, openDialog, problem, section, skeleton } from './ui.js';

/** Name einer Zielseite: { design: id } | { photo: name } | "builtin". label kommt vom Rahmen, falls vorhanden. */
/** Müllabfuhr: Kalender fehlt oder geht zu Ende. Wie weit eine Adresse reicht, weiß nur der Rahmen. */
async function bins(active, elements, where, hint, signal) {
  const all = elements.filter((e) => e.type === 'widget_pickups');
  if (!all.length) return [];
  const link = `#seiten/${encodeURIComponent(active.id)}`;
  if (all.some((e) => !hasPickups(e.properties))) return [hint('Kein Müllkalender verbunden', `${where} zeigt noch keine Abfuhr.`, 'Müllkalender verbinden', link)];
  const known = all.some((e) => !ownDays(e.properties).length) ? await renderPage({ design: active.id }, { clientId: 'start-tonnen', signal }).catch((error) => { if (isAborted(error)) throw error; return null; }) : null;
  const text = all.map((e) => endText(e.properties, known?.boxes?.find((b) => b.id === e.id), todayHere())).find(Boolean);
  return [text && hint('Der neue Müllkalender fehlt', text, 'Seite öffnen', link)];
}
/** Was der gezeigten Standardseite noch fehlt, sonst bliebe ihre Fläche ohne Erklärung leer. */
async function todo(designs, signal) {
  if (remote) { // Fehlende Einstellungen lassen sich nur zu Hause ergänzen.
    const answer = await api.get('/api/photos?limit=1', { signal });
    return (answer.own ?? answer.total) ? [] : [notice({ kind: 'info', title: 'Noch keine eigenen Fotos', text: can('POST /api/photos') ? 'Schicke das erste Foto auf den Rahmen.' : 'Sobald jemand Fotos schickt, siehst du sie hier.' })];
  }
  const active = designs?.find((d) => d.active);
  const [photos, page, prefs] = await Promise.all([
    api.get('/api/photos?limit=1', { signal }),
    active && api.get(url`/api/designs/${active.id}`, { signal }),
    api.get('/api/prefs', { signal }),
  ]);
  const elements = (page?.elements || []).filter((e) => e.visible !== false);
  const where = active && `Die Seite „${shorten(active.name, 40)}“`;
  const hint = (title, text, label, href) => notice({ kind: 'info', title, text, actions: button({ label, small: true, href }) });
  return [
    !(photos.own ?? photos.total) && Object.assign(notice({ kind: 'info', title: 'Noch keine eigenen Fotos', text: 'Tippe auf „Fotos hinzufügen“. Danach zeigt der Rahmen deine Bilder.' }), { photos: true }),
    elements.some((e) => e.type === 'widget_calendar' && !e.properties?.icalUrl && !e.properties?.calendars?.some?.((c) => c?.icalUrl)) && hint('Kein Kalender verbunden', `${where} zeigt noch keine Termine.`, 'Kalender verbinden', `#seiten/${encodeURIComponent(active.id)}`),
    ...await bins(active, elements, where, hint, signal),
    !prefs.place && elements.some((e) => ['widget_weather', 'widget_forecast', 'widget_umbrella'].includes(e.type)) && hint('Kein Ort festgelegt', `${where} braucht deinen Ort für das Wetter.`, 'Ort festlegen', '#geraet'),
  ].filter(Boolean);
}

/** Wohin der Knopf unter dem Displaybild führt: in die gezeigte Seite oder zum gezeigten Foto. Das eingebaute Datumsbild hat keinen Editor. */
export function editTarget(page, designs) {
  if (remote && (!page?.photo || !can('PATCH /api/photos/{f}'))) return null;
  if (page === 'builtin') return { label: 'Eigene Seite anlegen', icon: 'plus', href: '#seiten/neu' };
  if (page?.photo) return { label: 'Dieses Foto bearbeiten', icon: 'pencil', href: `#fotos/bild/${encodeURIComponent(page.photo)}` };
  // Eine gelöschte Seite kann noch auf dem Rahmen stehen.
  if (page?.design && (!designs || designs.some((d) => d.id === page.design))) return { label: 'Diese Seite bearbeiten', icon: 'pencil', href: `#seiten/${encodeURIComponent(page.design)}` };
  return null;
}

export function pageTitle(page, designs, label) {
  if (page?.design) return designs?.find((d) => d.id === page.design)?.name || label || 'Eine Seite';
  if (page?.photo) return label ? `Foto „${shorten(label.replace(/\.\w{3,4}$/, ''), 40)}“` : 'Ein Foto';
  return 'Das heutige Datum';
}
/** Grund in einem Satz, ohne Fachwort. */
export function reasonText(reason, { plan, override } = {}) {
  const name = plan?.entries?.find((e) => e.id === reason?.entry)?.name;
  const until = override?.until ? ` bis ${dayTime(override.until)}` : '';
  switch (reason?.kind) {
    case 'override': return override?.show?.hold ? `Angehalten${until}` : `Von dir ausgesucht${until}`;
    case 'occasion': return name ? `Anlass „${name}“` : 'Ein Anlass aus deinem Plan';
    case 'weekly': return name ? `Wochenplan „${name}“` : 'Aus deinem Wochenplan';
    case 'default': return 'Deine Standardseite, solange nichts anderes geplant ist';
    default: return 'Noch nichts eingerichtet';
  }
}

function warnings(status) {
  const list = [];
  if (status.panel.state === 'error') list.push(notice({ kind: 'warning', title: 'Das Display meldet einen Fehler', text: 'Der Rahmen versucht es von selbst weiter. Hilft das nicht, zieh kurz den Netzstecker und steck ihn wieder ein.' }));
  if (!status.clock.synced) list.push(notice({ kind: 'info', title: 'Der Rahmen kennt die Uhrzeit noch nicht', text: 'Er holt sie sich aus dem Internet. Bis dahin bleibt das alte Bild stehen.' }));
  const failing = status.sources.filter((s) => s.failing_since);
  if (failing.length) list.push(notice({ kind: 'warning', title: `${failing.map((s) => s.key_label).join(', ')}: keine neuen Daten`, text: `Seit ${dayTime(failing[0].failing_since)}. Der Rahmen zeigt den letzten Stand.`, actions: button({ label: 'Seiten ansehen', small: true, href: '#seiten' }) }));
  if (status.storage.free_mb < 200) list.push(notice({ kind: 'warning', title: 'Der Speicher ist fast voll', text: 'Leere den Papierkorb, damit neue Fotos Platz haben.', actions: button({ label: 'Zum Papierkorb', small: true, href: '#fotos/papierkorb' }) }));
  return list;
}

/**
 * Verteilt die Hinweise: { above, below }. Über dem Bild steht höchstens einer, damit „Fotos hinzufügen“ am Handy ohne Scrollen zu sehen ist.
 * Was an der gezeigten Seite fehlt, geht vor, „Von unterwegs“ kommt zuletzt. Steht oben schon die Zeile „Von unterwegs“, reicht für fehlende Fotos der Platz unter dem Knopf.
 */
export function hintOrder(list, tip, line) {
  const all = [...list.filter((x) => !x.photos), ...list.filter((x) => x.photos), tip].filter(Boolean);
  return line && all[0]?.photos ? { above: null, below: all } : { above: all[0], below: all.slice(1) };
}

export async function mount(root, ctx) {
  const { signal } = ctx;
  let designs = null;
  let plan = null;
  let shownHash = null;
  let held = false;
  let watching = remote; // Anfragen und Zugang von unterwegs gibt es nur zu Hause
  let waiting = false; // erster Ladeversuch ist an der Verbindung gescheitert
  ctx.setHeader({ title: 'Jetzt auf dem Rahmen' });

  const panel = panelView({ alt: 'Aktuelles Bild auf dem Rahmen' });
  const panelProblem = h('div');
  const sign = h('div', { class: 'schild' });
  const progressLine = h('div', { class: 'schild__verlauf' });
  const alerts = h('div', { class: 'stapel' });
  const ticking = clockHint({ signal });
  const missing = h('div', { class: 'stapel' });
  const [top, line, tip] = [h('div', { class: 'stapel' }), h('div'), h('div')];
  const more = h('div', { class: 'stapel' });
  let hints = null; // bis bekannt ist, was fehlt
  const arrange = (list = hints) => { hints = list; if (!list) return; const { above, below } = hintOrder(list, tip.firstChild && tip, line.firstChild); fill(missing, above); fill(more, below); };
  const next = h('div', { class: 'naechstes' });
  const add = button({ label: 'Fotos hinzufügen', icon: 'image-plus', kind: 'main', href: '#fotos/hinzufuegen' });
  const other = button({ label: 'Etwas anderes zeigen', icon: 'shuffle', onClick: () => { choose(); } });
  const hold = button({ label: 'Bild anhalten', icon: 'pause', busy: 'Einen Moment', onClick: () => change(held ? null : { show: { hold: true } }) });

  add.hidden = !can('POST /api/photos'); other.hidden = !can('POST /api/show_now');
  hold.hidden = true; // bis bekannt ist, was gezeigt wird
  const later = section({ title: 'Als Nächstes', children: next });
  later.hidden = true;

  const change = async (override) => {
    const ok = await showNow(override, (s) => {
      fill(progressLine, notice({ kind: s.phase === 'error' ? 'error' : s.phase === 'done' ? 'success' : 'info', text: s.text }));
    }, { signal });
    if (ok) await upcoming();
  };

  const describe = (status) => {
    const { shown, override } = status;
    held = !!override;
    hold.setLabel(override ? 'Weiter nach Plan' : 'Bild anhalten');
    hold.querySelector('svg').replaceWith(icon(override ? 'play' : 'pause', { size: 20 }));
    fill(alerts, warnings(status));
    ticking.update(status);
    hold.hidden = !shown || !can('POST /api/show_now');
    later.hidden = !shown;
    if (!shown) { fill(sign, h('h2', null, 'Noch kein Bild'), h('p', null, 'Füge Fotos hinzu oder lege eine Seite an, dann zeigt der Rahmen sie.')); return; }
    const edit = editTarget(shown.page, designs);
    fill(sign, h('h2', null, pageTitle(shown.page, designs, shown.label)), h('p', null, reasonText(shown.reason, { plan, override })), h('p', { class: 'schild__zeit' }, `Zu sehen seit ${dayTime(shown.since)}`),
      edit && button(edit));
    if (shown.hash !== shownHash) {
      shownHash = shown.hash;
      panel.show('/api/shown.png', { signal, alt: `Auf dem Rahmen: ${pageTitle(shown.page, designs, shown.label)}` }).then(() => fill(panelProblem), (error) => {
        shownHash = null;
        if (!isAborted(error)) fill(panelProblem, problem(error, { title: 'Das Bild lässt sich nicht laden', retry: () => refreshStatus({ signal }) }));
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
    empty: (list) => !list.length && h('div', { class: 'stapel' }, h('p', null, 'In den nächsten 7 Tagen ist kein Wechsel geplant. Dieses Bild bleibt stehen.'), can('PUT /api/plan') && buttonRow(button({ label: 'Etwas planen', icon: 'calendar-plus', href: '#plan' }))),
    render: (list) => {
      const preview = pageImage(list[0].target, { alt: 'Vorschau des nächsten Bilds', signal });
      const caption = h('div', { class: 'naechstes__text' }, h('strong', null, dayTime(list[0].from)), h('span', null, pageTitle(list[0].target, designs, list[0].label)), h('small', null, reasonText(list[0].reason, { plan })));
      return [
        h('a', { class: 'naechstes__bild', href: '#plan' }, preview, caption),
        h('ol', { class: 'naechstes__liste' }, list.slice(1).map((x) => h('li', null, h('time', { datetime: x.from }, day(x.from) === 'heute' ? `${time(x.from)} Uhr` : dayTime(x.from)), h('span', null, pageTitle(x.target, designs, x.label))))),
      ];
    },
  });

  const choose = async () => {
    const [{ contentPicker }, { loadData }] = [await import('../plan/pick.js'), await import('../plan/store.js')];
    openDialog({
      title: 'Was soll der Rahmen zeigen?', wide: true,
      text: 'Das Bild bleibt, bis dein Plan den nächsten Wechsel vorsieht.',
      body: (d) => {
        const area = h('div');
        load(area, loadData, { signal, placeholder: () => skeleton('kacheln', 6), render: (data) => contentPicker(data, { ask: false, now: true, back: { slot: 'start', label: 'Jetzt anzeigen', park: () => d.close() }, onPick: (show) => { d.close(); change({ show }); } }) });
        return area;
      },
    });
  };
  const slides = button({ label: 'Neue Diashow', icon: 'images', busy: 'Einen Moment', onClick: async () => { const { launchSlideshow } = await import('../diashow/launch.js'); await launchSlideshow({ say: (node) => fill(progressLine, node) }); } });
  slides.hidden = remote;

  root.append(h('div', { class: 'start' },
    top,
    alerts,
    ticking,
    missing,
    line,
    h('div', { class: 'start__jetzt' }, h('div', { class: 'start__bild' }, panel, panelProblem), h('div', { class: 'start__schild' }, sign, progressLine, h('div', { class: 'start__knoepfe' }, add, slides, other, hold))),
    more,
    later));

  const stop = onStatus((status) => { if (!signal.aborted) describe(status); });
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
      if (connection.lost) fill(sign, h('h2', null, 'Kein Bild vom Rahmen'), h('p', null, 'Es erscheint, sobald der Rahmen wieder antwortet.'));
      else fill(sign, problem(status.reason, { retry: begin }));
      waiting = true;
      return;
    }
    waiting = false;
    setStatus(status.value);
    const made = way.take('start');
    if (made) change({ show: made.show });
    todo(designs, signal).then(arrange, () => arrange([])); // nur Hinweise, ohne sie geht alles
    // Zugabe: Ohne sie zeigt die Startseite trotzdem alles andere.
    if (!watching) { watching = true; import('../device/meldungen.js').then((m) => m.watch({ signal, top, line, tip, changed: () => arrange() })).catch(() => {}); }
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
