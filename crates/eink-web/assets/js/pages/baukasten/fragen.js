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
import { knownCalendars, know } from '../data.js';
import { entityField } from '../entity.js';
import { greetingField } from '../gruss.js';
import { nextDay, urlProblem } from '../model.js';
import { readGreeting } from '../tageszeit.js';
import { t, lang } from '../../core/sprache.js';

const TITLE = { photo: t('Photos'), calendar: t('Calendar'), event: 'Countdown', place: t('Place'), state: t('Federal state'), people: t('Birthdays and anniversaries'), pickups: t('Trash collection'), news: t('News'), hass: 'Home Assistant', wifi: t('Guest Wi-Fi'), period: t('Period') };
const FEEDS = lang === 'en' ? [['BBC News', 'https://feeds.bbci.co.uk/news/rss.xml'], ['NPR', 'https://feeds.npr.org/1001/rss.xml'], ['The Guardian', 'https://www.theguardian.com/world/rss']] : [['Tagesschau', 'https://www.tagesschau.de/index~rss2.xml'], ['Deutschlandfunk', 'https://www.deutschlandfunk.de/nachrichten-100.rss'], ['Sportschau', 'https://www.sportschau.de/index~rss2.xml']];
const parts = (text) => text.split('\n').filter((l) => l.trim()).map((l) => ({ done: /^\s*[☑✔]/.test(l), text: l.replace(/^\s*[☐☑✔]\s*/, '') }));
export const listText = (items) => items.filter((i) => i.text.trim()).map((i) => `${i.done ? '☑' : '☐'} ${i.text.trim()}`).join('\n');
export const listItems = parts;

