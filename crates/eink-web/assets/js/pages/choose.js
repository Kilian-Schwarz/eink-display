// Dialoge zum Aussuchen: Foto, Ort, Kalender. Von Vorlagen und Editor gleich benutzt.
import { AT_HOME, isMark } from '../core/marken.js';
import { remote } from '../core/basis.js';
import { sameCalendar } from './kalender.js';
import { isOffline, offlineNote } from '../core/offline.js';
import { api, query } from '../core/api.js';
import { h, icon, loadCss } from '../core/dom.js';
import { choiceField, form, textField } from '../core/fields.js';
import { shorten } from '../core/format.js';
import { button, load, openDialog, row, spinner } from '../core/ui.js';
import { tileGrid } from '../core/tiles.js';
import { thumb, titleOf } from '../photos/common.js';
import { photoSource } from '../photos/source.js';
import { add, uploadPanel } from '../photos/upload.js';
import { refreshPhotos } from './data.js';
import { urlProblem } from './model.js';
import { t } from '../core/sprache.js';

const styles = () => loadCss(import.meta.url, '../photos/photos.css');

/**
 * Ein Foto vom Rahmen oder ein neues vom Gerät. Liefert { name } oder undefined; context kennt neue Fotos danach auch.
 * Ein einzeln hinzugefügtes Foto ist gleich gewählt, bei mehreren wird getippt.
 */
export async function choosePhoto(context) {
  await styles();
  const life = new AbortController();
  const count = context.photos.length;
  const intro = h('p', null, t('Tap a photo or add a new one.'));
  const dialog = openDialog({
    title: t('Choose a photo'), wide: true,
    body: (d) => {
      const grid = tileGrid({ label: t('Photos'), onOpen: (p) => d.close({ name: p.filename }), tile: (p) => ({ id: p.filename, title: titleOf(p), src: thumb(p.filename), alt: '' }) });
      let only = null;
      const source = photoSource({ kind: count ? 'plain' : 'main', signal: life.signal, onFiles: (files) => { only = files.length === 1 ? files[0] : null; add(files, undefined, async (name) => { if (files[0] !== only) return; await refreshPhotos(context, life.signal).catch(() => {}); d.close({ name }); }); } });
      const redraw = () => { grid.hidden = !context.photos.length; grid.update(context.photos); intro.textContent = context.photos.length ? t('Tap a photo or add a new one.') : t('There are no photos on the frame yet. Add one here.'); };
      redraw();
      return h('div', { class: 'stapel' }, intro, source, uploadPanel({ signal: life.signal, onStored: () => refreshPhotos(context, life.signal).then(redraw, () => {}) }), grid);
    },
  });
  dialog.result.finally(() => life.abort());
  return dialog.result;
}

/** Ortssuche. onPick({ name, lat, lon }, treffer) */
export function placeSearch({ onPick, signal, autofocus = false }) {
  if (isOffline()) return offlineNote(t('The frame looks up places on the internet, and the weather comes from there too.'));
  const results = h('div', { class: 'pages-treffer', aria: { live: 'polite' } });
  const field = textField({ label: t('Place or postal code'), type: 'search', onChange: () => {} });
  if (autofocus) field.input.setAttribute('autofocus', '');
  const search = () => {
    const q = field.value.trim();
    if (q.length < 2) { field.setError(t('Enter at least two letters.')); return undefined; }
    delete results.dataset.geladen;
    return load(results, (s) => api.get(`/location_search${query({ q })}`, { signal: s, timeout: 20000 }), {
      signal, placeholder: () => spinner(t('Looking for places')),
      empty: (list) => !list.length && h('p', null, t('No results for “{q}”. Check the spelling and whether the frame is online.', { q: shorten(q, 40) })),
      render: (list) => h('div', { class: 'zeilenliste' }, list.slice(0, 6).map((x) => row({ title: x.label || x.display_name, icon: 'map-pin', onClick: () => onPick({ name: x.city || x.name || x.label, lat: Number(x.lat), lon: Number(x.lon) }, x) }))),
    });
  };
  const go = button({ label: t('Search'), icon: 'search', onClick: search });
  field.input.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); search(); } });
  return h('div', { class: 'stapel' }, h('div', { class: 'pages-suche' }, field, go), results);
}

