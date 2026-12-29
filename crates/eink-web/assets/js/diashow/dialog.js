// "Diashow anlegen": Fotos, Wechsel, Reihenfolge auf einem Blatt. Ein Album entsteht dabei von selbst.
import { api } from '../core/api.js';
import { fill, h, icon, loadCss } from '../core/dom.js';
import { choiceField, selectField, switchField, textField } from '../core/fields.js';
import { frame } from '../core/status.js';
import { autoLoad, button, confirmDialog, load, notice, openDialog, skeleton } from '../core/ui.js';
import { allPhotos, thumb, titleOf } from '../photos/common.js';
import { photoSource } from '../photos/source.js';
import { add, uploading, uploadPanel } from '../photos/upload.js';
import { canRemember, daysText, memoriesId, memoriesOf, memoryDays } from './erinnerungen.js';
import { mosaic } from './mosaic.js';
import { ALL, DEFAULTS, EVERY, ORDERS, costText, everyText, freeName, photosOf } from './rotation.js';
import { t, tn } from '../core/sprache.js';

const PAGE = 24;
export const styles = () => Promise.all([loadCss(import.meta.url, './diashow.css'), loadCss(import.meta.url, '../photos/photos.css')]);
/** Folgen des Takts auf diesem Rahmen, als Hinweis oder null. */
export function costNote(every) {
  const text = costText(every, { color: frame.status?.panel.mode === 'color6', perDay: frame.status?.wear?.forecast?.per_day_full });
  return text && notice({ kind: 'info', text });
}

/**
 * Liefert { album, every, order, use, first, name } oder undefined.
 *   value: { album, every, order } Vorbelegung;  timing: nach Wechsel und Reihenfolge fragen
 *   apply(ergebnis): speichert, solange der Dialog noch offen ist; wirft es, bleibt alles stehen und der Fehler steht am Knopf
 *   uses: [{ value, label, text }] letzte Frage "Wann soll sie laufen?";  empty: auch ohne Fotos erlaubt
 */
