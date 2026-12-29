// Frühere Pläne: Liste, ansehen, ohne etwas zu ändern, und zurückholen.
//   #plan/verlauf          Liste
//   #plan/verlauf/<zeit>   ein Plan
import { api, url } from '../core/api.js';
import { fill, h, icon } from '../core/dom.js';
import { day, dayTime, plural, time } from '../core/format.js';
import { autoLoad, button, emptyState, load, notice, row, section, skeleton, undoBar } from '../core/ui.js';
import { isOccasion, periodText, showText, skipReason, whenText } from './model.js';
import { loadData } from './store.js';
import { t, tn } from '../core/sprache.js';

const PART = 50;
/** "2027-02-27T18-20-00" ist UTC. */
export const instantOf = (ts) => `${ts.slice(0, 11)}${ts.slice(11, 19).replaceAll('-', ':')}Z`;
export const countText = (description) => {
  const n = Number(/^(\d+) /.exec(description || '')?.[1] || 0);
  return n ? tn(n, '{n} entry', '{n} entries') : t('No entries');
};

const sorted = (v) => (Array.isArray(v) ? v.map(sorted) : v && typeof v === 'object' ? Object.fromEntries(Object.keys(v).sort().map((k) => [k, sorted(v[k])])) : v);
const same = (a, b) => JSON.stringify(sorted(a ?? null)) === JSON.stringify(sorted(b ?? null));

/** Was das Zurückholen ändert: { same, state: Map(id -> 'neu' | 'anders'), leaving: Namen, order } */
export function compare(old, now) {
  const state = new Map();
  const leaving = [];
  for (const key of ['entries', 'playlists']) {
    for (const x of old[key]) {
      const today = now[key].find((y) => y.id === x.id);
      if (!today) state.set(x.id, 'neu'); else if (!same(x, today)) state.set(x.id, 'anders');
    }
    leaving.push(...now[key].filter((x) => !old[key].some((y) => y.id === x.id)).map((x) => x.name));
  }
  const ids = (plan) => plan.entries.map((e) => e.id);
  const equal = !state.size && !leaving.length && same(old.default, now.default);
  const order = !same(ids(old), ids(now)) && !leaving.length && ![...state.values()].includes('neu');
  return { same: equal && !order, state, leaving, order };
}
const NOTES = { neu: t('No longer in the schedule today'), anders: t('Set up differently today') };

export async function historyView(root, ctx, ts) {
  if (ts) await onePlan(root, ctx, ts); else await list(root, ctx);
}

async function list(root, ctx) {
  const { signal } = ctx;
  ctx.setHeader({ title: t('Earlier schedules'), back: { label: t('Go to schedule'), href: '#plan' } });
  const get = (s, before) => api.get(`/api/plan/history?limit=${PART}${before ? `&before=${encodeURIComponent(before)}` : ''}`, { signal: s });
  await load(root, (s) => get(s), {
    signal, placeholder: () => skeleton('zeilen', 6),
    empty: (page) => !page.items.length && !page.damaged && emptyState({ icon: 'history', title: t('No earlier schedules yet'), text: t('With every change the frame keeps the old schedule. None of them are deleted.'), action: button({ label: t('Go to schedule'), href: '#plan' }) }),
    render: (page) => {
      const box = h('div', { class: 'stapel' });
      const rest = h('div');
      let { next, damaged } = page;
      let shownDay;
      let group;
      const add = (items) => items.map((item) => {
        const at = instantOf(item.timestamp);
        if (day(at) !== shownDay) {
          shownDay = day(at);
          group = h('div', { class: 'zeilenliste' });
          box.append(h('h2', { class: 'plan-tag' }, shownDay), group);
        }
        const el = row({ title: t('In use until {at}|clock', { at: time(at) }), text: countText(item.description), icon: 'history', href: url`#plan/verlauf/${item.timestamp}` });
        group.append(el);
        return el;
      });
      const warn = () => fill(rest, damaged > 0 && notice({ kind: 'warning', text: t('Some old schedules can’t be read anymore. The others are complete.') }));
      add(page.items);
      warn();
      const older = next && autoLoad({ signal, more: async () => {
        const old = await get(signal, next);
        add(old.items);
        next = old.next;
        damaged = Math.max(damaged, old.damaged);
        warn();
        return !!next;
      } });
      return h('div', { class: 'plan-verlauf' }, h('p', null, t('Open a schedule to have a look. Nothing changes yet.')), box, older, rest);
    },
  });
}

