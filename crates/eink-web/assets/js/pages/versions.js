// Frühere Fassungen einer Seite: ansehen, ohne etwas zu ändern, und zurückholen.
import { api, url } from '../core/api.js';
import { fill, h } from '../core/dom.js';
import { clock, day, dayTime } from '../core/format.js';
import { panelView } from '../core/panel.js';
import { autoLoad, button, emptyState, load, notice, problem, skeleton } from '../core/ui.js';
import { hint } from '../core/thumbs.js';
import { picture } from './data.js';
import { t, tn } from '../core/sprache.js';

const PART = 50;

/** 2027-02-27T18-20-00 ist die Uhrzeit des Rahmens in UTC, wie im Verlauf abgelegt. */
export async function versionsView(root, ctx, id) {
  const { signal } = ctx;
  const editor = ctx.link('seiten', id);
  ctx.setHeader({ title: t('Earlier versions'), back: { label: t('Back to page'), href: editor } });
  await load(root, async (s) => { const [design, list] = await Promise.all([api.get(url`/api/designs/${id}`, { signal: s }), api.get(url`/api/designs/${id}/history` + `?limit=${PART}`, { signal: s })]); return { design, page: list }; }, {
    signal, placeholder: () => skeleton('zeilen', 6),
    empty: ({ page }) => !page.items.length && emptyState({ icon: 'history', title: t('No earlier versions yet'), text: t('Each time you save, the frame keeps the version before. None of them are deleted.'), action: button({ label: t('Back to page'), href: editor }) }),
    render: ({ design, page }) => {
      ctx.setHeader({ title: t('Earlier versions of “{name}”', { name: design.name }), back: { label: t('Back to page'), href: editor } });
      const view = panelView({ alt: t('Earlier version') });
      const text = h('div', { class: 'stapel' });
      let running;
      const open = async (entry, item) => {
        running?.abort();
        running = new AbortController();
        signal.addEventListener('abort', () => running.abort(), { once: true });
        const mine = running.signal;
        for (const b of items) b.setAttribute('aria-pressed', String(b === item));
        hint(view, { version: [id, entry.timestamp] }, { signal: mine });
        if (!text.firstChild) fill(text, h('p', { role: 'status' }, t('Loading version')));
        try {
          const old = await api.get(url`/api/designs/${id}/history/${entry.timestamp}`, { signal: mine });
          if (mine.aborted) return;
          const when = dayTime(old.saved_at);
          const count = old.design.elements.length;
          fill(text, h('h2', null, t('Version from {when}', { when })), h('p', null, count ? tn(count, '“{name}” with {n} element', '“{name}” with {n} elements', { name: old.design.name }) : old.design.nur_zuhause ? t('This one contains your Wi-Fi password, so you can only see it at home.') : t('The page was empty in this version.')),
            button({ label: t('Restore this version'), icon: 'undo-2', kind: 'main', busy: t('Restoring'), onClick: async () => { await api.post(url`/api/designs/${id}/history/${entry.timestamp}/restore`); ctx.navigate(ctx.link('seiten', id, { zurueck: old.saved_at })); } }),
            h('p', { class: 'feld__hinweis' }, t('What you have now is kept here as its own version.')));
          await picture({ inline: old.design }, { clientId: 'verlauf', signal: mine, onPicture: (a) => view.show(a, { alt: t('Version from {when}', { when }) }) });
        } catch (error) { if (error.kind !== 'aborted' && !mine.aborted) fill(text, problem(error, { retry: () => open(entry, item) })); }
      };
      const items = [];
      const box = h('div', { class: 'pages-tage' });
      let group;
      let shownDay;
      const add = (entries) => entries.map((entry) => {
        const at = stamp(entry.timestamp);
        if (day(at) !== shownDay) {
          shownDay = day(at);
          group = h('div', { class: 'zeilenliste', role: 'group', aria: { label: t('Versions {shownDay}', { shownDay }) } });
          box.append(h('h3', null, shownDay), group);
        }
        const b = h('button', { class: 'zeile pages-fassung', type: 'button', aria: { pressed: false }, on: { click: () => open(entry, b) } }, h('span', { class: 'zeile__text' }, h('strong', null, clock(at)), countOf(entry) && h('small', null, countOf(entry))));
        items.push(b);
        group.append(b);
        return b;
      });
      const rest = h('div', { class: 'stapel' });
      let { next, damaged } = page;
      const foot = () => fill(rest,
        damaged > 0 && notice({ kind: 'warning', text: t('Some old versions can no longer be read. The others are complete.') }),
        !next && page.total > PART && h('p', { class: 'feld__hinweis' }, tn(page.total, 'That was {n} version in all.', 'Those were all {n} versions.')));
      add(page.items);
      foot();
      const older = next && autoLoad({ signal, more: async () => {
        const old = await api.get(url`/api/designs/${id}/history` + `?limit=${PART}&before=${encodeURIComponent(next)}`, { signal });
        add(old.items);
        next = old.next;
        damaged = Math.max(damaged, old.damaged);
        foot();
        return !!next;
      } });
      open(page.items[0], items[0]);
      return h('div', { class: 'pages-verlauf' }, h('div', { class: 'stapel' }, view, text), h('div', { class: 'stapel' }, box, older, rest));
    },
  });
}
const countOf = (entry) => { const n = / - (\d+) elements$/.exec(entry.description || '')?.[1]; return n && (n === '0' ? t('Empty page') : tn(Number(n), '{n} element', '{n} elements')); };
export const stamp = (ts) => `${ts.slice(0, 11)}${ts.slice(11, 19).replaceAll('-', ':')}Z`;
