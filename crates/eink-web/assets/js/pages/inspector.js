// Eigenschaften des ausgewählten Elements, in drei Reitern: Inhalt, Aussehen, Lage.
import { remote } from '../core/basis.js';
import { AT_HOME, isMark } from '../core/marken.js';
import { api, url } from '../core/api.js';
import { fill, h, icon } from '../core/dom.js';
import { choiceField, dateField, numberField, selectField, switchField, textArea, textField, timeField } from '../core/fields.js';
import { button, iconButton, notice, row, spinner } from '../core/ui.js';
import { costNote, slideshowDialog, styles } from '../diashow/dialog.js';
import { daysText, sourceName } from '../diashow/erinnerungen.js';
import { DEFAULTS, slideNote, slideState, toSingle, toSlides } from '../diashow/rotation.js';
import { dayTime, minutes, plural, shorten } from '../core/format.js';
import { askMinute, clockHint, secondsDialog } from '../core/seconds.js';
import { peopleRow } from '../core/people.js';
import { frame, onStatus } from '../core/status.js';
import { thumb, titleOf } from '../photos/common.js';
import { ARRANGE, ELEMENTS, EVERY, FONTS, FONT_ALIASES, STATE_TEXT, TEXT_LOOK, UNITS, defaultFont, hasText, kindOf, showsTime } from './catalog.js';
import { calendarLabel, chooseCalendar, choosePhoto, choosePlace } from './choose.js';
import { entityField } from './entity.js';
import { knownCalendars } from './data.js';
import { pickupProps } from '../core/pickups.js';
import { pickupsRow } from './tonnen.js';
import { MOST, addCalendar, calendarList, calendarProps, renameCalendar } from './kalender.js';
import { align, distribute, enlarge, fitInside, overhang, rotateTo } from './geometry.js';
import { fontName, uploadFont } from '../fonts/fonts.js';
import { canReorder, followPlace, isVisible, nameOf, nextDay, ownPlace, placeState, readTarget, setProps, setText, textOf, urlProblem } from './model.js';
import { photoProps } from './templates.js';
import { greetingField, shownField } from './gruss.js';
import { readGreeting, writeGreeting } from './tageszeit.js';
import { arrangeField, colorField, movePad } from './look.js';

const layouts = new Map();
const layoutsOf = (type, signal) => { if (!layouts.has(type)) layouts.set(type, api.get(url`/api/widget_layouts/${type}`, { signal }).catch((e) => { layouts.delete(type); throw e; })); return layouts.get(type); };
// Ein alter Ausschnitt gehört zum alten Foto.
const setImage = (el, photo) => setProps(el, { cropX: undefined, cropY: undefined, cropW: undefined, cropH: undefined, single: undefined, ...photoProps(photo) });