export async function slideshowDialog({ title = t('New slideshow'), submit = t('Create slideshow'), value = {}, timing = true, uses, empty = false, apply } = {}) {
  await styles();
  const life = new AbortController();
  const state = { ...DEFAULTS, ...value, use: uses?.[0].value };
  const chosen = new Set();
  let data = null;
  let own = false;
  let shown = PAGE;
  let go;
  const label = () => (typeof submit === 'function' ? submit(state.use) : submit);
  const says = h('div', { role: 'alert' });
  const complain = (text) => { fill(says, notice({ kind: 'error', text })); says.scrollIntoView({ block: 'nearest' }); };

  const body = h('div', { class: 'diashow' });
  const tiles = h('ul', { class: 'kacheln', aria: { label: t('Which photos?') } });
  const ownBox = h('div', { class: 'diashow__teil' });
  const single = h('div');
  const past = h('div', { class: 'diashow__teil' });
  const orderBox = h('div');
  const zone = () => frame.status?.clock?.timezone || 'Europe/Berlin';
  const name = textField({ label: 'Name', optional: true, maxlength: 100, hint: t('So you can find the photos again later.'), value: '' });

  let memoryId = 'erinnerungen'; // Einstellungen der Erinnerungen überstehen das Umwählen
  const pick = (id) => {
    own = id === null;
    if (memoriesOf(state.album)) memoryId = state.album;
    if (id) state.album = id === 'erinnerungen' ? memoryId : id;
    fill(says);
    paint();
  };
  const tile = (id, label, meta, picture, on) => h('li', { class: 'kachel', data: { id: id || 'eigene' } }, h('button', { class: 'kachel__knopf', type: 'button', aria: { pressed: on }, on: { click: () => { pick(id); tiles.querySelector(`[data-id="${CSS.escape(id || 'eigene')}"] button`)?.focus(); } } },
    h('span', { class: 'kachel__bild' }, picture), h('span', { class: 'kachel__titel' }, label), h('span', { class: 'kachel__zusatz' }, meta)));
  const countText = () => (chosen.size ? t('{photos} selected', { photos: tn(chosen.size, '{n} photo', '{n} photos') }) : t('Tap the photos you want to show.'));
  // Diese Teile bleiben stehen: Beim Nachladen während des Hochladens behalten Namensfeld und Liste Fokus und Rollstand.
  const tally = h('p', { role: 'status' });
  const list = h('div', { class: 'photos-auswahl diashow__fotos', role: 'group', aria: { label: t('Photos') } });
  const boxes = new Map();
  let rest;
  const box = (p) => h('label', { class: 'photos-auswahl__bild' },
    h('input', { type: 'checkbox', checked: chosen.has(p.filename), aria: { label: titleOf(p) }, on: { change: (e) => { if (e.target.checked) chosen.add(p.filename); else chosen.delete(p.filename); fill(says); tally.textContent = countText(); } } }),
    h('img', { src: thumb(p.filename, p.rotate), alt: '', loading: 'lazy' }));
  const boxOf = (p) => { if (!boxes.has(p.filename)) boxes.set(p.filename, box(p)); return boxes.get(p.filename); };
  const paintOwn = () => {
    const visible = photosOf(ALL, data).sort((a, b) => (b.uploaded_at || '').localeCompare(a.uploaded_at || ''));
    rest?.remove();
    rest = null;
    if (!own || !visible.length) { fill(ownBox); return; }
    if (tally.parentNode !== ownBox) fill(ownBox, tally, name, list);
    tally.textContent = countText();
    const wanted = visible.slice(0, shown).map((p) => { const el = boxOf(p); el.querySelector('input').checked = chosen.has(p.filename); return el; });
    for (const el of [...list.children]) if (!wanted.includes(el)) el.remove();
    wanted.forEach((el, i) => { if (list.children[i] !== el) list.insertBefore(el, list.children[i] || null); });
    if (visible.length > shown) {
      rest = autoLoad({ signal: life.signal, more: () => { list.append(...visible.slice(shown, shown + PAGE).map(boxOf)); shown += PAGE; return shown < visible.length; } });
      ownBox.append(rest);
    }
  };
  const paintPast = () => {
    const memory = !own && memoriesOf(state.album);
    const set = (change) => { state.album = memoriesId({ ...memoriesOf(state.album), ...change }); };
    fill(past, memory && [
      h('p', { role: 'status' }, daysText(memoryDays(data.photos, zone()))),
      switchField({ label: t('Write text on the picture'), hint: t('For example “3 years ago today”.'), value: memory.line, onChange: (line) => set({ line }) }),
      selectField({ label: t('What should show when no photo fits?'), value: memory.spare, options: [{ value: ALL, label: t('All photos') }, ...data.albums.filter((a) => a.id === memory.spare || photosOf(a.id, data).length).map((a) => ({ value: a.id, label: a.name }))], onChange: (spare) => set({ spare }) })]);
    orderBox.hidden = !!memory;
  };
  const paint = () => {
    const memory = memoriesOf(state.album);
    const all = photosOf(ALL, data);
    const albums = data.albums.map((a) => [a, photosOf(a.id, data, 'date')]).filter(([a, list]) => list.length || a.id === state.album);
    fill(tiles, all.length > 0 && [
      tile(ALL, t('All photos'), t('{photos}, new ones are added', { photos: tn(all.length, '{n} photo', '{n} photos') }), mosaic(all), !own && state.album === ALL),
      albums.map(([a, list]) => tile(a.id, a.name, list.length ? tn(list.length, '{n} photo', '{n} photos') : t('Still empty'), mosaic(list), !own && state.album === a.id)),
      tile('erinnerungen', t('Memories'), t('From the same day in earlier years'), mosaic(all.filter(canRemember).length ? all.filter(canRemember) : all), !own && !!memory),
      tile(null, t('Pick individual ones'), chosen.size ? t('{n} selected', { n: chosen.size }) : t('Tap what you like'), h('span', { class: 'kachel__fehlt' }, icon('images', { size: 32 })), own)]);
    const count = own ? chosen.size : photosOf(state.album, data).length;
    fill(single, !own && !memory && count === 1 && notice({ kind: 'info', text: t('There’s only one photo here, so nothing changes. Add more.') }));
    paintPast();
    paintOwn();
  };
  let loads = 0;
  let applied = 0;
  const reload = async () => {
    const mine = ++loads;
    const photos = await allPhotos(life.signal);
    if (mine < applied) return; // eine neuere Antwort ist schon da
    applied = mine;
    data = { ...data, photos };
    paint();
  };

  const cost = h('div');
  const showCost = () => fill(cost, costNote(state.every));
  const periods = [...EVERY, ...(EVERY.some(([n]) => n === state.every) ? [] : [[state.every, everyText(state.every)]])];
  const finish = async (d) => {
    if (!data) return;
    fill(says);
    if (own) {
      if (uploading()) { complain(t('Your photos are still uploading. Wait a moment, then tap again.')); return; }
      // Gerade Hochgeladenes steht vielleicht noch nicht in der Liste: erst nachladen, nichts weglassen.
      if ([...chosen].some((f) => !data.photos.some((p) => p.filename === f))) await reload();
      const names = data.photos.filter((p) => chosen.has(p.filename)).map((p) => p.filename);
      if (!names.length) { complain(t('Choose at least one photo.')); return; }
      const album = await api.post('/api/albums', { name: freeName(name.value.trim() || t('Slideshow'), data.albums.map((a) => a.name)), photos: names });
      data.albums.push(album);
      state.album = album.id;
      own = false;
      chosen.clear();
    }
    const memory = memoriesOf(state.album);
    const list = photosOf(memory ? ALL : state.album, data, 'date');
    if (!list.length && !empty) { complain(t('No photos yet. Upload some or pick a few.')); return; }
    const result = { ...state, first: list[0]?.filename, name: memory ? t('Memories') : state.album === ALL ? t('All photos') : data.albums.find((a) => a.id === state.album)?.name || t('Slideshow'), albums: data.albums, photos: data.photos };
    // Aus der eigenen Auswahl ist jetzt ein Album geworden. Scheitert das Speichern, muss auch der Dialog das Album zeigen: Die alten Kästchen zählten nicht mehr.
    try { await apply?.(result); } catch (error) { paint(); throw error; }
    d.close(result);
  };

  const dialog = openDialog({
    title, wide: true, body,
    mayClose: async () => !(own && chosen.size) || confirmDialog({ title: t('Discard selection?'), text: t('Uploaded photos stay on the frame.'), confirm: t('Discard selection'), cancel: t('Keep choosing') }),
    actions: (d) => [go = button({ label: label(), icon: 'check', kind: 'main', busy: t('One moment'), onClick: () => finish(d) })],
  });
  dialog.result.finally(() => life.abort());
  load(body, async (signal) => { const [photos, albums] = await Promise.all([allPhotos(signal), api.get('/api/albums', { signal })]); return { photos, albums }; }, {
    signal: life.signal, placeholder: () => skeleton('kacheln', 6),
    render: (loaded) => {
      data = loaded;
      const known = (id) => id === ALL || data.albums.some((a) => a.id === id);
      const memory = memoriesOf(state.album);
      if (memory && !known(memory.spare)) state.album = memoriesId({ ...memory, spare: ALL });
      else if (!memory && !known(state.album)) state.album = ALL;
      const order = choiceField({ label: t('In what order?'), hint: t('With “Shuffled”, each new photo comes up first once.'), options: ORDERS.map(([v, label]) => ({ value: v, label })), value: state.order, onChange: (v) => { state.order = v; } });
      fill(orderBox, order);
      const picker = photoSource({ label: photosOf(ALL, data).length ? t('Add new photos') : t('Add photos'), kind: 'plain', signal: life.signal, onFiles: (files) => { own = true; paint(); add(files, undefined, (file) => { chosen.add(file); }); } });
      paint();
      showCost();
      return [
        h('section', { class: 'diashow__teil' }, h('h3', null, t('Which photos?')), tiles, single, past, uploadPanel({ signal: life.signal, onStored: () => reload().catch(() => {}) }), ownBox, picker),
        timing && h('section', { class: 'diashow__teil' }, choiceField({ label: t('When should a new photo appear?'), options: periods.map(([n, label]) => ({ value: String(n), label })), value: String(state.every), onChange: (v) => { state.every = Number(v); showCost(); } }), cost),
        timing && orderBox,
        uses && choiceField({ label: t('When should it run?'), layout: 'liste', options: uses, value: state.use, onChange: (v) => { state.use = v; go.setLabel(label()); } }),
        says];
    },
  });
  return dialog.result;
}
