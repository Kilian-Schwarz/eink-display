// Seiten zum Aussuchen, nach Ordnern gruppiert (Plan und "Etwas anderes zeigen").
import { h, icon } from './dom.js';
import { folderOf, pickGroups } from './folders.js';
import { t, tn } from './sprache.js';
import { frame } from './status.js';
import { row } from './ui.js';

/** pageChoices(designs, folders, { onPick(design), current: id }) */
export function pageChoices(designs, folders, { onPick, current = null }) {
  const shownId = frame.status?.shown?.page?.design;
  const { top, groups } = pickGroups(designs, folders, shownId);
  const note = (d, inside) => [
    d.id === current && t('Selected now'),
    d.id === shownId && t('On the frame now'),
    d.active && t('Default page'),
    !inside && folderOf(d, folders) && t('In folder “{name}”', { name: folderOf(d, folders).name }),
  ].filter(Boolean).join(' · ') || undefined;
  const rows = (list, inside) => h('div', { class: 'zeilenliste' }, list.map((d) => row({ title: d.name, text: note(d, inside), icon: 'layout-dashboard', onClick: () => onPick(d) })));
  return h('div', { class: 'ordner-wahl' },
    top.length > 0 && rows(top),
    groups.map((g) => h('details', { class: 'aufklapper', open: g.pages.some((d) => d.id === current) || undefined },
      h('summary', null, icon('chevron-right', { size: 20 }), icon('folder', { size: 20 }), h('span', null, h('strong', null, g.name), h('small', null, tn(g.pages.length, '{n} page', '{n} pages')))),
      h('div', { class: 'aufklapper__inhalt' }, rows(g.pages, true)))));
}
