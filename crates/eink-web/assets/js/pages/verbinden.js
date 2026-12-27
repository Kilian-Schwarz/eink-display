// „Kalender verbinden“ und „Müllabfuhr verbinden“ von überall: führt zur Seite mit dem Feld, ergänzt es oder legt eine Seite an.
import { h } from '../core/dom.js';
import { link } from '../core/router.js';
import { shorten } from '../core/format.js';
import { hasPickups } from '../core/pickups.js';
import { frame } from '../core/status.js';
import { load, openDialog, row, skeleton } from '../core/ui.js';
import { hasCalendar } from './kalender.js';
import { fullPages } from './data.js';

const KINDS = {
  kalender: { type: 'widget_calendar', title: 'Kalender verbinden', text: 'Wo sollen deine Termine stehen?', has: hasCalendar, there: 'Zeigt schon einen Kalender, ansehen oder ändern', empty: 'Hier fehlt nur noch der Kalender', fresh: ['Neue Seite mit Terminen', 'Vorlage aussuchen, zum Beispiel Woche oder Familie', '#seiten/neu?suche=Termine'] },
  muell: { type: 'widget_pickups', title: 'Müllabfuhr verbinden', text: 'Wo soll stehen, welche Tonne raus muss?', has: hasPickups, there: 'Zeigt schon die Abfuhr, ansehen oder ändern', empty: 'Hier fehlt nur noch der Müllkalender', fresh: ['Neue Seite „Müllabfuhr“', 'Die nächsten Termine auf einer eigenen Seite', '#seiten/neu/muellabfuhr'] },
};

/** Wege zum Ziel, der kürzeste zuerst: [{ title, text, icon, href }]. pages: ganze Seiten, shownId: Seite auf dem Rahmen. */
export function ways(kind, pages, shownId) {
  const k = KINDS[kind];
  const fields = (page) => (page.elements || []).filter((e) => e.type === k.type && e.visible !== false);
  const name = (page) => `„${shorten(page.name, 40)}“`;
  const found = pages.filter((p) => fields(p).length);
  const open = found.filter((p) => fields(p).some((e) => !k.has(e.properties)));
  const here = pages.find((p) => p.id === shownId) || pages.find((p) => p.active);
  return [
    ...[...open, ...found.filter((p) => !open.includes(p))].map((p) => ({ title: `Seite ${name(p)}`, text: open.includes(p) ? k.empty : k.there, icon: 'layout-dashboard', href: link('seiten', p.id) })),
    here && !found.includes(here) && { title: `Auf ${name(here)} ergänzen`, text: here.id === shownId ? 'Diese Seite hängt gerade im Rahmen' : 'Das ist deine Standardseite', icon: 'plus', href: link('seiten', here.id, 'gestalten', { dazu: k.type }) },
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
