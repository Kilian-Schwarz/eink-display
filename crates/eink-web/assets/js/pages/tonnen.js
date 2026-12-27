// Müllkalender verbinden: Datei vom Entsorger oder Adresse. Die Datei liest der Rahmen, gespeichert werden nur Tage und Tonnen.
import { remote } from '../core/basis.js';
import { isMark } from '../core/marken.js';
import { api, errorText, isAborted } from '../core/api.js';
import { fill, h } from '../core/dom.js';
import { filePicker, form, textField } from '../core/fields.js';
import { plural, todayHere } from '../core/format.js';
import { andList, byDay, fullDay, lastDay, ownDays, shortDay } from '../core/pickups.js';
import { button, notice, openDialog, problem, row, spinner } from '../core/ui.js';
import { calendarLabel } from './choose.js';
import { urlProblem } from './model.js';

const dayList = (days) => h('ul', { class: 'pages-tonnen' }, days.map((x) => h('li', null, h('strong', null, shortDay(x.day)), ` ${andList(x.titles)}`)));

/** Liefert { pickups } oder { icalUrl }, sonst nichts. */
export function choosePickups({ current = {}, signal } = {}) {
  const area = h('div', { class: 'stapel' });
  const dialog = openDialog({ title: current.icalUrl || ownDays(current).length ? 'Müllkalender ändern' : 'Müllkalender verbinden', body: area });
  const start = (error) => {
    const field = textField({ label: 'Adresse des Kalenders', type: 'url', value: isMark(current.icalUrl) ? '' : current.icalUrl || '', hint: 'Sie beginnt mit https:// oder webcal://' });
    fill(area,
      h('p', null, 'Suche auf der Seite deines Entsorgers nach „Abfuhrkalender“. Dort gibt es ihn meist als Datei oder als Adresse.'),
      error && problem(error),
      h('h3', null, 'Als Datei'),
      filePicker({ label: 'Datei aussuchen', icon: 'upload', accept: '.ics,.ical,text/calendar', hint: 'Sie endet auf .ics. Der Rahmen merkt sich nur Tage und Tonnen.', onFiles: ([file]) => read(file) }),
      h('h3', null, 'Als Adresse'),
      form({ fields: [field], submit: 'Adresse übernehmen', check: () => { const text = urlProblem(field.value, { calendar: true }); return [text && [field, text]]; }, onSubmit: () => dialog.close({ icalUrl: field.value.trim() }) }));
  };
  const read = async (file) => {
    fill(area, spinner('Die Datei wird gelesen'));
    try {
      const body = new FormData(); body.append('file', file, 'kalender.ics');
      const { pickups } = await api.upload('/api/pickups', body, { signal });
      const days = byDay(pickups, todayHere());
      const take = button({ label: 'Termine übernehmen', kind: 'main', onClick: () => dialog.close({ pickups }) });
      fill(area, h('p', null, `${plural(days.length, 'Abfuhrtag', 'Abfuhrtage')} bis ${fullDay(lastDay({ pickups }))}. Die nächsten:`), dayList(days.slice(0, 5)),
        h('div', { class: 'knopfreihe' }, take, button({ label: 'Andere Datei', onClick: () => start() })));
      take.focus({ preventScroll: true });
    } catch (error) { if (!isAborted(error)) start(error); }
  };
  start();
  return dialog.result;
}

/** Zeile „Müllkalender“ mit Knopf und, auf Wunsch, den nächsten Terminen. props() liefert den aktuellen Stand. */
/** where(): { page, element } des gespeicherten Elements, damit der Rahmen unterwegs die Adresse einsetzen kann */
export function pickupsRow({ props, onChange, signal, where = () => ({}) }) {
  const p = props(); const own = ownDays(p); const today = todayHere();
  const days = byDay(own, today);
  const text = own.length ? (days.length ? `Aus einer Datei, bis ${fullDay(lastDay(p))}` : `Aus einer Datei, zu Ende seit ${fullDay(lastDay(p))}`) : p.icalUrl ? calendarLabel(p.icalUrl) : 'Noch keiner';
  const there = own.length > 0 || !!p.icalUrl;
  const result = h('div', { role: 'status' });
  const show = async () => {
    fill(result);
    let list = days.slice(0, 5);
    if (!own.length) {
      const { content } = await api.post('/api/widget_content', { type: 'widget_pickups', properties: { icalUrl: props().icalUrl, layout: 'list', count: 5 }, ...(isMark(props().icalUrl) && where()) }, { signal, timeout: 30000 });
      if (content?.trim()) { fill(result, h('div', { class: 'pages-daten' }, h('strong', null, 'Das kommt an:'), h('pre', { tabindex: '0' }, content))); return; }
      list = [];
    }
    fill(result, list.length ? dayList(list) : notice({ kind: 'warning', text: `Es kommt kein Termin an. Prüfe den Kalender darüber.${remote ? ' Manche Adressen erreicht der Rahmen nur, wenn du sie zu Hause einträgst.' : ''}` }));
  };
  return h('div', { class: 'stapel' },
    row({ title: 'Müllkalender', text, icon: 'calendar-days', end: button({ label: there ? 'Ändern' : 'Verbinden', small: true, onClick: async () => { const v = await choosePickups({ current: props(), signal }); if (v) onChange(v); } }) }),
    there && (!isMark(p.icalUrl) || where().page) && h('div', null, button({ label: 'Nächste Termine zeigen', icon: 'refresh-cw', busy: 'Wird geladen', onClick: async () => { try { await show(); } catch (error) { if (!isAborted(error)) fill(result, notice({ kind: 'warning', text: errorText(error) })); } } }), result));
}