/** Eine unvollständige Adresse kommt nicht auf die Seite. Das muss am Feld stehen, sonst fehlt sie nach dem Anlegen ohne ein Wort. */
const checked = (field, options) => { field.input.addEventListener('change', () => field.setError(field.value.trim() ? urlProblem(field.value, options) : null)); return field; };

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
      const hint = q.hint || (q.rows > 1 ? t('A new line here is also a new line on the display.') : undefined);
      return box(q.rows > 1 ? textArea({ label: title, rows: q.rows, value: q.value, hint, onChange: put }) : textField({ label: title, value: q.value, hint, maxlength: 200, onChange: put }));
    }
    case 'photo': {
      const v = q.value; const slides = !!v.album;
      const kind = choiceField({ label: title === TITLE.photo ? t('One photo or changing photos?') : title, value: slides ? 'slides' : 'one', options: [{ value: 'slides', label: t('Changing photos') }, { value: 'one', label: t('One photo') }], onChange: (x) => { put(x === 'slides' ? { album: 'alle', everyMinutes: 1440, order: 'shuffle', first: v.name || context.photos[0]?.filename || '' } : { name: v.first || context.photos[0]?.filename || '' }); redraw(); } });
      if (!slides) return box(kind, h('div', { class: 'pages-foto' }, v.name && h('img', { src: at(url`/api/media/images/thumb/${v.name}`), alt: '' }), h('span', null, v.name ? context.names[v.name] || t('Selected photo') : t('No photo yet'))), small(v.name ? t('Another photo') : t('Choose photo'), async () => { const p = await choosePhoto(context); if (p) { put({ name: p.name }); redraw(); } }));
      const name = sourceName(v.album, context.albums) || t('Own selection');
      return box(kind, row({ title: name, text: t('{every} a new one, {order}', { every: everyText(v.everyMinutes ?? 180), order: (ORDERS.find(([o]) => o === v.order)?.[1] || t('Shuffled')).toLowerCase() }), icon: 'images', end: small(t('Change'), async () => { const made = await slideshowDialog({ title: t('Which photos should take turns?'), submit: t('Apply'), empty: true, value: { album: v.album, every: v.everyMinutes ?? EVERY[0][0], order: v.order || 'shuffle' } }); if (!made) return; know(context, made); put({ album: made.album, everyMinutes: made.every, order: made.order, first: made.first || v.first || '' }); redraw(); }) }),
        !context.photos.length && h('p', { class: 'feld__hinweis' }, t('There are no photos on the frame yet. As soon as you add some, they show up here by themselves.')));
    }
    case 'calendar': return box(q.value
      ? row({ title, text: calendarLabel(q.value), icon: 'calendar-days', end: small(t('Change'), async () => { const c = await chooseCalendar({ known: await knownCalendars(signal), current: q.value }); if (c) { put(c); redraw(); } }) })
      : [checked(textField({ label: t('Your calendar’s address'), optional: true, type: 'url', value: '', hint: t('Without a calendar this spot stays empty for now. You can connect one any time.'), onChange: (v) => { if (!urlProblem(v, { calendar: true })) put(v.trim()); } }), { calendar: true }), calendarHelp()]);
    case 'event': {
      if (q.value.other) return box(row({ title, text: q.value.other === 'calendar' ? t('The event comes from your calendar') : t('Several events in a row'), icon: 'timer' }), h('p', { class: 'feld__hinweis' }, t('You can change this under “Design freely”.')));
      if (q.value.since) {
        const now = { ...q.value }; const send = () => put({ ...now }); const when = /wann|\bwhen\b/i.test(q.ask);
        const praise = textField({ label: ROUND.text, optional: true, hint: ROUND.example, value: now.roundText, maxlength: 40, onChange: (v) => { now.roundText = v; send(); } }); praise.hidden = !now.round;
        return box(dateField({ label: when ? q.ask : t('Since when?'), hint: t('If the day is still ahead, the frame counts down to it.'), value: now.date, onChange: (v) => { if (v) { now.date = v; send(); } } }),
          now.unit && selectField({ label: t('Count in'), value: now.unit, options: UNITS, onChange: (v) => { now.unit = v; send(); } }),
          now.named && textField({ label: q.ask && !when ? q.ask : t('Caption'), value: now.label, maxlength: 40, onChange: (v) => { now.label = v; send(); } }),
          'round' in now && [switchField({ label: ROUND.label, hint: ROUND.hint, value: now.round, onChange: (v) => { now.round = v; praise.hidden = !v; send(); } }), praise]);
      }
      const now = { ...q.value, date: q.value.yearly ? nextDay(q.value.date) : q.value.date };
      const send = () => put({ ...now });
      const label = textField({ label: q.ask && !/wann|\bwhen\b/i.test(q.ask) ? q.ask : t('What are you counting down to?'), value: now.label, maxlength: 40, onChange: (v) => { now.label = v; send(); } });
      const date = dateField({ label: /wann|\bwhen\b/i.test(q.ask) ? q.ask : t('When is it?'), value: now.date, onChange: (v) => { now.date = v; if (v) send(); } });
      return box(q.value.named && label, date, switchField({ label: t('Every year|switch'), hint: t('After that it starts counting again.'), value: now.yearly, onChange: (v) => { now.yearly = v; if (now.date) send(); } }));
    }
    case 'place': {
      if (q.own) {
        const pick = (place) => { put(place); redraw(); }; const ask = q.ask || t('Where is the other place?');
        if (!q.value) return box(h('h3', null, ask), h('p', { class: 'feld__hinweis' }, t('For the weather there. Only applies to this page.')), placeSearch({ signal, onPick: pick }));
        return box(row({ title: ask, text: t('{name}, only on this page', { name: q.value.name || t('Other place') }), icon: 'map-pin', end: small(t('Change'), async () => { const c = await choosePlace({ place: q.value, ask: false, only: true, signal }); if (c) pick(c.place); }) }));
      }
      const set = async (place) => { await api.patch('/api/prefs', { place }); context.place = place; put(place); redraw(); };
      if (!context.place) return box(h('h3', null, t('Where is the frame?')), h('p', { class: 'feld__hinweis' }, t('For the weather. You only enter the place once.')), placeSearch({ signal, onPick: set }));
      const other = q.value && Math.abs(q.value.lat - context.place.lat) + Math.abs(q.value.lon - context.place.lon) > 0.04;
      return box(row({ title: t('Place'), text: other ? t('{name}, only on this page', { name: q.value.name || t('Other place') }) : t('{name}, used for the whole frame', { name: context.place.name }), icon: 'map-pin', end: small(t('Change'), async () => { const c = await choosePlace({ place: context.place, ask: false, signal }); if (c) await set(c.place); }) }));
    }
    case 'pickups': return box(h('h3', null, title), pickupsRow({ signal, props: () => q.value, onChange: (v) => { put(v); redraw(); } }));
    case 'people': return box(h('h3', null, title), peopleRow({ signal, onChange: () => put('') }));
    case 'state': return box(selectField({ label: title, hint: t('For public holidays.'), value: q.value || 'DE', options: Object.entries(STATES).map(([value, label]) => ({ value, label })), onChange: put }));
    case 'period': return box(choiceField({ label: title, value: q.value, options: [{ value: 'year', label: t('Year') }, { value: 'month', label: t('Month') }, { value: 'week', label: t('Week') }, { value: 'day', label: t('Day') }], onChange: put }));
    case 'news': {
      const own = q.value && !FEEDS.some(([, u]) => u === q.value); const field = h('div');
      const draw = (on) => fill(field, on && checked(textField({ label: t('Feed address'), type: 'url', value: own ? q.value : '', hint: t('Many news sites offer it under “RSS”.'), onChange: (v) => { if (!urlProblem(v)) put(v.trim()); } })));
      draw(own);
      return box(selectField({ label: t('Which news?'), value: own ? 'own' : q.value, options: [...(q.value ? [] : [{ value: '', label: t('Please choose') }]), ...FEEDS.map(([label, value]) => ({ value, label })), { value: 'own', label: t('Own address') }], onChange: (v) => { draw(v === 'own'); if (v && v !== 'own') put(v); } }), field);
    }
    case 'hass': if (isMark(q.value.entityId)) return box(q.ask && h('h3', null, q.ask), row({ title: 'Home Assistant', text: t('{place}, can only be changed there', { place: AT_HOME }), icon: 'house' }));
      return box(q.ask && h('h3', null, q.ask), entityField({ value: q.value.entityId, mode: q.value.hassMode, signal, onChange: (v) => put({ ...q.value, entityId: v }) }));
    case 'wifi': {
      const now = { ...q.value }; const send = () => put({ ...now });
      const word = passwordField({ label: t('Wi-Fi password'), autocomplete: 'off', optional: true, hint: t('Leave empty if the network is open. Anyone who sees the display can join it, so the guest Wi-Fi is best.'), onChange: (v) => { now.password = v; send(); } });
      word.value = now.password; // Das Feld übernimmt keinen Anfangswert
      return box(q.ask && h('h3', null, q.ask), textField({ label: t('Wi-Fi name'), value: now.ssid, maxlength: 32, spellcheck: false, onChange: (v) => { now.ssid = v; send(); } }),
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
      const input = h('input', { class: 'eingabe', type: 'text', value: item.text, maxlength: '60', enterkeyhint: 'next', aria: { label: t('Item {n}', { n: i + 1 }) }, on: { input: (e) => { item.text = e.target.value; send(); }, keydown: (e) => { if (e.key === 'Enter' && !e.isComposing) { e.preventDefault(); items.splice(i + 1, 0, { text: '', done: false }); draw(i + 1); } } } });
      return h('li', null, checkField({ label: h('span', { class: 'nur-vorlesen' }, t('{item} done', { item: item.text || t('Item {n}', { n: i + 1 }) })), value: item.done, onChange: (v) => { item.done = v; send(); } }), input, iconButton({ label: t('Remove {item}', { item: item.text || t('Item {n}', { n: i + 1 }) }), icon: 'x', onClick: () => { items.splice(i, 1); send(); draw(Math.max(0, i - 1)); } }));
    }));
    if (focus !== undefined) list.children[focus]?.querySelector('.eingabe')?.focus();
  };
  draw();
  return h('fieldset', { class: 'feld' }, h('legend', { class: 'feld__name' }, title), list, h('div', { class: 'knopfreihe' }, button({ label: t('Add item'), icon: 'plus', small: true, onClick: () => { items.push({ text: '', done: false }); draw(items.length - 1); } }), items.some((i) => i.done) && button({ label: t('Remove done items'), small: true, kind: 'quiet', onClick: () => { for (let i = items.length - 1; i >= 0; i--) if (items[i].done) items.splice(i, 1); send(); draw(); } })));
}
