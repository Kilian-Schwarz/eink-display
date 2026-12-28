// „Kalender verbinden“ und „Müllabfuhr verbinden“ von überall: führt zur Seite mit dem Feld, ergänzt es oder legt eine Seite an.
import { h } from '../core/dom.js';
import { link } from '../core/router.js';
import { shorten } from '../core/format.js';
import { hasPickups } from '../core/pickups.js';
import { frame } from '../core/status.js';
import { load, openDialog, row, skeleton } from '../core/ui.js';
import { hasCalendar } from './kalender.js';
import { fullPages } from './data.js';
import { t } from '../core/sprache.js';

const KINDS = {
  kalender: { type: 'widget_calendar', title: t('Connect calendar'), text: t('Where should your events appear?'), has: hasCalendar, there: t('Already shows a calendar, view or change it'), empty: t('Only the calendar is missing here'), fresh: [t('New page with events'), t('Choose a template, for example Week or Family'), `#seiten/neu?suche=${encodeURIComponent(t('Events|search word'))}`] },
  muell: { type: 'widget_pickups', title: t('Connect trash collection'), text: t('Where should it say which bin goes out?'), has: hasPickups, there: t('Already shows collections, view or change it'), empty: t('Only the trash calendar is missing here'), fresh: [t('New “Trash collection” page'), t('The next collections on a page of their own'), '#seiten/neu/muellabfuhr'] },
};

/** Wege zum Ziel, der kürzeste zuerst: [{ title, text, icon, href }]. pages: ganze Seiten, shownId: Seite auf dem Rahmen. */
export function ways(kind, pages, shownId) {
  const k = KINDS[kind];
  const fields = (page) => (page.elements || []).filter((e) => e.type === k.type && e.visible !== false);
  const name = (page) => t('“{name}”', { name: shorten(page.name, 40) });
  const found = pages.filter((p) => fields(p).length);
  const open = found.filter((p) => fields(p).some((e) => !k.has(e.properties)));
  const here = pages.find((p) => p.id === shownId) || pages.find((p) => p.active);
  return [
    ...[...open, ...found.filter((p) => !open.includes(p))].map((p) => ({ title: t('Page {name}', { name: name(p) }), text: open.includes(p) ? k.empty : k.there, icon: 'layout-dashboard', href: link('seiten', p.id) })),
    here && !found.includes(here) && { title: t('Add to {name}', { name: name(here) }), text: here.id === shownId ? t('This page is on the frame right now') : t('This is your default page'), icon: 'plus', href: link('seiten', here.id, 'gestalten', { dazu: k.type }) },
    { title: k.fresh[0], text: k.fresh[1], icon: 'layout-dashboard', href: k.fresh[2] },
  ].filter(Boolean);
}

export function connectDialog(kind) {
  const life = new AbortController();
  const area = h('div');
  const dialog = openDialog({ title: KINDS[kind].title, text: KINDS[kind].text, body: area });
  dialog.result.then(() => life.abort());
  load(area, fullPages, {
    signal: life.signal, placeholder: () => skeleton('zeilen', 3),
    render: (pages) => h('div', { class: 'zeilenliste' }, ways(kind, pages, frame.status?.shown?.page?.design).map(row)),
  });
}
