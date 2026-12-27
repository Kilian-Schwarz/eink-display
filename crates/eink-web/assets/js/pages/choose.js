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

const styles = () => loadCss(import.meta.url, '../photos/photos.css');

/**
 * Ein Foto vom Rahmen oder ein neues vom Gerät. Liefert { name } oder undefined; context kennt neue Fotos danach auch.
 * Ein einzeln hinzugefügtes Foto ist gleich gewählt, bei mehreren wird getippt.
 */
export async function choosePhoto(context) {
  await styles();
  const life = new AbortController();
  const count = context.photos.length;
  const intro = h('p', null, 'Tippe ein Foto an oder füge ein neues hinzu.');
  const dialog = openDialog({
    title: 'Foto auswählen', wide: true,
    body: (d) => {
      const grid = tileGrid({ label: 'Fotos', onOpen: (p) => d.close({ name: p.filename }), tile: (p) => ({ id: p.filename, title: titleOf(p), src: thumb(p.filename), alt: '' }) });
      let only = null;
      const source = photoSource({ kind: count ? 'plain' : 'main', signal: life.signal, onFiles: (files) => { only = files.length === 1 ? files[0] : null; add(files, undefined, async (name) => { if (files[0] !== only) return; await refreshPhotos(context, life.signal).catch(() => {}); d.close({ name }); }); } });
      const redraw = () => { grid.hidden = !context.photos.length; grid.update(context.photos); intro.textContent = context.photos.length ? 'Tippe ein Foto an oder füge ein neues hinzu.' : 'Auf dem Rahmen ist noch kein Foto. Füge hier eines hinzu.'; };
      redraw();
      return h('div', { class: 'stapel' }, intro, source, uploadPanel({ signal: life.signal, onStored: () => refreshPhotos(context, life.signal).then(redraw, () => {}) }), grid);
    },
  });
  dialog.result.finally(() => life.abort());
  return dialog.result;
}

/** Ortssuche. onPick({ name, lat, lon }) */
export function placeSearch({ onPick, signal, autofocus = false }) {
  if (isOffline()) return offlineNote('Orte sucht der Rahmen im Internet, und auch das Wetter kommt von dort.');
  const results = h('div', { class: 'pages-treffer', aria: { live: 'polite' } });
  const field = textField({ label: 'Ort oder Postleitzahl', type: 'search', onChange: () => {} });
  if (autofocus) field.input.setAttribute('autofocus', '');
  const search = () => {
    const q = field.value.trim();
    if (q.length < 2) { field.setError('Gib mindestens zwei Buchstaben ein.'); return undefined; }
    delete results.dataset.geladen;
    return load(results, (s) => api.get(`/location_search${query({ q })}`, { signal: s, timeout: 20000 }), {
      signal, placeholder: () => spinner('Orte werden gesucht'),
      empty: (list) => !list.length && h('p', null, `Zu „${shorten(q, 40)}“ gibt es keinen Treffer. Prüfe die Schreibweise und ob der Rahmen im Internet ist.`),
      render: (list) => h('div', { class: 'zeilenliste' }, list.slice(0, 6).map((x) => row({ title: x.label || x.display_name, icon: 'map-pin', onClick: () => onPick({ name: x.city || x.name || x.label, lat: Number(x.lat), lon: Number(x.lon) }) }))),
    });
  };
  const go = button({ label: 'Suchen', icon: 'search', onClick: search });
  field.input.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); search(); } });
  return h('div', { class: 'stapel' }, h('div', { class: 'pages-suche' }, field, go), results);
}

/** Liefert { place, scope: 'all' | 'one' } oder undefined. ask = false: gilt ohne Rückfrage für alles. */
export async function choosePlace({ place, ask = true, only = false, signal }) {
  let scope = 'all';
  const dialog = openDialog({
    title: place ? 'Anderer Ort' : 'Wo steht der Rahmen?',
    text: only ? 'Gilt nur für diese Stelle auf dieser Seite.' : ask ? null : 'Der Ort gilt für Wetter und Vorhersage auf allen Seiten.',
    body: (d) => h('div', { class: 'stapel' },
      ask && choiceField({ label: 'Der neue Ort gilt', layout: 'liste', value: scope, onChange: (v) => { scope = v; }, options: [{ value: 'all', label: 'für den ganzen Rahmen', text: 'Wetter und Vorhersage auf allen Seiten' }, { value: 'one', label: 'nur für dieses Element', text: 'Zum Beispiel für das Wetter am Urlaubsort' }] }),
      placeSearch({ signal, autofocus: true, onPick: (p) => d.close({ place: p, scope }) })),
  });
  return dialog.result;
}

