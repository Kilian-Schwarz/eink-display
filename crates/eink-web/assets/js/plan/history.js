// Frühere Pläne: Liste, ansehen, ohne etwas zu ändern, und zurückholen.
//   #plan/verlauf          Liste
//   #plan/verlauf/<zeit>   ein Plan
import { api, url } from '../core/api.js';
import { fill, h, icon } from '../core/dom.js';
import { day, dayTime, plural, time } from '../core/format.js';
import { autoLoad, button, emptyState, load, notice, row, section, skeleton, undoBar } from '../core/ui.js';
import { isOccasion, periodText, showText, skipReason, whenText } from './model.js';
import { loadData } from './store.js';

const PART = 50;
/** "2027-02-27T18-20-00" ist UTC. */
export const instantOf = (ts) => `${ts.slice(0, 11)}${ts.slice(11, 19).replaceAll('-', ':')}Z`;
export const countText = (description) => {
  const n = Number(/^(\d+) /.exec(description || '')?.[1] || 0);
  return n ? plural(n, 'Eintrag', 'Einträge') : 'Ohne Einträge';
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
const NOTES = { neu: 'Steht heute nicht mehr im Plan', anders: 'Ist heute anders eingestellt' };

export async function historyView(root, ctx, ts) {
  if (ts) await onePlan(root, ctx, ts); else await list(root, ctx);
}

async function list(root, ctx) {
  const { signal } = ctx;
  ctx.setHeader({ title: 'Frühere Pläne', back: { label: 'Zum Plan', href: '#plan' } });
  const get = (s, before) => api.get(`/api/plan/history?limit=${PART}${before ? `&before=${encodeURIComponent(before)}` : ''}`, { signal: s });
  await load(root, (s) => get(s), {
    signal, placeholder: () => skeleton('zeilen', 6),
    empty: (page) => !page.items.length && !page.damaged && emptyState({ icon: 'history', title: 'Noch keine früheren Pläne', text: 'Bei jeder Änderung hebt der Rahmen den alten Plan auf. Davon wird nichts gelöscht.', action: button({ label: 'Zum Plan', href: '#plan' }) }),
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
        const el = row({ title: `Galt bis ${time(at)} Uhr`, text: countText(item.description), icon: 'history', href: url`#plan/verlauf/${item.timestamp}` });
        group.append(el);
        return el;
      });
      const warn = () => fill(rest, damaged > 0 && notice({ kind: 'warning', text: 'Einige alte Pläne lassen sich nicht mehr lesen. Die übrigen sind vollständig.' }));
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
      return h('div', { class: 'plan-verlauf' }, h('p', null, 'Öffne einen Plan, um ihn anzusehen. Dabei ändert sich noch nichts.'), box, older, rest);
    },
  });
}

async function onePlan(root, ctx, ts) {
  const { signal } = ctx;
  const back = { label: 'Alle früheren Pläne', href: '#plan/verlauf' };
  ctx.setHeader({ title: 'Früherer Plan', back });
  await load(root, async (s) => { const [data, old] = await Promise.all([loadData(s), api.get(url`/api/plan/history/${ts}`, { signal: s })]); return { data, old: old.plan }; }, {
    signal, placeholder: () => skeleton('zeilen', 6),
    render: ({ data, old }) => {
      ctx.setHeader({ title: `Plan bis ${dayTime(instantOf(ts))}`, back });
      const diff = compare(old, data.plan);
      const line = (id, title, text, show) => {
        const skip = show && skipReason(show, data.catalog, old.playlists);
        return h('li', { class: 'plan-eintrag' }, h('div', { class: 'plan-alt' }, h('strong', null, title), text.map((t) => h('span', null, t)), diff.state.has(id) && h('span', { class: 'plan-alt__marke' }, NOTES[diff.state.get(id)])),
          skip && h('p', { class: 'plan-hinweis plan-hinweis--warnung' }, icon('triangle-alert', { size: 18 }), h('span', null, `Würde übersprungen. ${skip}`)));
      };
      const entry = (e) => line(e.id, e.name, [whenText(e.when), `Zeigt: ${showText(e.show, data.catalog, old.playlists)}`, ...(e.enabled ? [] : ['Ausgeschaltet'])], e.enabled && e.show);
      const group = (title, items, draw) => items.length > 0 && section({ title, children: h('ol', { class: 'plan-liste' }, items.map(draw)) });
      const occasions = old.entries.filter(isOccasion);
      const weekly = old.entries.filter((e) => !isOccasion(e));
      const restore = button({ label: 'Diesen Plan zurückholen', icon: 'undo-2', kind: 'main', busy: 'Wird zurückgeholt', onClick: async () => {
        const before = data.plan;
        await data.save(() => old);
        undoBar({ text: 'Früherer Plan zurückgeholt', undo: () => data.save(() => before) });
        ctx.navigate('#plan');
      } });
      return h('div', { class: 'plan-seite' },
        diff.same ? notice({ kind: 'info', text: 'Dieser Plan gleicht dem jetzigen.' }) : h('div', { class: 'stapel' },
          diff.leaving.length > 0 && h('p', null, `Nach dem Zurückholen fehlt: ${diff.leaving.map((n) => `„${n}“`).join(', ')}.`),
          diff.order && h('p', null, 'Die Reihenfolge ist anders als heute.'),
          h('div', null, restore),
          h('p', { class: 'feld__hinweis' }, 'Der jetzige Plan bleibt bei den früheren Plänen erhalten.')),
        group('An besonderen Tagen', occasions, entry),
        group('Jede Woche', weekly, entry),
        !old.entries.length && h('p', { class: 'plan-leise' }, 'In diesem Plan stand kein Eintrag.'),
        section({ title: 'Sonst immer', children: h('p', null, old.default ? showText(old.default, data.catalog, old.playlists) : 'Die Standardseite') }),
        group('Abfolgen', old.playlists, (p) => line(p.id, p.name, [`${periodText(p.every_minutes)}: ${p.items.map((i) => showText(i, data.catalog, old.playlists)).join(', ')}`])));
    },
  });
}