async function onePlan(root, ctx, ts) {
  const { signal } = ctx;
  const back = { label: t('All earlier schedules'), href: '#plan/verlauf' };
  ctx.setHeader({ title: t('Earlier schedule'), back });
  await load(root, async (s) => { const [data, old] = await Promise.all([loadData(s), api.get(url`/api/plan/history/${ts}`, { signal: s })]); return { data, old: old.plan }; }, {
    signal, placeholder: () => skeleton('zeilen', 6),
    render: ({ data, old }) => {
      ctx.setHeader({ title: t('Schedule until {dayTime}', { dayTime: dayTime(instantOf(ts)) }), back });
      const diff = compare(old, data.plan);
      const line = (id, title, text, show) => {
        const skip = show && skipReason(show, data.catalog, old.playlists);
        return h('li', { class: 'plan-eintrag' }, h('div', { class: 'plan-alt' }, h('strong', null, title), text.map((t) => h('span', null, t)), diff.state.has(id) && h('span', { class: 'plan-alt__marke' }, NOTES[diff.state.get(id)])),
          skip && h('p', { class: 'plan-hinweis plan-hinweis--warnung' }, icon('triangle-alert', { size: 18 }), h('span', null, t('Would be skipped. {skip}', { skip }))));
      };
      const entry = (e) => line(e.id, e.name, [whenText(e.when), t('Shows: {show}', { show: showText(e.show, data.catalog, old.playlists) }), ...(e.enabled ? [] : [t('Off')])], e.enabled && e.show);
      const group = (title, items, draw) => items.length > 0 && section({ title, children: h('ol', { class: 'plan-liste' }, items.map(draw)) });
      const occasions = old.entries.filter(isOccasion);
      const weekly = old.entries.filter((e) => !isOccasion(e));
      const restore = button({ label: t('Restore this schedule'), icon: 'undo-2', kind: 'main', busy: t('Restoring'), onClick: async () => {
        let before;
        await data.save((plan) => { before = plan; return old; });
        undoBar({ text: t('Earlier schedule restored'), undo: () => data.save(() => before) });
        ctx.navigate('#plan');
      } });
      return h('div', { class: 'plan-seite' },
        diff.same ? notice({ kind: 'info', text: t('This schedule is the same as the current one.') }) : h('div', { class: 'stapel' },
          diff.leaving.length > 0 && h('p', null, t('Restoring it removes: {x1}.', { x1: diff.leaving.map((name) => t('“{name}”', { name })).join(', ') })),
          diff.order && h('p', null, t('The order is different from today.')),
          h('div', null, restore),
          h('p', { class: 'feld__hinweis' }, t('The current schedule is kept with the earlier schedules.'))),
        group(t('On special days'), occasions, entry),
        group(t('Every week'), weekly, entry),
        !old.entries.length && h('p', { class: 'plan-leise' }, t('This schedule had no entries.')),
        section({ title: t('The rest of the time'), children: h('p', null, old.default ? showText(old.default, data.catalog, old.playlists) : t('The default page')) }),
        group(t('Sequences'), old.playlists, (p) => line(p.id, p.name, [`${periodText(p.every_minutes)}: ${p.items.map((i) => showText(i, data.catalog, old.playlists)).join(', ')}`])));
    },
  });
}
