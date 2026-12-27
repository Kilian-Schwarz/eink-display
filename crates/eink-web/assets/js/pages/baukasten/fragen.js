// Fragen zu einer Seite als Formularteile. Antworten wirken sofort auf den Entwurf und die Vorschau.
import { AT_HOME, isMark } from '../../core/marken.js';
import { api, url } from '../../core/api.js';
import { at } from '../../core/basis.js';
import { fill, h } from '../../core/dom.js';
import { checkField, choiceField, dateField, passwordField, selectField, switchField, textArea, textField } from '../../core/fields.js';
import { pickupsRow } from '../tonnen.js';
import { peopleRow } from '../../core/people.js';
import { button, iconButton, row } from '../../core/ui.js';
import { slideshowDialog } from '../../diashow/dialog.js';
import { sourceName } from '../../diashow/erinnerungen.js';
import { ORDERS, EVERY, everyText } from '../../diashow/rotation.js';
import { ROUND, STATES, UNITS } from '../catalog.js';
import { calendarHelp, calendarLabel, chooseCalendar, choosePhoto, choosePlace, placeSearch } from '../choose.js';
import { knownCalendars } from '../data.js';
import { entityField } from '../entity.js';
import { greetingField } from '../gruss.js';
import { nextDay, urlProblem } from '../model.js';
import { readGreeting } from '../tageszeit.js';

const TITLE = { photo: 'Fotos', calendar: 'Kalender', event: 'Countdown', place: 'Ort', state: 'Bundesland', people: 'Geburtstage und Jahrestage', pickups: 'Müllabfuhr', news: 'Nachrichten', hass: 'Home Assistant', wifi: 'WLAN für Gäste', period: 'Zeitraum' };
const FEEDS = [['Tagesschau', 'https://www.tagesschau.de/index~rss2.xml'], ['Deutschlandfunk', 'https://www.deutschlandfunk.de/nachrichten-100.rss'], ['Sportschau', 'https://www.sportschau.de/index~rss2.xml']];
const parts = (text) => text.split('\n').filter((l) => l.trim()).map((l) => ({ done: /^\s*[☑✔]/.test(l), text: l.replace(/^\s*[☐☑✔]\s*/, '') }));
export const listText = (items) => items.filter((i) => i.text.trim()).map((i) => `${i.done ? '☑' : '☐'} ${i.text.trim()}`).join('\n');
export const listItems = parts;