/** Liefert { place, scope: 'all' | 'one' } oder undefined. ask = false: gilt ohne Rückfrage für alles. */
export async function choosePlace({ place, ask = true, only = false, signal }) {
  let scope = 'all';
  const dialog = openDialog({
    title: place ? t('Another place') : t('Where is the frame?'),
    text: only ? t('Only applies to this spot on this page.') : ask ? null : t('The place is used for weather and forecast on all pages.'),
    body: (d) => h('div', { class: 'stapel' },
      ask && choiceField({ label: t('Use the new place'), layout: 'liste', value: scope, onChange: (v) => { scope = v; }, options: [{ value: 'all', label: t('for the whole frame'), text: t('Weather and forecast on all pages') }, { value: 'one', label: t('only for this element'), text: t('For example, for the weather at your vacation spot') }] }),
      placeSearch({ signal, autofocus: true, onPick: (p) => d.close({ place: p, scope }) })),
  });
  return dialog.result;
}

// Menünamen nach den Hilfeseiten: support.google.com/calendar/answer/37648, support.apple.com/de-de/guide/iphone/iph7613c4fb,
// support.apple.com/de-de/guide/icloud/mm6b1a9479, support.microsoft.com/de-de/outlook/share-your-calendar-in-outlook-com
const HELP = [
  [t('Google Calendar (computer only)'), t('Gear at the top right › “Settings” › choose your calendar on the left under “Settings for my calendars” › “Integrate calendar” › copy the link under “Secret address in iCal format”.')],
  [t('Apple / iCloud on iPhone'), t('“Calendar” app › open the list of calendars › the i next to the iCloud calendar › turn on “Public Calendar” › “Share Link” and copy the link.')],
  [t('Apple / iCloud on a computer'), t('icloud.com/calendar › the icon next to the calendar name › turn on “Public Calendar” › “Copy”.')],
  [t('Outlook.com'), t('In the browser: gear “Settings” › “Calendar” › “Shared calendars” › under “Publish a calendar” choose the calendar and all details › “Publish” › copy the ICS link (not the HTML link).')],
];
const SECRET = t('This address is secret: anyone who has it can read all your events. Do not share it or show it in screenshots.');
export const calendarHelp = () => h('details', { class: 'aufklapper' }, h('summary', null, icon('chevron-right', { size: 20 }), h('span', null, h('strong', null, t('Where do I find the address?')))), h('div', { class: 'aufklapper__inhalt' }, h('p', null, h('strong', null, SECRET)), HELP.map(([name, text]) => h('p', null, h('strong', null, `${name}: `), text)), h('p', null, t('Shared it by accident? Reset the address at Google, or stop sharing at Apple or Outlook. Work or school accounts may not allow this feature.'))));
/** Zeigt von einer Kalenderadresse nur, was zum Wiedererkennen nötig ist. */
export function calendarLabel(link) {
  if (isMark(link)) return AT_HOME;
  try { const u = new URL(link); const name = { 'calendar.google.com': t('Google Calendar') }[u.hostname] || (u.hostname.endsWith('icloud.com') ? t('Apple Calendar') : /outlook|office/.test(u.hostname) ? t('Outlook') : u.hostname); const file = decodeURIComponent(u.pathname.split('/').pop() || ''); return file && file.length <= 24 && file !== 'basic.ics' ? `${name}, ${file}` : name; } catch { return link ? t('Incomplete address') : t('No calendar yet'); }
}
/** Liefert eine Kalenderadresse oder undefined. known: [{ url, page }], taken: Adressen, die das Element schon zeigt */
export async function chooseCalendar({ known, current, taken = [] }) {
  const there = (link) => taken.some((t) => sameCalendar(t, link));
  const others = known.filter((k) => k.url !== current && !there(k.url));
  const hidden = isMark(current);
  const dialog = openDialog({
    title: current ? t('Change calendar') : t('Connect calendar'),
    body: (d) => {
      const field = textField({ label: t('Calendar address'), type: 'url', hint: t('It starts with https:// or webcal:// and usually ends in .ics'), value: hidden ? '' : current || '' });
      return h('div', { class: 'stapel' },
        hidden && h('p', null, t('A calendar was already entered here at home. A new address replaces it.')),
        remote && h('p', { class: 'feld__hinweis' }, t('You can only reuse calendars from your other pages at home.')),
        others.length > 0 && [h('h3', null, t('Already on your pages')), h('div', { class: 'zeilenliste' }, others.map((k) => row({ title: calendarLabel(k.url), text: t('On the page “{page}”', { page: shorten(k.page, 30) }), icon: 'calendar-days', onClick: () => d.close(k.url) }))), h('h3', null, t('Another calendar'))],
        isOffline() && offlineNote(t('The frame cannot fetch calendars right now. You can still enter the address.')),
        form({ fields: [field], submit: t('Use calendar'), check: () => { const text = urlProblem(field.value, { calendar: true }) || (there(field.value) ? t('The element already shows this calendar.') : null); return [text && [field, text]]; }, onSubmit: () => d.close(field.value.trim()) }),
        calendarHelp());
    },
  });
  return dialog.result;
}