/** ed: siehe editor.js. Liefert { el, show(), refresh() } */
export function createInspector(ed) {
  let tab = 'content';
  const box = h('div', { class: 'pages-eigenschaften' });
  const { signal } = ed;
  /** Ändert die ausgewählten Elemente; redraw baut die Felder neu, weil andere dazukommen oder wegfallen. */
  const change = (fn, { key = null, redraw = false } = {}) => { ed.apply(fn, { key, from: redraw ? undefined : 'fields' }); };
  const prop = (key, value, redraw) => change((el) => setProps(el, { [key]: value }), { key: `prop:${key}`, redraw });

  /* --- einzelne Felder --- */
  /** Zu Hause eingetragen, unterwegs nur zu ersetzen. Welches Gerät in Home Assistant gemeint ist, lässt sich nur dort wählen. */
  const hiddenField = (f, type) => {
    const fixed = f.kind === 'entity' || (type === 'widget_custom' && f.key === 'jsonPath');
    return row({ title: f.label, text: fixed ? `${AT_HOME}, nur dort zu ändern` : AT_HOME, icon: 'house', end: fixed ? undefined : button({ label: 'Ändern', small: true, onClick: () => ed.applyUndo((x) => setProps(x, { [f.key]: '', ...(type === 'widget_custom' && f.key === 'url' && { jsonPath: '' }) }), `${f.label} geleert`) }) });
  };
  const build = (f, el) => {
    const p = el.properties || {};
    const type = kindOf(el);
    if (f.when && !f.when(p, type)) return null;
    const def = typeof f.def === 'function' ? f.def(type) : f.def;
    const value = p[f.key] ?? def;
    const set = (v, redraw) => prop(f.key, v, redraw);
    const common = { label: f.label, hint: f.hint };
    if (isMark(value) && ['url', 'text', 'entity'].includes(f.kind)) return hiddenField(f, type); // Kalender und Müll haben eigene Zeilen
    switch (f.kind) {
      case 'text': return textField({ ...common, value, onChange: (v) => set(v) });
      case 'url': { const field = textField({ ...common, type: 'url', value, onChange: (v) => set(v.trim()) }); field.input.addEventListener('change', () => field.setError(field.value.trim() ? urlProblem(field.value) : null)); return field; }
      case 'number': return numberField({ ...common, min: f.min, max: Math.max(f.max, Number(value) || 0), unit: f.unit, value: Number(value ?? defaultFont(type)) || f.min, onChange: (v) => set(v) });
      case 'switch': return switchField({ ...common, value: value === true || value === 'true', onChange: (v) => set(v, f.redraw) });
      case 'arrange': return arrangement(el, type);
      case 'flag': return switchField({ ...common, value: value === f.on || p[f.on] === true, onChange: (v) => set(v ? f.on : f.off) });
      case 'choice': return choiceField({ ...common, options: f.options, value, onChange: (v) => set(v, true) });
      case 'select': return selectField({ ...common, options: f.options.some((o) => o.value === String(value)) ? f.options : [...f.options, { value: String(value), label: String(value) }], value: String(value), onChange: (v) => set(f.number ? Number(v) : v, true) });
      case 'tick': return tickField(f, value, type);
      case 'color': return colorField({ ...common, value, none: f.none, onChange: (v) => set(v) });
      case 'font': return fontField(f, value, el);
      case 'zone': return selectField({ ...common, value: value || '', options: zones(value), onChange: (v) => set(v || undefined) });
      case 'layout': return layoutField(f, value, type);
      case 'template': return templateField(f, value, type);
      case 'greeting': return greetingField({ label: f.label, value: readGreeting(el, { quiet: ed.quiet }), quiet: ed.quiet, max: Number(p.askMax) || 0, preview: (at) => ed.setMoment(at), onChange: (g) => change((x) => writeGreeting(x, g), { key: 'words' }),
        fixed: (put) => textArea({ label: f.label, rows: 3, value: textOf(ed.selected()[0] || el), onChange: put }) });
      case 'words': return textArea({ label: f.label, rows: 3, value: textOf(el), onChange: (v) => change((x) => setText(x, v), { key: 'words' }) });
      case 'photo': return photoField(el);
      case 'every': return selectField({ ...common, value: String(p.source.everyMinutes ?? 180), options: EVERY.some((o) => o.value === String(p.source.everyMinutes ?? 180)) ? EVERY : [...EVERY, { value: String(p.source.everyMinutes), label: `alle ${minutes(p.source.everyMinutes)}` }], onChange: (v) => change((x) => setProps(x, { source: { ...x.properties.source, everyMinutes: Number(v) } }), { redraw: true }) });
      case 'order': return choiceField({ ...common, value: p.source.order ?? 'shuffle', options: [{ value: 'shuffle', label: 'Gemischt' }, { value: 'date', label: 'Nach Datum' }, { value: 'name', label: 'Nach Name' }], onChange: (v) => change((x) => setProps(x, { source: { ...x.properties.source, order: v } }), { redraw: true }) });
      case 'entity': return entityField({ value, mode: p.hassMode || 'temperature', signal, onChange: (v) => set(v) });
      case 'calendar': return calendarsField(p);
      case 'place': return placeField(el);
      case 'people': return peopleRow({ signal, onChange: () => ed.repaint() });
      case 'pickups': return pickupsRow({ signal, where: () => ({ page: ed.id, element: ed.selected()[0]?.id }), props: () => ed.selected()[0]?.properties || p, onChange: (v) => change((x) => setProps(x, pickupProps(v)), { redraw: true }) });
      case 'check': return checkButton(f, type);
      case 'target': return targetField(el);
      default: return null;
    }
  };
  /** Takt der Uhr. Jede Minute fragt nach, Sekunden sind ein Zustand des Rahmens und stehen nie auf der Seite. */
  const tickField = (f, value, type) => {
    const color = frame.status?.clock?.options?.length === 0;
    const options = f.options.filter((o) => !color || o.value !== '1' || value === 1);
    const field = selectField({
      label: f.label, value: String(value),
      hint: color ? 'Jede Minute und Sekunden gibt es auf dem Farbdisplay nicht: Jeder Wechsel ist dort ein ganzes Bild und flackert rund 22 Sekunden.' : undefined,
      options: [...(options.some((o) => o.value === String(value)) ? options : [...options, { value: String(value), label: `alle ${minutes(value)}` }]), ...(type === 'widget_clock' && !color ? [{ value: 'seconds', label: 'mit Sekunden …' }] : [])],
      onChange: async (v) => {
        if (v !== 'seconds' && (v !== '1' || value === 1)) { prop(f.key, Number(v), true); return; }
        field.value = String(value);
        if (v === '1') { if (await askMinute() && field.isConnected) prop(f.key, 1, true); } else await secondsDialog({ design: ed.id, dirty: ed.dirty() });
      },
    });
    if (type !== 'widget_clock') return field;
    const running = clockHint({ signal, seconds: true });
    const update = (status) => running.update(status?.clock?.design === ed.id ? status : null);
    let seen = false;
    const off = onStatus((status) => { seen ||= running.isConnected; if (seen && !running.isConnected) off(); else update(status); });
    signal.addEventListener('abort', off, { once: true });
    update(frame.status);
    return h('div', { class: 'stapel' }, field, running);
  };
  let arranged = null;
  const arrangement = (el, type) => {
    if (!ARRANGE[type]) return null;
    arranged = arrangeField({ names: ARRANGE[type], onChange: (v) => { prop('arrange', v === 'auto' ? undefined : v); drawArrangement(); } });
    arranged.update(ed.box(el.id)?.fitted, el.properties?.arrange || 'auto');
    return arranged;
  };
  const drawArrangement = () => { const [one, more] = ed.selected(); if (one && !more && arranged?.isConnected) arranged.update(ed.box(one.id)?.fitted, one.properties?.arrange || 'auto'); };
  /** Was hilft, wenn etwas nicht passt oder viel Platz bleibt: je ein Tippen. */
  const remedies = (el, state) => {
    const p = el.properties || {};
    const { need, used, options = [] } = state?.fitted || {};
    const small = ['shrunk', 'truncated'].includes(state?.state);
    const larger = small && need && !el.locked && enlarge(el, need, state, ed.canvas());
    const auto = small && p.arrange && options.length > 1;
    const roomy = state?.state === 'ok' && tab === 'look' && used < 30 && !p.fontFill;
    return { roomy, buttons: [
      auto && button({ label: 'Automatisch anordnen', small: true, onClick: () => prop('arrange', undefined, true) }),
      larger && button({ label: 'Feld vergrößern', small: true, onClick: () => change((x) => ({ ...x, ...larger }), { redraw: true }) }),
      roomy && button({ label: 'Schrift füllt das Feld', small: true, onClick: () => prop('fontFill', true, true) }),
    ].filter(Boolean) };
  };
  const fontField = (f, value, el) => {
    const known = FONT_ALIASES[value] || value || '';
    const own = ed.fonts.map((x) => ({ value: x.filename, label: x.original_name.replace(/\.(ttf|otf)$/i, '') }));
    const all = [...FONTS, ...own];
    const select = selectField({ label: f.label, value: known, options: [...(own.length ? [{ label: 'Eingebaut', options: FONTS }, { label: 'Hochgeladen', options: own }] : FONTS), ...(all.some((o) => o.value === known) ? [] : [{ value: known, label: `${known} (fehlt, Standard wird benutzt)` }])], onChange: (v) => prop(f.key, v || undefined) });
    const add = button({ label: 'Eigene Schrift hochladen', icon: 'upload', small: true, onClick: async () => {
      const made = await uploadFont({ sample: textOf(el), signal, use: 'Hier verwenden' });
      if (!made) return;
      ed.fonts.push(made);
      select.input.add(new Option(fontName(made), made.filename));
      if (made.used) { select.value = made.filename; prop(f.key, made.filename); }
    } });
    return h('div', { class: 'stapel' }, select, h('div', { class: 'knopfreihe' }, add));
  };
  const zones = (value) => { const list = ['Europe/Berlin', 'Europe/London', 'Europe/Istanbul', 'America/New_York', 'America/Los_Angeles', 'Asia/Dubai', 'Asia/Bangkok', 'Asia/Tokyo', 'Australia/Sydney']; const label = { 'Europe/Berlin': 'Berlin', 'Europe/London': 'London', 'Europe/Istanbul': 'Istanbul', 'America/New_York': 'New York', 'America/Los_Angeles': 'Los Angeles', 'Asia/Dubai': 'Dubai', 'Asia/Bangkok': 'Bangkok', 'Asia/Tokyo': 'Tokio', 'Australia/Sydney': 'Sydney' }; if (value && !list.includes(value)) list.push(value); return [{ value: '', label: 'Wie der Rahmen' }, ...list.map((z) => ({ value: z, label: label[z] || z }))]; };
  const later = (load, draw) => { const slot = h('div', null, spinner('Wird geladen')); load.then((data) => { if (slot.isConnected || !signal.aborted) fill(slot, draw(data)); }, (error) => { if (error.kind !== 'aborted') fill(slot, notice({ kind: 'warning', text: error.message })); }); return slot; };
  const layoutField = (f, value, type) => later(layoutsOf(type, signal), ({ layouts: list }) => {
    const known = list.some((l) => l.id === value) ? list : [...list, { id: value, name: 'Bisherige Darstellung' }];
    return selectField({ label: f.label, value, options: known.map((l) => ({ value: l.id, label: l.name })), hint: list.find((l) => l.id === value)?.description, onChange: (v) => prop(f.key, v, true) });
  });
  const templateField = (f, value, type) => later(layoutsOf(type, signal), ({ placeholders }) => {
    const field = textArea({ label: f.label, rows: 2, value, hint: 'Tippe auf einen Platzhalter, um ihn einzufügen.', onChange: (v) => prop(f.key, v) });
    const insert = (text) => { const { selectionStart: a, selectionEnd: b } = field.input; field.input.setRangeText(text, a, b, 'end'); prop(f.key, field.value); field.input.focus(); };
    return h('div', { class: 'stapel' }, field, h('div', { class: 'pages-platzhalter', role: 'group', aria: { label: 'Platzhalter' } }, (f.placeholders?.(ed.selected()[0]?.properties) || placeholders).map((x) => button({ label: PLACEHOLDER[x] || x.replaceAll('%', ''), small: true, onClick: () => insert(x) }))));
  });
  const zone = () => frame.status?.clock?.timezone || 'Europe/Berlin';
  /** Schalter "Ein Foto / Wechselnde Fotos"; keins von beiden geht beim Umschalten verloren. */
  const photoField = (el) => {
    const slides = el.properties.source?.kind === 'album';
    const first = (album) => ed.context.albums.find((a) => a.id === album)?.photos[0] || ed.context.photos[0]?.filename || '';
    const kind = choiceField({ label: 'Was zeigt dieses Feld?', value: slides ? 'slides' : 'one', options: [{ value: 'one', label: 'Ein Foto', icon: 'image' }, { value: 'slides', label: 'Wechselnde Fotos', icon: 'images' }], onChange: (v) => {
      const now = ed.selected()[0];
      if (v === 'one') { const shown = slideState(now, ed.elements(), ed.context, zone()).photo?.filename; change((x) => toSingle(x, shown), { redraw: true }); return; }
      const source = now.properties.slides || { kind: 'album', album: DEFAULTS.album, everyMinutes: DEFAULTS.every, order: DEFAULTS.order };
      change((x) => toSlides(x, source, first(source.album)), { redraw: true });
    } });
    return h('div', { class: 'stapel' }, kind, slides ? slidesField(el) : singleField(el));
  };
  const singleField = (el) => {
    const { image, src } = el.properties;
    const file = image || src;
    return h('div', { class: 'stapel' }, h('div', { class: 'pages-foto' }, file ? h('img', { src: thumb(file), alt: '', on: { error: (e) => e.target.replaceWith(icon('image')) } }) : icon('image'), h('span', null, nameOf(el, ed.names()))),
      button({ label: file ? 'Anderes Foto' : 'Foto aussuchen', icon: 'images', onClick: async () => { const p = await choosePhoto(ed.context); if (p) change((x) => setImage(x, p), { redraw: true }); } }),
      file && button({ label: 'Ausschnitt und Helligkeit', icon: 'crosshair', kind: 'quiet', href: `#fotos/${encodeURIComponent(file)}` }));
  };
  /** Was läuft, wann es weitergeht, und Blättern nur in der Vorschau. */
  const slidesField = (el) => {
    styles().catch(() => {});
    const { source } = el.properties;
    const state = slideState(el, ed.elements(), ed.context, zone());
    const { photos } = state;
    const picture = h('div', { class: 'diashow-feld__jetzt', role: 'status' });
    const show = () => {
      const name = ed.peek(el.id);
      const at = name ? photos.findIndex((p) => p.filename === name) : state.at;
      const p = photos[at];
      fill(picture, p ? h('img', { src: thumb(p.filename, p.rotate), alt: '' }) : icon('images'), h('span', null, h('strong', null, p ? shorten(titleOf(p), 40) : 'Kein Foto'),
        p && h('small', null, name && at !== state.at ? `Nur zur Ansicht: Foto ${at + 1} von ${photos.length}` : `Jetzt dran: Foto ${at + 1} von ${photos.length}`)));
      back.hidden = !name || at === state.at;
      return at;
    };
    const turn = (step) => () => { const at = ed.peek(el.id) ? photos.findIndex((p) => p.filename === ed.peek(el.id)) : state.at; ed.setPeek(el.id, photos[(at + step + photos.length) % photos.length].filename); show(); };
    const back = button({ label: 'Zurück zum aktuellen Foto', small: true, kind: 'quiet', onClick: () => { ed.setPeek(el.id, null); show(); } });
    const album = sourceName(source.album, ed.context.albums);
    const { memory } = state;
    const note = slideNote(state);
    show();
    return h('div', { class: 'stapel' },
      h('div', { class: 'diashow-feld' },
        album && h('p', null, h('strong', null, album), memory ? (memory.fits ? `, heute ${plural(photos.length, 'Foto', 'Fotos')}` : '') : `, ${plural(photos.length, 'Foto', 'Fotos')}`),
        memory && h('p', { class: 'feld__hinweis' }, daysText(memory.days)),
        picture,
        photos.length > 1 && h('p', { class: 'feld__hinweis' }, `Das nächste Foto kommt ${dayTime(state.next)}. Alles andere auf der Seite bleibt stehen.`),
        photos.length > 1 && h('div', { class: 'knopfreihe', role: 'group', aria: { label: 'In der Vorschau blättern' } }, button({ label: 'Zurück', icon: 'chevron-left', small: true, onClick: turn(-1) }), button({ label: 'Weiter', icon: 'chevron-right', small: true, onClick: turn(1) })),
        back,
        photos.length > 1 && h('p', { class: 'feld__hinweis' }, 'Blättern ändert nur die Vorschau. Den Ausschnitt stellst du beim jeweiligen Foto ein.')),
      note && notice(note),
      button({ label: 'Andere Fotos wählen', icon: 'images', onClick: async () => {
        const made = await slideshowDialog({ title: 'Welche Fotos wechseln sich ab?', submit: 'Fotos übernehmen', timing: false, empty: true, value: { album: source.album } });
        if (!made) return;
        ed.know(made);
        change((x) => setProps(x, { source: { ...x.properties.source, album: made.album }, ...(x.properties.single ? {} : { image: made.first || '' }) }), { redraw: true });
      } }),
      costNote(source.everyMinutes ?? 180));
  };
  const calendarField = (current, set) => row({ title: 'Kalender', text: calendarLabel(current), icon: 'calendar-days', end: button({ label: current ? 'Ändern' : 'Verbinden', small: true, onClick: async () => { const v = await chooseCalendar({ known: await knownCalendars(signal), current }); if (v) set(v); } }) });
  const calendarsField = (p) => {
    const list = calendarList(p);
    const many = list.length > 1;
    const now = () => calendarList(ed.selected()[0]?.properties);
    const edit = (fn) => (x) => setProps(x, calendarProps(fn(calendarList(x.properties))));
    const focus = (where) => requestAnimationFrame(() => document.querySelector(where)?.focus());
    const pick = async (i) => chooseCalendar({ known: await knownCalendars(signal), current: list[i]?.icalUrl, taken: now().filter((_, n) => n !== i).map((c) => c.icalUrl).filter(Boolean) });
    const address = (c, i) => row({ title: many ? `Kalender ${i + 1}` : 'Kalender', text: calendarLabel(c.icalUrl), icon: 'calendar-days', end: button({ label: c.icalUrl ? 'Ändern' : 'Verbinden', small: true, onClick: async () => { const v = await pick(i); if (v) change(edit((l) => l.map((x, n) => (n === i ? { ...x, icalUrl: v } : x))), { redraw: true }); } }) });
    const add = list.length >= MOST ? h('p', { class: 'feld__hinweis' }, 'Fünf Kalender sind das Höchste für ein Element.')
      : list.some((c) => c.icalUrl) && h('div', { data: { kalender: 'dazu' } }, button({ label: 'Weiteren Kalender hinzufügen', icon: 'plus', onClick: async () => { const v = await pick(list.length); if (!v) return; change(edit((l) => addCalendar(l, v)), { redraw: true }); focus(`[data-kalender="${list.length}"] input`); } }));
    if (!many) return h('div', { class: 'stapel' }, address(list[0], 0), add);
    return h('div', { class: 'stapel' }, list.map((c, i) => {
      const mark = textField({ label: 'Kürzel', width: 'kurz', maxlength: 3, value: c.mark, hint: i ? null : 'Steht vor jedem Termin aus diesem Kalender, höchstens 3 Zeichen.', onChange: (v) => change(edit((l) => l.map((x, n) => (n === i ? { ...x, mark: v.trim() } : x))), { key: `kuerzel:${i}` }) });
      const name = textField({ label: 'Name', maxlength: 40, value: isMark(c.name) ? '' : c.name, hint: isMark(c.name) ? `${AT_HOME}. Was du hier schreibst, ersetzt den Namen.` : null, onChange: (v) => { change(edit((l) => renameCalendar(l, i, v)), { key: `kalender:${i}` }); mark.value = now()[i]?.mark ?? ''; } });
      return h('fieldset', { class: 'pages-ereignis', data: { kalender: String(i) } }, h('legend', { class: 'nur-vorlesen' }, `Kalender ${i + 1}`), address(c, i), name, mark,
        button({ label: 'Kalender entfernen', icon: 'trash-2', small: true, kind: 'quiet', onClick: () => { const gone = now()[i]?.name || `Kalender ${i + 1}`; ed.applyUndo(edit((l) => l.filter((_, n) => n !== i)), `„${shorten(gone, 30)}“ entfernt`); focus('[data-kalender="dazu"] button'); } }));
    }), add);
  };
  const placeField = (el) => {
    const state = placeState(el, ed.context.place);
    const name = el.properties.locationName;
    const home = ed.context.place;
    return h('div', { class: 'stapel' },
      row({ title: 'Ort', icon: 'map-pin', text: state === 'none' ? 'Noch keiner, darum fehlt das Wetter' : state === 'frame' ? `${home.name}, wie überall auf dem Rahmen` : `${name || (isMark(el.properties.latitude) ? AT_HOME : `${Number(el.properties.latitude).toFixed(2)} / ${Number(el.properties.longitude).toFixed(2)}`)}, nur hier`, end: button({ label: state === 'none' ? 'Festlegen' : 'Ändern', small: true, onClick: async () => {
        const c = await choosePlace({ place: home, ask: !!home, signal });
        if (!c) return;
        if (c.scope === 'one') change((x) => ownPlace(x, c.place), { redraw: true }); else await ed.setFramePlace(c.place);
      } }) }),
      state === 'own' && home?.lat !== undefined && notice({ kind: 'info', text: `Der Rahmen steht in ${home.name}. Dieses Element zeigt einen anderen Ort.`, actions: button({ label: `${home.name} nehmen`, small: true, onClick: () => change((x) => followPlace(x, home), { redraw: true }) }) }),
      state === 'none' && home?.lat !== undefined && button({ label: `${home.name} nehmen`, small: true, onClick: () => change((x) => followPlace(x, home), { redraw: true }) }));
  };
  const checkButton = (f, type) => {
    const result = h('div', { role: 'status' });
    return h('div', null, button({ label: f.label, icon: 'refresh-cw', busy: 'Wird geladen', onClick: async () => { fill(result); const { content } = await api.post('/api/widget_content', { type, properties: ed.selected()[0].properties, ...(remote && { page: ed.id, element: ed.selected()[0].id }) }, { signal, timeout: 30000 }); fill(result, content?.trim() ? h('div', { class: 'pages-daten' }, h('strong', null, 'Das kommt an:'), h('pre', { tabindex: '0' }, content)) : notice({ kind: 'warning', text: `Es kommt nichts an. Prüfe die Angaben darüber.${remote ? ' Manche Adressen erreicht der Rahmen nur, wenn du sie zu Hause einträgst.' : ''}` })); } }), result);
  };
  const targetField = (el) => {
    const p = el.properties;
    const target = p.target || { kind: 'date' };
    const cur = () => ed.selected()[0]?.properties.target || target;
    const put = (next, extra, redraw) => change((x) => setProps(x, { target: { ...next }, ...extra }), { key: 'target', redraw });
    const read = readTarget(p.targetDate);
    const monthDay = (old, full) => (old.kind === 'yearly' ? old.date : old.kind === 'since' && old.date ? old.date.slice(5) : full ? full.slice(5) : '12-24');
    // Beim Wechsel der Art geht der eingestellte Tag nicht verloren.
    const start = () => {
      const now = ed.selected()[0].properties;
      const old = cur();
      const full = readTarget(now.targetDate)?.day;
      const md = monthDay(old, full);
      const title = now.label || 'Ereignis';
      const today = new Date(); const last = `${today.getFullYear() - 1}-${md}`;
      return { date: {}, since: { date: old.kind === 'date' && full ? full : last, unit: 'days' }, yearly: { date: md }, calendar: { icalUrl: '', match: '' }, list: { items: [old.kind === 'date' && full ? { title, date: full } : { title, date: md, yearly: true }] } };
    };
    const kind = selectField({ label: 'Was wird gezählt?', value: target.kind, options: [{ value: 'date', label: 'Bis zu einem Tag' }, { value: 'since', label: 'Seit einem Tag' }, { value: 'yearly', label: 'Bis zu einem Tag in jedem Jahr' }, { value: 'list', label: 'Bis zum nächsten Tag einer Liste' }, { value: 'calendar', label: 'Bis zum nächsten Termin im Kalender' }], onChange: (k) => put({ kind: k, ...start()[k] }, { ...(k === 'list' || k === 'calendar' ? { label: '' } : {}), ...(k === 'since' ? { layout: 'days_only', finishedText: '', targetDate: undefined } : target.kind === 'since' ? { layout: 'days_only', milestones: undefined, milestoneText: undefined, ...(k === 'date' ? { targetDate: `${nextDay(monthDay(cur(), null))}T00:00:00` } : {}) } : {}) }, true) });
    const year = new Date().getFullYear();
    const label = textField({ label: 'Worauf zählt er?', value: p.label ?? '', onChange: (v) => prop('label', v) });
    const parts = [kind];
    if (target.kind === 'date') {
      const save = () => { if (date.value) change((x) => setProps(x, { targetDate: `${date.value}T${time.value || '00:00'}:00` }), { key: 'targetDate' }); };
      const date = dateField({ label: 'Tag', value: read?.day || '', onChange: save });
      const time = timeField({ label: 'Uhrzeit', optional: true, value: read?.time || '', onChange: save });
      if (p.targetDate && !read) date.setError(`Mit „${p.targetDate}“ kann der Rahmen nichts anfangen. Wähle den Tag neu.`);
      parts.push(label, date, time);
    } else if (target.kind === 'since') {
      parts.push(dateField({ label: 'Seit wann?', hint: 'Liegt der Tag noch vor dir, zählt der Rahmen bis dahin hinunter.', value: target.date || '', onChange: (v) => { if (v) put({ ...cur(), date: v }); } }),
        selectField({ label: 'Zählen in', value: target.unit || 'days', options: UNITS, onChange: (v) => put({ ...cur(), unit: v }, {}, true) }),
        textField({ label: 'Text dazu', optional: true, hint: 'Zum Beispiel „zusammen“ oder „ohne Zigarette“.', value: p.label ?? '', onChange: (v) => prop('label', v) }));
    } else if (target.kind === 'yearly') {
      parts.push(label, dateField({ label: 'Tag', hint: 'Das Jahr spielt keine Rolle.', value: `${year}-${target.date}`, onChange: (v) => { if (v) put({ ...target, date: v.slice(5) }, { targetDate: `${v}T00:00:00` }); } }));
    } else if (target.kind === 'calendar') {
      parts.push(calendarField(target.icalUrl, (v) => put({ ...cur(), icalUrl: v }, {}, true)), textField({ label: 'Titel enthält', value: target.match || '', hint: 'Zum Beispiel „Urlaub“. Leer nimmt den nächsten Termin.', onChange: (v) => put({ ...cur(), match: v }) }));
    } else {
      const items = target.items || [];
      const edit = (i, more, redraw) => put({ ...target, items: items.map((x, n) => { if (n === i) Object.assign(x, more); return x; }) }, {}, redraw);
      parts.push(h('div', { class: 'stapel' }, items.map((x, i) => h('fieldset', { class: 'pages-ereignis' }, h('legend', { class: 'nur-vorlesen' }, `Ereignis ${i + 1}`),
        textField({ label: 'Ereignis', value: x.title, onChange: (v) => edit(i, { title: v }) }),
        dateField({ label: 'Tag', value: x.yearly ? `${year}-${x.date.slice(-5)}` : x.date, onChange: (v) => { if (v) edit(i, { date: x.yearly ? v.slice(5) : v }); } }),
        switchField({ label: 'Jedes Jahr', value: !!x.yearly, onChange: (v) => edit(i, { yearly: v, date: v ? x.date.slice(-5) : `${year}-${x.date.slice(-5)}` }, true) }),
        items.length > 1 && button({ label: 'Ereignis entfernen', icon: 'trash-2', small: true, kind: 'quiet', onClick: () => put({ ...target, items: items.filter((_, n) => n !== i) }, {}, true) }))),
      button({ label: 'Ereignis hinzufügen', icon: 'plus', onClick: () => put({ ...target, items: [...items, { title: 'Neues Ereignis', date: `${year + 1}-01-01` }] }, {}, true) })));
    }
    return h('div', { class: 'felder' }, parts);
  };

  /* --- Reiter --- */
  const contentTab = (el) => {
    const type = kindOf(el);
    const kind = ELEMENTS[type];
    if (!kind) return [notice({ kind: 'info', text: `Diese Art („${el.type}“) kennt die Oberfläche nicht. Lage und Größe kannst du ändern, der Rest bleibt, wie er ist.` })];
    const farbe = showsTime(type, el.properties) && ed.mode() === 'color6' && notice({ kind: 'info', text: 'Ein Farbdisplay braucht für jedes neue Bild lange und flackert dabei. Darum steht dort statt der Uhrzeit das Datum, und ein Countdown zählt in Tagen.' });
    const main = kind.fields.filter((f) => !f.more).map((f) => build(f, el));
    const more = kind.fields.filter((f) => f.more).map((f) => build(f, el)).filter(Boolean);
    const hours = shownField({ value: el.properties?.shown, onChange: (v) => prop('shown', v) });
    if (!kind.fields.length) return [h('p', null, 'Eine Fläche hat keinen Inhalt. Farbe und Rand stellst du unter „Aussehen“ ein.'), hours];
    return [farbe, ...main, more.length > 0 && h('h3', { class: 'pages-zwischen' }, 'Seltener gebraucht'), ...more, hours];
  };
  const lookTab = (el) => {
    const p = el.properties || {};
    const type = kindOf(el);
    if (hasText(type)) return TEXT_LOOK.map((f) => build(f, el));
    if (type === 'image') {
      const old = !['cover', 'contain'].includes(p.resizeMode);
      return [choiceField({ label: 'Foto im Feld', layout: 'liste', value: old ? 'old' : p.resizeMode, options: [{ value: 'cover', label: 'Feld füllen', text: 'Ränder werden abgeschnitten' }, { value: 'contain', label: 'Ganzes Foto zeigen', text: 'Mit Rand, wenn das Format nicht passt' }, ...(old ? [{ value: 'old', label: 'Wie bisher', text: 'Das Foto wird auf das Feld gestreckt' }] : [])], onChange: (v) => { if (v !== 'old') prop('resizeMode', v); } }),
        selectField({ label: 'Art des Bilds', value: p.imageKind || 'auto', options: [{ value: 'auto', label: 'Automatisch erkennen' }, { value: 'photo', label: 'Foto, weiche Übergänge' }, { value: 'graphic', label: 'Zeichnung oder Logo, harte Kanten' }], onChange: (v) => prop('imageKind', v) }),
        numberField({ label: 'Deckkraft', unit: '%', min: 10, max: 100, step: 10, value: Math.round((Number(p.opacity ?? 1)) * 100), onChange: (v) => prop('opacity', v / 100) })];
    }
    if (type === 'shape') return [colorField({ label: 'Füllung', none: true, value: p.fill ?? '#000000', onChange: (v) => prop('fill', v) }), colorField({ label: 'Rand', value: p.stroke ?? '#000000', onChange: (v) => prop('stroke', v) }), numberField({ label: 'Randbreite', min: 0, max: 20, value: Number(p.strokeWidth ?? 1), unit: 'Punkte', onChange: (v) => prop('strokeWidth', v) }), numberField({ label: 'Runde Ecken', min: 0, max: 100, value: Number(p.rx ?? 0), unit: 'Punkte', onChange: (v) => change((x) => setProps(x, { rx: v, ry: v }), { key: 'rx' }) })];
    return [];
  };
  const alignButtons = (list) => {
    const canvas = ed.canvas();
    const go = (fn) => () => ed.applyList(fn);
    const many = list.length > 1;
    return h('div', { class: 'stapel' }, h('h3', null, many ? 'Aneinander ausrichten' : 'Auf der Seite ausrichten'),
      h('div', { class: 'pages-ausrichten' }, [['left', 'Links'], ['center', 'Waagerecht mittig'], ['right', 'Rechts'], ['top', 'Oben'], ['middle', 'Senkrecht mittig'], ['bottom', 'Unten']].map(([how, label]) => button({ label, small: true, onClick: go((l) => align(l, how, canvas)) }))),
      many && [h('h3', null, 'Gleiche Abstände'), h('div', { class: 'pages-ausrichten pages-ausrichten--zwei' }, button({ label: 'Nebeneinander', small: true, onClick: go((l) => distribute(l, 'x')) }), button({ label: 'Untereinander', small: true, onClick: go((l) => distribute(l, 'y')) })), list.length < 3 && h('p', { class: 'feld__hinweis' }, 'Dafür brauchst du mindestens drei Elemente.')]);
  };
  const nudge = () => h('div', null, h('p', { class: 'feld__name' }, 'Verschieben'), movePad({ onMove: ed.nudge }));
  const placeTab = (el) => {
    if (el.locked) return [notice({ kind: 'info', text: 'Dieses Element ist gesperrt, damit es nicht verrutscht.', actions: button({ label: 'Entsperren', icon: 'lock-open', small: true, onClick: () => ed.act('lock') }) })];
    const canvas = ed.canvas();
    const n = (key, label, min, max) => numberField({ label, min, max: Math.max(max, Math.ceil(el[key])), value: Math.round(el[key]), onChange: (v) => { if (v !== Math.round(ed.selected()[0]?.[key])) change((x) => ({ ...x, [key]: v }), { key: `lage:${key}` }); } });
    return [nudge(), h('div', { class: 'pages-zahlen' }, n('x', 'Von links', -canvas.width, canvas.width), n('y', 'Von oben', -canvas.height, canvas.height), n('width', 'Breite', 8, canvas.width * 2), n('height', 'Höhe', 1, canvas.height * 2), numberField({ label: 'Drehung in Grad', min: 0, max: 359, value: Math.round(el.rotation || 0), onChange: (v) => change((x) => rotateTo(x, v), { key: 'lage:rotation' }) })), alignButtons([el])];
  };

  /* --- Zusammenbau --- */
  const act = (label, symbol, what, disabled) => { const b = h('button', { class: 'pages-tat', type: 'button', aria: { disabled: disabled ? 'true' : undefined }, on: { click: () => { if (!disabled) ed.act(what); } } }, icon(symbol, { size: 20 }), h('span', null, label)); return b; };
  const actions = (list) => {
    const ids = list.map((el) => el.id);
    const all = ed.elements();
    return h('div', { class: 'pages-taten', role: 'group', aria: { label: 'Aktionen' } },
      act('Kopieren', 'copy', 'duplicate'), act('Nach vorn', 'arrow-up', 'up', !canReorder(all, ids, 'up')), act('Nach hinten', 'arrow-down', 'down', !canReorder(all, ids, 'down')),
      act(list.every((el) => el.locked) ? 'Entsperren' : 'Sperren', list.every((el) => el.locked) ? 'lock-open' : 'lock', 'lock'), act(list.every((el) => !isVisible(el)) ? 'Einblenden' : 'Ausblenden', list.every((el) => !isVisible(el)) ? 'eye' : 'eye-off', 'hide'), act('Löschen', 'trash-2', 'remove'),
      h('button', { class: 'pages-tat pages-tat--breit', type: 'button', on: { click: () => ed.act('elsewhere') } }, 'Auf andere Seite kopieren'));
  };
  const hintBox = h('div', { class: 'stapel' });
  const drawHints = () => {
    const [one, more] = ed.selected();
    if (!one || more) return;
    const state = ed.box(one.id);
    const info = state && STATE_TEXT[state.state];
    const out = isVisible(one) && overhang(one, ed.canvas());
    const help = remedies(one, state);
    const key = JSON.stringify([one.id, info?.text(state, one), state?.state, state?.font_size, state?.fitted, one.properties?.arrange, one.width, one.height, !!out, tab]);
    if (hintBox.dataset.key === key) return;
    hintBox.dataset.key = key;
    fill(hintBox, info && (info.level === 'warning' || tab !== 'place') && notice({ kind: info.level, text: info.text(state, one), actions: help.buttons.length ? help.buttons : undefined }), help.roomy && notice({ kind: 'info', text: 'Im Feld ist noch viel Platz.', actions: help.buttons }), out && notice({ kind: 'warning', text: 'Ein Teil liegt außerhalb der Seite und ist auf dem Rahmen nicht zu sehen.', actions: button({ label: 'Ganz auf die Seite holen', small: true, onClick: () => change((x) => fitInside(x, ed.canvas()), { redraw: true }) }) }));
    hintBox.hidden = !hintBox.childElementCount;
  };
  const show = () => {
    const list = ed.selected();
    drawHints();
    const top = box.querySelector('.pages-eigenschaften__felder')?.scrollTop || 0;
    const focusLabel = box.contains(document.activeElement) ? document.activeElement.getAttribute('aria-label') || document.activeElement.labels?.[0]?.textContent : null;
    if (!list.length) { fill(box); return; }
    const one = list.length === 1 ? list[0] : null;
    const title = one ? nameOf(one, ed.names()) : `${list.length} Elemente ausgewählt`;
    const head = h('div', { class: 'pages-eigenschaften__kopf' }, h('h2', { tabindex: '-1' }, title), h('span', { class: 'pages-offen', hidden: !ed.dirty() }, 'Nicht gespeichert'), iconButton({ label: 'Auswahl schließen', icon: 'x', onClick: () => ed.select([]) }));
    let body;
    if (one) {
      const tabs = [['content', 'Inhalt'], ['look', 'Aussehen'], ['place', 'Lage']];
      const panelId = 'pages-reiter';
      const bar = h('div', { class: 'pages-reiter', role: 'tablist', aria: { label: 'Eigenschaften' }, on: { keydown: (e) => { const d = { ArrowRight: 1, ArrowLeft: -1 }[e.key]; if (!d) return; e.preventDefault(); e.stopPropagation(); const i = tabs.findIndex(([id]) => id === tab); tab = tabs[(i + d + 3) % 3][0]; show(); box.querySelector('[role=tab][aria-selected=true]').focus(); } } }, tabs.map(([id, label]) => h('button', { type: 'button', role: 'tab', id: `reiter-${id}`, tabindex: id === tab ? '0' : '-1', aria: { selected: id === tab, controls: panelId }, on: { click: () => { tab = id; show(); } } }, label)));
      body = [bar, h('div', { class: 'pages-eigenschaften__felder', id: panelId, role: 'tabpanel', aria: { labelledby: `reiter-${tab}` } }, h('div', { class: 'felder' }, hintBox, { content: contentTab, look: lookTab, place: placeTab }[tab](one)))];
    } else body = h('div', { class: 'pages-eigenschaften__felder' }, h('div', { class: 'felder' }, nudge(), alignButtons(list)));
    fill(box, head, actions(list), body);
    const area = box.querySelector('.pages-eigenschaften__felder');
    if (box.dataset.ids === list.map((el) => el.id).join() && box.dataset.tab === tab) area.scrollTop = top;
    box.dataset.ids = list.map((el) => el.id).join();
    box.dataset.tab = tab;
    if (focusLabel) [...box.querySelectorAll('button, input, select, textarea')].find((x) => (x.getAttribute('aria-label') || x.labels?.[0]?.textContent || x.textContent) === focusLabel)?.focus({ preventScroll: true });
  };
  return {
    el: box, show,
    openText() { tab = 'content'; show(); const field = box.querySelector('textarea, .pages-eigenschaften__felder input'); field?.focus(); field?.select?.(); },
    openTab(id) { tab = id; },
    /** Nach Änderungen aus den Feldern: Hinweise und Marke nachführen, Felder stehen lassen. */
    follow() { drawHints(); drawArrangement(); const mark = box.querySelector('.pages-offen'); if (mark) mark.hidden = !ed.dirty(); },
  };
}
const PLACEHOLDER = { '%HH%': 'Stunde', '%hh%': 'Stunde (12)', '%MM%': 'Minute', '%SS%': 'Sekunde', '%dd%': 'Tag', '%mm%': 'Monat', '%yyyy%': 'Jahr', '%WEEKDAY%': 'Wochentag', '%WEEKDAY_SHORT%': 'Mo, Di …', '%MONTH_NAME%': 'Monatsname', '%AMPM%': 'AM/PM', '%temperature%': 'Temperatur', '%feels_like%': 'Gefühlt', '%description%': 'Wetterlage', '%humidity%': 'Luftfeuchte', '%wind_speed%': 'Wind', '%icon%': 'Symbol', '%temp_min%': 'Tiefstwert', '%temp_max%': 'Höchstwert', '%day_name%': 'Wochentag', '%next_event%': 'Nächster Termin', '%next_time%': 'Beginn', '%event_count%': 'Anzahl', '%headline_1%': 'Schlagzeile 1', '%headline_2%': 'Schlagzeile 2', '%headline_3%': 'Schlagzeile 3', '%cpu%': 'Auslastung', '%memory%': 'Speicher', '%uptime%': 'Laufzeit', '%hostname%': 'Gerätename', '%since%': 'seit … 1204 Tagen', '%value%': '1204 Tage', '%weeks%': 'Wochen', '%months%': 'Monate', '%years%': 'Jahre', '%months_left%': 'Monate übrig', '%days_left%': 'Tage übrig', '%start%': 'Erster Tag', '%days%': 'Tage', '%hours%': 'Stunden', '%minutes%': 'Minuten', '%seconds%': 'Sekunden', '%total_hours%': 'Alle Stunden', '%label%': 'Titel', '%bar%': 'Balken', '%percent%': 'Prozent', '%current%': 'Vergangen', '%total%': 'Gesamt', '%remaining%': 'Übrig', '%period%': 'Zeitraum', '%name%': 'Name', '%date%': 'Datum', '%weekday%': 'Wochentag', '%state%': 'Bundesland' };
