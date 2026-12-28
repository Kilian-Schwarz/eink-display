// Müllkalender verbinden: Datei vom Entsorger oder Adresse. Die Datei liest der Rahmen, gespeichert werden nur Tage und Tonnen.
import { remote } from '../core/basis.js';
import { isMark } from '../core/marken.js';
import { api, errorText, isAborted } from '../core/api.js';
import { fill, h } from '../core/dom.js';
import { filePicker, form, textField } from '../core/fields.js';
import { todayHere } from '../core/format.js';
import { andList, byDay, fullDay, lastDay, ownDays, shortDay } from '../core/pickups.js';
import { button, notice, openDialog, problem, row, spinner } from '../core/ui.js';
import { calendarLabel } from './choose.js';
import { urlProblem } from './model.js';
import { t, tn } from '../core/sprache.js';

const dayList = (days) => h('ul', { class: 'pages-tonnen' }, days.map((x) => h('li', null, h('strong', null, shortDay(x.day)), ` ${andList(x.titles)}`)));

/** Liefert { pickups } oder { icalUrl }, sonst nichts. */
export function choosePickups({ current = {}, signal } = {}) {
  const area = h('div', { class: 'stapel' });
  const dialog = openDialog({ title: current.icalUrl || ownDays(current).length ? t('Change trash calendar') : t('Connect trash calendar'), body: area });
  const start = (error) => {
    const field = textField({ label: t('Calendar address'), type: 'url', value: isMark(current.icalUrl) ? '' : current.icalUrl || '', hint: t('It starts with https:// or webcal://') });
    fill(area,
      h('p', null, t('Look for “collection calendar” on your waste company’s website. It is usually offered as a file or an address.')),
      error && problem(error),
      h('h3', null, t('As a file')),
      filePicker({ label: t('Choose file'), icon: 'upload', accept: '.ics,.ical,text/calendar', hint: t('It ends in .ics. The frame only remembers the days and bins.'), onFiles: ([file]) => read(file) }),
      h('h3', null, t('As an address')),
      form({ fields: [field], submit: t('Use address'), check: () => { const text = urlProblem(field.value, { calendar: true }); return [text && [field, text]]; }, onSubmit: () => dialog.close({ icalUrl: field.value.trim() }) }));
  };
  const read = async (file) => {
    fill(area, spinner(t('Reading the file')));
    try {
      const body = new FormData(); body.append('file', file, 'kalender.ics');
      const { pickups } = await api.upload('/api/pickups', body, { signal });
      const days = byDay(pickups, todayHere());
      const take = button({ label: t('Use these dates'), kind: 'main', onClick: () => dialog.close({ pickups }) });
      fill(area, h('p', null, tn(days.length, '{n} collection day until {end}. Up next:', '{n} collection days until {end}. Up next:', { end: fullDay(lastDay({ pickups })) })), dayList(days.slice(0, 5)),
        h('div', { class: 'knopfreihe' }, take, button({ label: t('Another file'), onClick: () => start() })));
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
  const text = own.length ? (days.length ? t('From a file, until {end}', { end: fullDay(lastDay(p)) }) : t('From a file, ended on {end}', { end: fullDay(lastDay(p)) })) : p.icalUrl ? calendarLabel(p.icalUrl) : t('None yet');
  const there = own.length > 0 || !!p.icalUrl;
  const result = h('div', { role: 'status' });
  const show = async () => {
    fill(result);
    let list = days.slice(0, 5);
    if (!own.length) {
      const { content } = await api.post('/api/widget_content', { type: 'widget_pickups', properties: { icalUrl: props().icalUrl, layout: 'list', count: 5 }, ...(isMark(props().icalUrl) && where()) }, { signal, timeout: 30000 });
      if (content?.trim()) { fill(result, h('div', { class: 'pages-daten' }, h('strong', null, t('This is what comes through:')), h('pre', { tabindex: '0' }, content))); return; }
      list = [];
    }
    fill(result, list.length ? dayList(list) : notice({ kind: 'warning', text: [t('No collection days are coming through. Check the calendar above.'), remote && t('The frame can only reach some addresses if you enter them at home.')].filter(Boolean).join(' ') }));
  };
  return h('div', { class: 'stapel' },
    row({ title: t('Trash calendar'), text, icon: 'calendar-days', end: button({ label: there ? t('Change') : t('Connect'), small: true, onClick: async () => { const v = await choosePickups({ current: props(), signal }); if (v) onChange(v); } }) }),
    there && (!isMark(p.icalUrl) || where().page) && h('div', null, button({ label: t('Show next collections'), icon: 'refresh-cw', busy: t('Loading'), onClick: async () => { try { await show(); } catch (error) { if (!isAborted(error)) fill(result, notice({ kind: 'warning', text: errorText(error) })); } } }), result));
}