/** put(wert) setzt die Antwort. redraw() baut die Fragen neu auf. */
export function questionField(q, { put, context, signal, redraw, moment, el = () => ({}) }) {
  const box = (...nodes) => h('div', { class: 'stapel bk-frage', data: { frage: q.id } }, nodes);
  const title = q.ask || TITLE[q.kind];
  const small = (label, onClick) => button({ label, small: true, onClick });
  switch (q.kind) {
    case 'greeting': {
      const line = (label, put2) => (q.rows > 1 ? textArea({ label, rows: q.rows, value: q.value.text, onChange: put2 }) : textField({ label, value: q.value.text, maxlength: 200, onChange: put2 }));
      return box(q.ask && h('h3', null, q.ask), greetingField({ value: readGreeting({ properties: el() }, { quiet: context.quiet }), quiet: context.quiet, max: q.max, label: title, preview: moment, onChange: put, fixed: (put2) => line('Text', put2) }));
    }
    case 'text': {
      if (q.list) return box(checklist(q, title, put));
      if (q.pick) return box(selectField({ label: title, value: q.value, options: Object.entries(q.pick).map(([value, label]) => ({ value, label })), onChange: put }));
      const hint = q.hint || (q.rows > 1 ? 'Eine neue Zeile hier ist auch auf dem Display eine neue Zeile.' : undefined);
      return box(q.rows > 1 ? textArea({ label: title, rows: q.rows, value: q.value, hint, onChange: put }) : textField({ label: title, value: q.value, hint, maxlength: 200, onChange: put }));
    }
    case 'photo': {
      const v = q.value; const slides = !!v.album;
      const kind = choiceField({ label: title === 'Fotos' ? 'Ein Foto oder wechselnde Fotos?' : title, value: slides ? 'slides' : 'one', options: [{ value: 'slides', label: 'Wechselnde Fotos' }, { value: 'one', label: 'Ein Foto' }], onChange: (x) => { put(x === 'slides' ? { album: 'alle', everyMinutes: 1440, order: 'shuffle', first: v.name || context.photos[0]?.filename || '' } : { name: v.first || context.photos[0]?.filename || '' }); redraw(); } });
      if (!slides) return box(kind, h('div', { class: 'pages-foto' }, v.name && h('img', { src: at(url`/api/media/images/thumb/${v.name}`), alt: '' }), h('span', null, v.name ? context.names[v.name] || 'Ausgewähltes Foto' : 'Noch kein Foto')), small(v.name ? 'Anderes Foto' : 'Foto aussuchen', async () => { const p = await choosePhoto(context); if (p) { put({ name: p.name }); redraw(); } }));
      const name = sourceName(v.album, context.albums) || 'Eigene Auswahl';
      return box(kind, row({ title: name, text: `${everyText(v.everyMinutes ?? 180)} ein neues, ${(ORDERS.find(([o]) => o === v.order)?.[1] || 'Gemischt').toLowerCase()}`, icon: 'images', end: small('Ändern', async () => { const made = await slideshowDialog({ title: 'Welche Fotos wechseln sich ab?', submit: 'Übernehmen', empty: true, value: { album: v.album, every: v.everyMinutes ?? EVERY[0][0], order: v.order || 'shuffle' } }); if (!made) return; if (made.albums) context.albums = made.albums; put({ album: made.album, everyMinutes: made.every, order: made.order, first: made.first || v.first || '' }); redraw(); }) }),
        !context.photos.length && h('p', { class: 'feld__hinweis' }, 'Auf dem Rahmen sind noch keine Fotos. Sobald du welche hinzufügst, erscheinen sie hier von selbst.'));
    }
    case 'calendar': return box(q.value
      ? row({ title, text: calendarLabel(q.value), icon: 'calendar-days', end: small('Ändern', async () => { const c = await chooseCalendar({ known: await knownCalendars(signal), current: q.value }); if (c) { put(c); redraw(); } }) })
      : [textField({ label: 'Adresse deines Kalenders', optional: true, type: 'url', value: '', hint: 'Ohne Kalender bleibt das Feld vorerst leer. Du kannst ihn jederzeit verbinden.', onChange: (v) => { if (!urlProblem(v, { calendar: true })) put(v.trim()); } }), calendarHelp()]);
    case 'event': {
      if (q.value.other) return box(row({ title, text: q.value.other === 'calendar' ? 'Der Termin kommt aus deinem Kalender' : 'Mehrere Termine nacheinander', icon: 'timer' }), h('p', { class: 'feld__hinweis' }, 'Ändern kannst du das unter „Frei gestalten“.'));
      if (q.value.since) {
        const now = { ...q.value }; const send = () => put({ ...now }); const when = /wann/i.test(q.ask);
        const praise = textField({ label: ROUND.text, optional: true, hint: ROUND.example, value: now.roundText, maxlength: 40, onChange: (v) => { now.roundText = v; send(); } }); praise.hidden = !now.round;
        return box(dateField({ label: when ? q.ask : 'Seit wann?', hint: 'Liegt der Tag noch vor dir, zählt der Rahmen bis dahin hinunter.', value: now.date, onChange: (v) => { if (v) { now.date = v; send(); } } }),
          now.unit && selectField({ label: 'Zählen in', value: now.unit, options: UNITS, onChange: (v) => { now.unit = v; send(); } }),
          now.named && textField({ label: q.ask && !when ? q.ask : 'Text dazu', value: now.label, maxlength: 40, onChange: (v) => { now.label = v; send(); } }),
          'round' in now && [switchField({ label: ROUND.label, hint: ROUND.hint, value: now.round, onChange: (v) => { now.round = v; praise.hidden = !v; send(); } }), praise]);
      }
      const now = { ...q.value, date: q.value.yearly ? nextDay(q.value.date) : q.value.date };
      const send = () => put({ ...now });
      const label = textField({ label: q.ask && !/wann/i.test(q.ask) ? q.ask : 'Worauf zählst du?', value: now.label, maxlength: 40, onChange: (v) => { now.label = v; send(); } });
      const date = dateField({ label: /wann/i.test(q.ask) ? q.ask : 'Wann ist es?', value: now.date, onChange: (v) => { now.date = v; if (v) send(); } });
      return box(q.value.named && label, date, switchField({ label: 'Jedes Jahr wieder', hint: 'Danach zählt es von vorn.', value: now.yearly, onChange: (v) => { now.yearly = v; if (now.date) send(); } }));
    }
    case 'place': {
      if (q.own) {
        const pick = (place) => { put(place); redraw(); }; const ask = q.ask || 'Wo ist der andere Ort?';
        if (!q.value) return box(h('h3', null, ask), h('p', { class: 'feld__hinweis' }, 'Für das Wetter dort. Gilt nur auf dieser Seite.'), placeSearch({ signal, onPick: pick }));
        return box(row({ title: ask, text: `${q.value.name || 'Eigener Ort'}, nur auf dieser Seite`, icon: 'map-pin', end: small('Ändern', async () => { const c = await choosePlace({ place: q.value, ask: false, only: true, signal }); if (c) pick(c.place); }) }));
      }
      const set = async (place) => { await api.patch('/api/prefs', { place }); context.place = place; put(place); redraw(); };
      if (!context.place) return box(h('h3', null, 'Wo steht der Rahmen?'), h('p', { class: 'feld__hinweis' }, 'Für das Wetter. Du gibst den Ort nur einmal an.'), placeSearch({ signal, onPick: set }));
      const other = q.value && Math.abs(q.value.lat - context.place.lat) + Math.abs(q.value.lon - context.place.lon) > 0.04;
      return box(row({ title: 'Ort', text: other ? `${q.value.name || 'Eigener Ort'}, nur auf dieser Seite` : `${context.place.name}, gilt für den ganzen Rahmen`, icon: 'map-pin', end: small('Ändern', async () => { const c = await choosePlace({ place: context.place, ask: false, signal }); if (c) await set(c.place); }) }));
    }
    case 'pickups': return box(h('h3', null, title), pickupsRow({ signal, props: () => q.value, onChange: (v) => { put(v); redraw(); } }));
    case 'people': return box(h('h3', null, title), peopleRow({ signal, onChange: () => put('') }));
    case 'state': return box(selectField({ label: title, hint: 'Für die Feiertage.', value: q.value || 'DE', options: Object.entries(STATES).map(([value, label]) => ({ value, label })), onChange: put }));
    case 'period': return box(choiceField({ label: title, value: q.value, options: [{ value: 'year', label: 'Jahr' }, { value: 'month', label: 'Monat' }, { value: 'week', label: 'Woche' }, { value: 'day', label: 'Tag' }], onChange: put }));
    case 'news': {
      const own = q.value && !FEEDS.some(([, u]) => u === q.value); const field = h('div');
      const draw = (on) => fill(field, on && textField({ label: 'Adresse des Feeds', type: 'url', value: own ? q.value : '', hint: 'Viele Nachrichtenseiten bieten sie unter „RSS“ an.', onChange: (v) => { if (!urlProblem(v)) put(v.trim()); } }));
      draw(own);
      return box(selectField({ label: 'Welche Nachrichten?', value: own ? 'own' : q.value, options: [...(q.value ? [] : [{ value: '', label: 'Bitte wählen' }]), ...FEEDS.map(([label, value]) => ({ value, label })), { value: 'own', label: 'Eigene Adresse' }], onChange: (v) => { draw(v === 'own'); if (v && v !== 'own') put(v); } }), field);
    }
    case 'hass': if (isMark(q.value.entityId)) return box(q.ask && h('h3', null, q.ask), row({ title: 'Home Assistant', text: `${AT_HOME}, nur dort zu ändern`, icon: 'house' }));
      return box(q.ask && h('h3', null, q.ask), entityField({ value: q.value.entityId, mode: q.value.hassMode, signal, onChange: (v) => put({ ...q.value, entityId: v }) }));
    case 'wifi': {
      const now = { ...q.value }; const send = () => put({ ...now });
      const word = passwordField({ label: 'Passwort des WLANs', autocomplete: 'off', optional: true, hint: 'Leer lassen, wenn das Netz offen ist. Wer das Display sieht, kann ins Netz: am besten das Gäste-WLAN nehmen.', onChange: (v) => { now.password = v; send(); } });
      word.value = now.password; // Das Feld übernimmt keinen Anfangswert
      return box(q.ask && h('h3', null, q.ask), textField({ label: 'Name des WLANs', value: now.ssid, maxlength: 32, spellcheck: false, onChange: (v) => { now.ssid = v; send(); } }),
        word);
    }
    default: return null;
  }
}

