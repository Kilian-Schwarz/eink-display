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
import { dayTime, minutes, shorten } from '../core/format.js';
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
import { t, tn } from '../core/sprache.js';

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
    return row({ title: f.label, text: fixed ? t('{AT_HOME}, can only be changed there', { AT_HOME }) : AT_HOME, icon: 'house', end: fixed ? undefined : button({ label: t('Change'), small: true, onClick: () => ed.applyUndo((x) => setProps(x, { [f.key]: '', ...(type === 'widget_custom' && f.key === 'url' && { jsonPath: '' }) }), t('{field} cleared', { field: f.label })) }) });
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
      case 'every': return selectField({ ...common, value: String(p.source.everyMinutes ?? 180), options: EVERY.some((o) => o.value === String(p.source.everyMinutes ?? 180)) ? EVERY : [...EVERY, { value: String(p.source.everyMinutes), label: t('every {value}', { value: minutes(p.source.everyMinutes) }) }], onChange: (v) => change((x) => setProps(x, { source: { ...x.properties.source, everyMinutes: Number(v) } }), { redraw: true }) });
      case 'order': return choiceField({ ...common, value: p.source.order ?? 'shuffle', options: [{ value: 'shuffle', label: t('Shuffled') }, { value: 'date', label: t('By date') }, { value: 'name', label: t('By name') }], onChange: (v) => change((x) => setProps(x, { source: { ...x.properties.source, order: v } }), { redraw: true }) });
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
      hint: color ? t('The color display can’t do every minute or seconds: each change there is a whole new picture and flickers for about 22 seconds.') : undefined,
      options: [...(options.some((o) => o.value === String(value)) ? options : [...options, { value: String(value), label: t('every {value}', { value: minutes(value) }) }]), ...(type === 'widget_clock' && !color ? [{ value: 'seconds', label: t('with seconds …') }] : [])],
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
      auto && button({ label: t('Arrange automatically'), small: true, onClick: () => prop('arrange', undefined, true) }),
      larger && button({ label: t('Enlarge box'), small: true, onClick: () => change((x) => ({ ...x, ...larger }), { redraw: true }) }),
      roomy && button({ label: t('Text fills the box'), small: true, onClick: () => prop('fontFill', true, true) }),
    ].filter(Boolean) };
  };
  const fontField = (f, value, el) => {
    const known = FONT_ALIASES[value] || value || '';
    const own = ed.fonts.map((x) => ({ value: x.filename, label: x.original_name.replace(/\.(ttf|otf)$/i, '') }));
    const all = [...FONTS, ...own];
    const select = selectField({ label: f.label, value: known, options: [...(own.length ? [{ label: t('Built in'), options: FONTS }, { label: t('Uploaded'), options: own }] : FONTS), ...(all.some((o) => o.value === known) ? [] : [{ value: known, label: t('{known} (missing, the default is used)', { known }) }])], onChange: (v) => prop(f.key, v || undefined) });
    const add = button({ label: t('Upload your own font'), icon: 'upload', small: true, onClick: async () => {
      const made = await uploadFont({ sample: textOf(el), signal, use: t('Use here') });
      if (!made) return;
      ed.fonts.push(made);
      select.input.add(new Option(fontName(made), made.filename));
      if (made.used) { select.value = made.filename; prop(f.key, made.filename); }
    } });
    return h('div', { class: 'stapel' }, select, h('div', { class: 'knopfreihe' }, add));
  };
  const zones = (value) => { const list = ['Europe/Berlin', 'Europe/London', 'Europe/Istanbul', 'America/New_York', 'America/Los_Angeles', 'Asia/Dubai', 'Asia/Bangkok', 'Asia/Tokyo', 'Australia/Sydney']; const label = { 'Europe/Berlin': 'Berlin', 'Europe/London': t('London'), 'Europe/Istanbul': t('Istanbul'), 'America/New_York': t('New York'), 'America/Los_Angeles': t('Los Angeles'), 'Asia/Dubai': t('Dubai'), 'Asia/Bangkok': t('Bangkok'), 'Asia/Tokyo': t('Tokyo'), 'Australia/Sydney': t('Sydney') }; if (value && !list.includes(value)) list.push(value); return [{ value: '', label: t('Same as the frame') }, ...list.map((z) => ({ value: z, label: label[z] || z }))]; };
  const later = (load, draw) => { const slot = h('div', null, spinner(t('Loading'))); load.then((data) => { if (slot.isConnected || !signal.aborted) fill(slot, draw(data)); }, (error) => { if (error.kind !== 'aborted') fill(slot, notice({ kind: 'warning', text: error.message })); }); return slot; };
  const layoutField = (f, value, type) => later(layoutsOf(type, signal), ({ layouts: list }) => {
    const known = list.some((l) => l.id === value) ? list : [...list, { id: value, name: t('Previous look') }];
    return selectField({ label: f.label, value, options: known.map((l) => ({ value: l.id, label: l.name })), hint: list.find((l) => l.id === value)?.description, onChange: (v) => prop(f.key, v, true) });
  });
  const templateField = (f, value, type) => later(layoutsOf(type, signal), ({ placeholders }) => {
    const field = textArea({ label: f.label, rows: 2, value, hint: t('Tap a placeholder to insert it.'), onChange: (v) => prop(f.key, v) });
    const insert = (text) => { const { selectionStart: a, selectionEnd: b } = field.input; field.input.setRangeText(text, a, b, 'end'); prop(f.key, field.value); field.input.focus(); };
    return h('div', { class: 'stapel' }, field, h('div', { class: 'pages-platzhalter', role: 'group', aria: { label: t('Placeholders') } }, (f.placeholders?.(ed.selected()[0]?.properties) || placeholders).map((x) => button({ label: PLACEHOLDER[x] || x.replaceAll('%', ''), small: true, onClick: () => insert(x) }))));
  });
  const zone = () => frame.status?.clock?.timezone || 'Europe/Berlin';
  /** Schalter "Ein Foto / Wechselnde Fotos"; keins von beiden geht beim Umschalten verloren. */
  const photoField = (el) => {
    const slides = el.properties.source?.kind === 'album';
    const first = (album) => ed.context.albums.find((a) => a.id === album)?.photos[0] || ed.context.photos[0]?.filename || '';
    const kind = choiceField({ label: t('What does this box show?'), value: slides ? 'slides' : 'one', options: [{ value: 'one', label: t('One photo'), icon: 'image' }, { value: 'slides', label: t('Changing photos'), icon: 'images' }], onChange: (v) => {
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
      button({ label: file ? t('Different photo') : t('Choose photo'), icon: 'images', onClick: async () => { const p = await choosePhoto(ed.context); if (p) change((x) => setImage(x, p), { redraw: true }); } }),
      file && button({ label: t('Crop and brightness'), icon: 'crosshair', kind: 'quiet', href: `#fotos/${encodeURIComponent(file)}` }));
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
      fill(picture, p ? h('img', { src: thumb(p.filename, p.rotate), alt: '' }) : icon('images'), h('span', null, h('strong', null, p ? shorten(titleOf(p), 40) : t('No photo')),
        p && h('small', null, name && at !== state.at ? t('Preview only: photo {x1} of {length}', { x1: at + 1, length: photos.length }) : t('Up now: photo {x1} of {length}', { x1: at + 1, length: photos.length }))));
      back.hidden = !name || at === state.at;
      return at;
    };
    const turn = (step) => () => { const at = ed.peek(el.id) ? photos.findIndex((p) => p.filename === ed.peek(el.id)) : state.at; ed.setPeek(el.id, photos[(at + step + photos.length) % photos.length].filename); show(); };
    const back = button({ label: t('Back to the current photo'), small: true, kind: 'quiet', onClick: () => { ed.setPeek(el.id, null); show(); } });
    const album = sourceName(source.album, ed.context.albums);
    const { memory } = state;
    const note = slideNote(state);
    show();
    return h('div', { class: 'stapel' },
      h('div', { class: 'diashow-feld' },
        album && h('p', null, h('strong', null, album), memory ? (memory.fits ? t(', today {photos}', { photos: tn(photos.length, '{n} photo', '{n} photos') }) : '') : `, ${tn(photos.length, '{n} photo', '{n} photos')}`),
        memory && h('p', { class: 'feld__hinweis' }, daysText(memory.days)),
        picture,
        photos.length > 1 && h('p', { class: 'feld__hinweis' }, t('The next photo comes {next}. Everything else on the page stays put.', { next: dayTime(state.next) })),
        photos.length > 1 && h('div', { class: 'knopfreihe', role: 'group', aria: { label: t('Browse in the preview') } }, button({ label: t('Back'), icon: 'chevron-left', small: true, onClick: turn(-1) }), button({ label: t('Next'), icon: 'chevron-right', small: true, onClick: turn(1) })),
        back,
        photos.length > 1 && h('p', { class: 'feld__hinweis' }, t('Browsing only changes the preview. You set the crop on each photo itself.'))),
      note && notice(note),
      button({ label: t('Choose other photos'), icon: 'images', onClick: async () => {
        const made = await slideshowDialog({ title: t('Which photos should take turns?'), submit: t('Use these photos'), timing: false, empty: true, value: { album: source.album } });
        if (!made) return;
        ed.know(made);
        change((x) => setProps(x, { source: { ...x.properties.source, album: made.album }, ...(x.properties.single ? {} : { image: made.first || '' }) }), { redraw: true });
      } }),
      costNote(source.everyMinutes ?? 180));
  };
  const calendarField = (current, set) => row({ title: t('Calendar'), text: calendarLabel(current), icon: 'calendar-days', end: button({ label: current ? t('Change') : t('Connect'), small: true, onClick: async () => { const v = await chooseCalendar({ known: await knownCalendars(signal), current }); if (v) set(v); } }) });
  const calendarsField = (p) => {
    const list = calendarList(p);
    const many = list.length > 1;
    const now = () => calendarList(ed.selected()[0]?.properties);
    const edit = (fn) => (x) => setProps(x, calendarProps(fn(calendarList(x.properties))));
    const focus = (where) => requestAnimationFrame(() => document.querySelector(where)?.focus());
    const pick = async (i) => chooseCalendar({ known: await knownCalendars(signal), current: list[i]?.icalUrl, taken: now().filter((_, n) => n !== i).map((c) => c.icalUrl).filter(Boolean) });
    const address = (c, i) => row({ title: many ? t('Calendar {x1}', { x1: i + 1 }) : t('Calendar'), text: calendarLabel(c.icalUrl), icon: 'calendar-days', end: button({ label: c.icalUrl ? t('Change') : t('Connect'), small: true, onClick: async () => { const v = await pick(i); if (v) change(edit((l) => l.map((x, n) => (n === i ? { ...x, icalUrl: v } : x))), { redraw: true }); } }) });
    const add = list.length >= MOST ? h('p', { class: 'feld__hinweis' }, t('Five calendars is the most for one element.'))
      : list.some((c) => c.icalUrl) && h('div', { data: { kalender: 'dazu' } }, button({ label: t('Add another calendar'), icon: 'plus', onClick: async () => { const v = await pick(list.length); if (!v) return; change(edit((l) => addCalendar(l, v)), { redraw: true }); focus(`[data-kalender="${list.length}"] input`); } }));
    if (!many) return h('div', { class: 'stapel' }, address(list[0], 0), add);
    return h('div', { class: 'stapel' }, list.map((c, i) => {
      const mark = textField({ label: t('Short mark'), width: 'kurz', maxlength: 3, value: c.mark, hint: i ? null : t('Shown before each event from this calendar, up to 3 characters.'), onChange: (v) => change(edit((l) => l.map((x, n) => (n === i ? { ...x, mark: v.trim() } : x))), { key: `kuerzel:${i}` }) });
      const name = textField({ label: t('Name'), maxlength: 40, value: isMark(c.name) ? '' : c.name, hint: isMark(c.name) ? t('{AT_HOME}. What you write here replaces the name.', { AT_HOME }) : null, onChange: (v) => { change(edit((l) => renameCalendar(l, i, v)), { key: `kalender:${i}` }); mark.value = now()[i]?.mark ?? ''; } });
      return h('fieldset', { class: 'pages-ereignis', data: { kalender: String(i) } }, h('legend', { class: 'nur-vorlesen' }, t('Calendar {x1}', { x1: i + 1 })), address(c, i), name, mark,
        button({ label: t('Remove calendar'), icon: 'trash-2', small: true, kind: 'quiet', onClick: () => { const gone = now()[i]?.name || t('Calendar {x1}', { x1: i + 1 }); ed.applyUndo(edit((l) => l.filter((_, n) => n !== i)), t('“{gone}” removed', { gone: shorten(gone, 30) })); focus('[data-kalender="dazu"] button'); } }));
    }), add);
  };
  const placeField = (el) => {
    const state = placeState(el, ed.context.place);
    const name = el.properties.locationName;
    const home = ed.context.place;
    return h('div', { class: 'stapel' },
      row({ title: t('Place'), icon: 'map-pin', text: state === 'none' ? t('None yet, so there’s no weather') : state === 'frame' ? t('{name}, same as everywhere on the frame', { name: home.name }) : t('{x1}, only here', { x1: name || (isMark(el.properties.latitude) ? AT_HOME : `${Number(el.properties.latitude).toFixed(2)} / ${Number(el.properties.longitude).toFixed(2)}`) }), end: button({ label: state === 'none' ? t('Set') : t('Change'), small: true, onClick: async () => {
        const c = await choosePlace({ place: home, ask: !!home, signal });
        if (!c) return;
        if (c.scope === 'one') change((x) => ownPlace(x, c.place), { redraw: true }); else await ed.setFramePlace(c.place);
      } }) }),
      state === 'own' && home?.lat !== undefined && notice({ kind: 'info', text: t('The frame is in {name}. This element shows a different place.', { name: home.name }), actions: button({ label: t('Use {name}', { name: home.name }), small: true, onClick: () => change((x) => followPlace(x, home), { redraw: true }) }) }),
      state === 'none' && home?.lat !== undefined && button({ label: t('Use {name}', { name: home.name }), small: true, onClick: () => change((x) => followPlace(x, home), { redraw: true }) }));
  };
  const checkButton = (f, type) => {
    const result = h('div', { role: 'status' });
    return h('div', null, button({ label: f.label, icon: 'refresh-cw', busy: t('Loading'), onClick: async () => { fill(result); const { content } = await api.post('/api/widget_content', { type, properties: ed.selected()[0].properties, ...(remote && { page: ed.id, element: ed.selected()[0].id }) }, { signal, timeout: 30000 }); fill(result, content?.trim() ? h('div', { class: 'pages-daten' }, h('strong', null, t('This is what arrives:')), h('pre', { tabindex: '0' }, content)) : notice({ kind: 'warning', text: remote ? t('Nothing arrives. Check the details above. The frame can only reach some addresses if you enter them at home.') : t('Nothing arrives. Check the details above.') })); } }), result);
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
      const title = now.label || t('Event|countdown');
      const today = new Date(); const last = `${today.getFullYear() - 1}-${md}`;
      return { date: {}, since: { date: old.kind === 'date' && full ? full : last, unit: 'days' }, yearly: { date: md }, calendar: { icalUrl: '', match: '' }, list: { items: [old.kind === 'date' && full ? { title, date: full } : { title, date: md, yearly: true }] } };
    };
    const kind = selectField({ label: t('What should it count?'), value: target.kind, options: [{ value: 'date', label: t('Down to a day') }, { value: 'since', label: t('Up from a day') }, { value: 'yearly', label: t('Down to a day every year') }, { value: 'list', label: t('Down to the next day in a list') }, { value: 'calendar', label: t('Down to the next calendar event') }], onChange: (k) => put({ kind: k, ...start()[k] }, { ...(k === 'list' || k === 'calendar' ? { label: '' } : {}), ...(k === 'since' ? { layout: 'days_only', finishedText: '', targetDate: undefined } : target.kind === 'since' ? { layout: 'days_only', milestones: undefined, milestoneText: undefined, ...(k === 'date' ? { targetDate: `${nextDay(monthDay(cur(), null))}T00:00:00` } : {}) } : {}) }, true) });
    const year = new Date().getFullYear();
    const label = textField({ label: t('What is it counting toward?'), value: p.label ?? '', onChange: (v) => prop('label', v) });
    const parts = [kind];
    if (target.kind === 'date') {
      const save = () => { if (date.value) change((x) => setProps(x, { targetDate: `${date.value}T${time.value || '00:00'}:00` }), { key: 'targetDate' }); };
      const date = dateField({ label: t('Day'), value: read?.day || '', onChange: save });
      const time = timeField({ label: t('Time'), optional: true, value: read?.time || '', onChange: save });
      if (p.targetDate && !read) date.setError(t('The frame can’t make sense of “{targetDate}”. Choose the day again.', { targetDate: p.targetDate }));
      parts.push(label, date, time);
    } else if (target.kind === 'since') {
      parts.push(dateField({ label: t('Since when?'), hint: t('If the day is still ahead, the frame counts down to it.'), value: target.date || '', onChange: (v) => { if (v) put({ ...cur(), date: v }); } }),
        selectField({ label: t('Count in'), value: target.unit || 'days', options: UNITS, onChange: (v) => put({ ...cur(), unit: v }, {}, true) }),
        textField({ label: t('Text with it'), optional: true, hint: t('For example “together” or “smoke-free”.'), value: p.label ?? '', onChange: (v) => prop('label', v) }));
    } else if (target.kind === 'yearly') {
      parts.push(label, dateField({ label: t('Day'), hint: t('The year doesn’t matter.'), value: `${year}-${target.date}`, onChange: (v) => { if (v) put({ ...target, date: v.slice(5) }, { targetDate: `${v}T00:00:00` }); } }));
    } else if (target.kind === 'calendar') {
      parts.push(calendarField(target.icalUrl, (v) => put({ ...cur(), icalUrl: v }, {}, true)), textField({ label: t('Title contains'), value: target.match || '', hint: t('For example “vacation”. Leave empty to take the next event.'), onChange: (v) => put({ ...cur(), match: v }) }));
    } else {
      const items = target.items || [];
      const edit = (i, more, redraw) => put({ ...target, items: items.map((x, n) => { if (n === i) Object.assign(x, more); return x; }) }, {}, redraw);
      parts.push(h('div', { class: 'stapel' }, items.map((x, i) => h('fieldset', { class: 'pages-ereignis' }, h('legend', { class: 'nur-vorlesen' }, t('Event {x1}', { x1: i + 1 })),
        textField({ label: t('Event|countdown'), value: x.title, onChange: (v) => edit(i, { title: v }) }),
        dateField({ label: t('Day'), value: x.yearly ? `${year}-${x.date.slice(-5)}` : x.date, onChange: (v) => { if (v) edit(i, { date: x.yearly ? v.slice(5) : v }); } }),
        switchField({ label: t('Every year'), value: !!x.yearly, onChange: (v) => edit(i, { yearly: v, date: v ? x.date.slice(-5) : `${year}-${x.date.slice(-5)}` }, true) }),
        items.length > 1 && button({ label: t('Remove event'), icon: 'trash-2', small: true, kind: 'quiet', onClick: () => put({ ...target, items: items.filter((_, n) => n !== i) }, {}, true) }))),
      button({ label: t('Add event'), icon: 'plus', onClick: () => put({ ...target, items: [...items, { title: t('New event'), date: `${year + 1}-01-01` }] }, {}, true) })));
    }
    return h('div', { class: 'felder' }, parts);
  };

  /* --- Reiter --- */
  const contentTab = (el) => {
    const type = kindOf(el);
    const kind = ELEMENTS[type];
    if (!kind) return [notice({ kind: 'info', text: t('This kind (“{type}”) isn’t known here. You can change position and size; the rest stays as it is.', { type: el.type }) })];
    const farbe = showsTime(type, el.properties) && ed.mode() === 'color6' && notice({ kind: 'info', text: t('A color display takes a long time and flickers for every new picture. So it shows the date instead of the time, and countdowns count in days.') });
    const main = kind.fields.filter((f) => !f.more).map((f) => build(f, el));
    const more = kind.fields.filter((f) => f.more).map((f) => build(f, el)).filter(Boolean);
    const hours = shownField({ value: el.properties?.shown, onChange: (v) => prop('shown', v) });
    if (!kind.fields.length) return [h('p', null, t('A shape has no content. Set color and border under “Appearance”.')), hours];
    return [farbe, ...main, more.length > 0 && h('h3', { class: 'pages-zwischen' }, t('Used less often')), ...more, hours];
  };
  const lookTab = (el) => {
    const p = el.properties || {};
    const type = kindOf(el);
    if (hasText(type)) return TEXT_LOOK.map((f) => build(f, el));
    if (type === 'image') {
      const old = !['cover', 'contain'].includes(p.resizeMode);
      return [choiceField({ label: t('Photo in the box'), layout: 'liste', value: old ? 'old' : p.resizeMode, options: [{ value: 'cover', label: t('Fill the box'), text: t('The edges get cut off') }, { value: 'contain', label: t('Show the whole photo'), text: t('With a border if the shape doesn’t match') }, ...(old ? [{ value: 'old', label: t('As before'), text: t('The photo is stretched to the box') }] : [])], onChange: (v) => { if (v !== 'old') prop('resizeMode', v); } }),
        selectField({ label: t('Type of picture'), value: p.imageKind || 'auto', options: [{ value: 'auto', label: t('Detect automatically') }, { value: 'photo', label: t('Photo, soft transitions') }, { value: 'graphic', label: t('Drawing or logo, hard edges') }], onChange: (v) => prop('imageKind', v) }),
        numberField({ label: t('Opacity'), unit: '%', min: 10, max: 100, step: 10, value: Math.round((Number(p.opacity ?? 1)) * 100), onChange: (v) => prop('opacity', v / 100) })];
    }
    if (type === 'shape') return [colorField({ label: t('Fill'), none: true, value: p.fill ?? '#000000', onChange: (v) => prop('fill', v) }), colorField({ label: t('Border'), value: p.stroke ?? '#000000', onChange: (v) => prop('stroke', v) }), numberField({ label: t('Border width'), min: 0, max: 20, value: Number(p.strokeWidth ?? 1), unit: t('points'), onChange: (v) => prop('strokeWidth', v) }), numberField({ label: t('Rounded corners'), min: 0, max: 100, value: Number(p.rx ?? 0), unit: t('points'), onChange: (v) => change((x) => setProps(x, { rx: v, ry: v }), { key: 'rx' }) })];
    return [];
  };
  const alignButtons = (list) => {
    const canvas = ed.canvas();
    const go = (fn) => () => ed.applyList(fn);
    const many = list.length > 1;
    return h('div', { class: 'stapel' }, h('h3', null, many ? t('Align with each other') : t('Align on the page')),
      h('div', { class: 'pages-ausrichten' }, [['left', t('Left|align')], ['center', t('Center horizontally')], ['right', t('Right')], ['top', t('Top')], ['middle', t('Center vertically')], ['bottom', t('Bottom')]].map(([how, label]) => button({ label, small: true, onClick: go((l) => align(l, how, canvas)) }))),
      many && [h('h3', null, t('Even spacing')), h('div', { class: 'pages-ausrichten pages-ausrichten--zwei' }, button({ label: t('Side by side'), small: true, onClick: go((l) => distribute(l, 'x')) }), button({ label: t('Stacked'), small: true, onClick: go((l) => distribute(l, 'y')) })), list.length < 3 && h('p', { class: 'feld__hinweis' }, t('You need at least three elements for this.'))]);
  };
  const nudge = () => h('div', null, h('p', { class: 'feld__name' }, t('Move')), movePad({ onMove: ed.nudge }));
  const placeTab = (el) => {
    if (el.locked) return [notice({ kind: 'info', text: t('This element is locked so it doesn’t slip.'), actions: button({ label: t('Unlock'), icon: 'lock-open', small: true, onClick: () => ed.act('lock') }) })];
    const canvas = ed.canvas();
    const n = (key, label, min, max) => numberField({ label, min, max: Math.max(max, Math.ceil(el[key])), value: Math.round(el[key]), onChange: (v) => { if (v !== Math.round(ed.selected()[0]?.[key])) change((x) => ({ ...x, [key]: v }), { key: `lage:${key}` }); } });
    return [nudge(), h('div', { class: 'pages-zahlen' }, n('x', t('From the left'), -canvas.width, canvas.width), n('y', t('From the top'), -canvas.height, canvas.height), n('width', t('Width'), 8, canvas.width * 2), n('height', t('Height'), 1, canvas.height * 2), numberField({ label: t('Rotation in degrees'), min: 0, max: 359, value: Math.round(el.rotation || 0), onChange: (v) => change((x) => rotateTo(x, v), { key: 'lage:rotation' }) })), alignButtons([el])];
  };

  /* --- Zusammenbau --- */
  const act = (label, symbol, what, disabled) => { const b = h('button', { class: 'pages-tat', type: 'button', aria: { disabled: disabled ? 'true' : undefined }, on: { click: () => { if (!disabled) ed.act(what); } } }, icon(symbol, { size: 20 }), h('span', null, label)); return b; };
  const actions = (list) => {
    const ids = list.map((el) => el.id);
    const all = ed.elements();
    return h('div', { class: 'pages-taten', role: 'group', aria: { label: t('Actions') } },
      act(t('Copy'), 'copy', 'duplicate'), act(t('Bring forward'), 'arrow-up', 'up', !canReorder(all, ids, 'up')), act(t('Send backward'), 'arrow-down', 'down', !canReorder(all, ids, 'down')),
      act(list.every((el) => el.locked) ? t('Unlock') : t('Lock'), list.every((el) => el.locked) ? 'lock-open' : 'lock', 'lock'), act(list.every((el) => !isVisible(el)) ? t('Show|element') : t('Hide|element'), list.every((el) => !isVisible(el)) ? 'eye' : 'eye-off', 'hide'), act(t('Delete'), 'trash-2', 'remove'),
      h('button', { class: 'pages-tat pages-tat--breit', type: 'button', on: { click: () => ed.act('elsewhere') } }, t('Copy to another page')));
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
    fill(hintBox, info && (info.level === 'warning' || tab !== 'place') && notice({ kind: info.level, text: info.text(state, one), actions: help.buttons.length ? help.buttons : undefined }), help.roomy && notice({ kind: 'info', text: t('There’s plenty of room left in the box.'), actions: help.buttons }), out && notice({ kind: 'warning', text: t('Part of it is outside the page and won’t show on the frame.'), actions: button({ label: t('Bring fully onto the page'), small: true, onClick: () => change((x) => fitInside(x, ed.canvas()), { redraw: true }) }) }));
    hintBox.hidden = !hintBox.childElementCount;
  };
  const show = () => {
    const list = ed.selected();
    drawHints();
    const top = [box.scrollTop, box.querySelector('.pages-eigenschaften__felder')?.scrollTop || 0]; // bei wenig Höhe rollt das ganze Blatt
    const focusLabel = box.contains(document.activeElement) ? document.activeElement.getAttribute('aria-label') || document.activeElement.labels?.[0]?.textContent : null;
    if (!list.length) { fill(box); return; }
    const one = list.length === 1 ? list[0] : null;
    const title = one ? nameOf(one, ed.names()) : t('{length} elements selected', { length: list.length });
    const head = h('div', { class: 'pages-eigenschaften__kopf' }, h('h2', { tabindex: '-1' }, title), h('span', { class: 'pages-offen', hidden: !ed.dirty() }, t('Not saved')), iconButton({ label: t('Close selection'), icon: 'x', onClick: () => ed.select([]) }));
    let body;
    if (one) {
      const tabs = [['content', t('Content')], ['look', t('Appearance')], ['place', t('Position')]];
      const panelId = 'pages-reiter';
      const bar = h('div', { class: 'pages-reiter', role: 'tablist', aria: { label: t('Properties') }, on: { keydown: (e) => { const d = { ArrowRight: 1, ArrowLeft: -1 }[e.key]; if (!d) return; e.preventDefault(); e.stopPropagation(); const i = tabs.findIndex(([id]) => id === tab); tab = tabs[(i + d + 3) % 3][0]; show(); box.querySelector('[role=tab][aria-selected=true]').focus(); } } }, tabs.map(([id, label]) => h('button', { type: 'button', role: 'tab', id: `reiter-${id}`, tabindex: id === tab ? '0' : '-1', aria: { selected: id === tab, controls: panelId }, on: { click: () => { tab = id; show(); } } }, label)));
      body = [bar, h('div', { class: 'pages-eigenschaften__felder', id: panelId, role: 'tabpanel', aria: { labelledby: `reiter-${tab}` } }, h('div', { class: 'felder' }, hintBox, { content: contentTab, look: lookTab, place: placeTab }[tab](one)))];
    } else body = h('div', { class: 'pages-eigenschaften__felder' }, h('div', { class: 'felder' }, nudge(), alignButtons(list)));
    fill(box, head, actions(list), body);
    const area = box.querySelector('.pages-eigenschaften__felder');
    [box.scrollTop, area.scrollTop] = box.dataset.ids === list.map((el) => el.id).join() && box.dataset.tab === tab ? top : [0, 0];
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
const PLACEHOLDER = { '%HH%': t('Hour'), '%hh%': t('Hour (12)'), '%MM%': t('Minute'), '%SS%': t('Second'), '%dd%': t('Day'), '%mm%': t('Month'), '%yyyy%': t('Year'), '%WEEKDAY%': t('Weekday'), '%WEEKDAY_SHORT%': t('Mon, Tue …'), '%MONTH_NAME%': t('Month name'), '%AMPM%': 'AM/PM', '%temperature%': t('Temperature'), '%feels_like%': t('Feels like'), '%description%': t('Conditions'), '%humidity%': t('Humidity'), '%wind_speed%': t('Wind'), '%icon%': t('Icon'), '%temp_min%': t('Low'), '%temp_max%': t('High'), '%day_name%': t('Weekday'), '%next_event%': t('Next event'), '%next_time%': t('Start'), '%event_count%': t('Number'), '%headline_1%': t('Headline 1'), '%headline_2%': t('Headline 2'), '%headline_3%': t('Headline 3'), '%cpu%': t('Load'), '%memory%': t('Memory'), '%uptime%': t('Uptime'), '%hostname%': t('Device name'), '%since%': t('since … 1204 days'), '%value%': t('1204 days'), '%weeks%': t('Weeks'), '%months%': t('Months'), '%years%': t('Years'), '%months_left%': t('Months left'), '%days_left%': t('Days left'), '%start%': t('First day'), '%days%': t('Days'), '%hours%': t('hours'), '%minutes%': t('Minutes'), '%seconds%': t('Seconds'), '%total_hours%': t('All hours'), '%label%': t('Title'), '%bar%': t('Bar'), '%percent%': t('Percent'), '%current%': t('Elapsed'), '%total%': t('Total'), '%remaining%': t('Remaining'), '%period%': t('Period'), '%name%': t('Name'), '%date%': t('Date'), '%weekday%': t('Weekday'), '%state%': t('State') };