// Menünamen nach den Hilfeseiten: support.google.com/calendar/answer/37648, support.apple.com/de-de/guide/iphone/iph7613c4fb,
// support.apple.com/de-de/guide/icloud/mm6b1a9479, support.microsoft.com/de-de/outlook/share-your-calendar-in-outlook-com
const HELP = [
  ['Google Kalender (nur am Computer)', 'Zahnrad oben rechts › „Einstellungen“ › links unter „Einstellungen für meine Kalender“ deinen Kalender wählen › „Kalender integrieren“ › bei „Privatadresse im iCal-Format“ den Link kopieren.'],
  ['Apple / iCloud auf dem iPhone', 'App „Kalender“ › Kalenderliste öffnen › das i neben dem iCloud-Kalender › „Öffentlicher Kalender“ einschalten › „Link teilen“ und den Link kopieren.'],
  ['Apple / iCloud am Computer', 'icloud.com/calendar › das Symbol neben dem Kalendernamen › „Öffentlicher Kalender“ einschalten › „Kopieren“.'],
  ['Outlook.com', 'Im Browser: Zahnrad „Einstellungen“ › „Kalender“ › „Freigegebene Kalender“ › unter „Kalender veröffentlichen“ Kalender und alle Details wählen › „Veröffentlichen“ › den ICS-Link kopieren (nicht den HTML-Link).'],
];
const SECRET = 'Die Adresse ist geheim: Wer sie kennt, kann alle deine Termine lesen. Gib sie nicht weiter und zeig sie nicht auf Bildschirmfotos.';
export const calendarHelp = () => h('details', { class: 'aufklapper' }, h('summary', null, icon('chevron-right', { size: 20 }), h('span', null, h('strong', null, 'Wo finde ich die Adresse?'))), h('div', { class: 'aufklapper__inhalt' }, h('p', null, h('strong', null, SECRET)), HELP.map(([name, text]) => h('p', null, h('strong', null, `${name}: `), text)), h('p', null, 'Versehentlich weitergegeben? Dann setze die Adresse bei Google zurück oder beende die Freigabe bei Apple oder Outlook. Bei Konten von Arbeit oder Schule kann die Funktion gesperrt sein.')));
/** Zeigt von einer Kalenderadresse nur, was zum Wiedererkennen nötig ist. */
export function calendarLabel(link) {
  if (isMark(link)) return AT_HOME;
  try { const u = new URL(link); const name = { 'calendar.google.com': 'Google Kalender' }[u.hostname] || (u.hostname.endsWith('icloud.com') ? 'Apple Kalender' : /outlook|office/.test(u.hostname) ? 'Outlook' : u.hostname); const file = decodeURIComponent(u.pathname.split('/').pop() || ''); return file && file.length <= 24 && file !== 'basic.ics' ? `${name}, ${file}` : name; } catch { return link ? 'Unvollständige Adresse' : 'Noch kein Kalender'; }
}
/** Liefert eine Kalenderadresse oder undefined. known: [{ url, page }], taken: Adressen, die das Element schon zeigt */
export async function chooseCalendar({ known, current, taken = [] }) {
  const there = (link) => taken.some((t) => sameCalendar(t, link));
  const others = known.filter((k) => k.url !== current && !there(k.url));
  const hidden = isMark(current);
  const dialog = openDialog({
    title: current ? 'Kalender ändern' : 'Kalender verbinden',
    body: (d) => {
      const field = textField({ label: 'Adresse des Kalenders', type: 'url', hint: 'Sie beginnt mit https:// oder webcal:// und endet meist auf .ics', value: hidden ? '' : current || '' });
      return h('div', { class: 'stapel' },
        hidden && h('p', null, 'Zu Hause ist hier schon ein Kalender eingetragen. Eine neue Adresse ersetzt ihn.'),
        remote && h('p', { class: 'feld__hinweis' }, 'Kalender von deinen anderen Seiten kannst du nur zu Hause übernehmen.'),
        others.length > 0 && [h('h3', null, 'Schon auf deinen Seiten'), h('div', { class: 'zeilenliste' }, others.map((k) => row({ title: calendarLabel(k.url), text: `Auf der Seite „${shorten(k.page, 30)}“`, icon: 'calendar-days', onClick: () => d.close(k.url) }))), h('h3', null, 'Ein anderer Kalender')],
        isOffline() && offlineNote('Einen verbundenen Kalender ruft der Rahmen gerade nicht ab. Die Adresse kannst du trotzdem schon eintragen.'),
        form({ fields: [field], submit: 'Kalender übernehmen', check: () => { const text = urlProblem(field.value, { calendar: true }) || (there(field.value) ? 'Diesen Kalender zeigt das Element schon.' : null); return [text && [field, text]]; }, onSubmit: () => d.close(field.value.trim()) }),
        calendarHelp());
    },
  });
  return dialog.result;
}