/** Liste zum Abhaken: Haken, Text, Entfernen; Eingabetaste legt die nächste Zeile an. */
function checklist(q, title, put) {
  const items = parts(q.value); const list = h('ul', { class: 'bk-liste' });
  const send = () => put(listText(items));
  const draw = (focus) => {
    fill(list, items.map((item, i) => {
      const input = h('input', { class: 'eingabe', type: 'text', value: item.text, maxlength: '60', enterkeyhint: 'next', aria: { label: `Punkt ${i + 1}` }, on: { input: (e) => { item.text = e.target.value; send(); }, keydown: (e) => { if (e.key === 'Enter') { e.preventDefault(); items.splice(i + 1, 0, { text: '', done: false }); draw(i + 1); } } } });
      return h('li', null, checkField({ label: h('span', { class: 'nur-vorlesen' }, `${item.text || `Punkt ${i + 1}`} erledigt`), value: item.done, onChange: (v) => { item.done = v; send(); } }), input, iconButton({ label: `${item.text || `Punkt ${i + 1}`} entfernen`, icon: 'x', onClick: () => { items.splice(i, 1); send(); draw(Math.max(0, i - 1)); } }));
    }));
    if (focus !== undefined) list.children[focus]?.querySelector('.eingabe')?.focus();
  };
  draw();
  return h('fieldset', { class: 'feld' }, h('legend', { class: 'feld__name' }, title), list, h('div', { class: 'knopfreihe' }, button({ label: 'Punkt hinzufügen', icon: 'plus', small: true, onClick: () => { items.push({ text: '', done: false }); draw(items.length - 1); } }), items.some((i) => i.done) && button({ label: 'Erledigtes entfernen', small: true, kind: 'quiet', onClick: () => { for (let i = items.length - 1; i >= 0; i--) if (items[i].done) items.splice(i, 1); send(); draw(); } })));
}
