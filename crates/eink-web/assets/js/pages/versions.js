// Frühere Fassungen einer Seite: ansehen, ohne etwas zu ändern, und zurückholen.
import { api, url } from '../core/api.js';
import { fill, h } from '../core/dom.js';
import { day, dayTime, plural, time } from '../core/format.js';
import { panelView } from '../core/panel.js';
import { autoLoad, button, emptyState, load, notice, problem, skeleton } from '../core/ui.js';
import { hint } from '../core/thumbs.js';
import { picture } from './data.js';

const PART = 50;

/** 2027-02-27T18-20-00 ist die Uhrzeit des Rahmens in UTC, wie im Verlauf abgelegt. */
export async function versionsView(root, ctx, id) {
  const { signal } = ctx;
  const editor = ctx.link('seiten', id);
  ctx.setHeader({ title: 'Frühere Fassungen', back: { label: 'Zur Seite', href: editor } });
  await load(root, async (s) => { const [design, list] = await Promise.all([api.get(url`/api/designs/${id}`, { signal: s }), api.get(url`/api/designs/${id}/history` + `?limit=${PART}`, { signal: s })]); return { design, page: list }; }, {
    signal, placeholder: () => skeleton('zeilen', 6),
    empty: ({ page }) => !page.items.length && emptyState({ icon: 'history', title: 'Noch keine früheren Fassungen', text: 'Bei jedem Speichern hebt der Rahmen den alten Stand auf. Davon wird nichts gelöscht.', action: button({ label: 'Zur Seite', href: editor }) }),
    render: ({ design, page }) => {
      ctx.setHeader({ title: `Frühere Fassungen von „${design.name}“`, back: { label: 'Zur Seite', href: editor } });
      const view = panelView({ alt: 'Frühere Fassung' });
      const text = h('div', { class: 'stapel' });
      let running;
      const open = async (entry, item) => {
        running?.abort();
        running = new AbortController();
        signal.addEventListener('abort', () => running.abort(), { once: true });
        const mine = running.signal;
        for (const b of items) b.setAttribute('aria-pressed', String(b === item));
        hint(view, { version: [id, entry.timestamp] }, { signal: mine });
        if (!text.firstChild) fill(text, h('p', { role: 'status' }, 'Fassung wird geladen'));
        try {
          const old = await api.get(url`/api/designs/${id}/history/${entry.timestamp}`, { signal: mine });
          if (mine.aborted) return;
          const when = dayTime(old.saved_at);
          const count = old.design.elements.length;
          fill(text, h('h2', null, `Stand von ${when}`), h('p', null, count ? `„${old.design.name}“ mit ${plural(count, 'Element', 'Elementen')}` : old.design.nur_zuhause ? 'Hier steht dein WLAN-Passwort. Darum siehst du diese Fassung nur zu Hause.' : 'In dieser Fassung war die Seite leer.'),
            button({ label: 'Diese Fassung zurückholen', icon: 'undo-2', kind: 'main', busy: 'Wird zurückgeholt', onClick: async () => { await api.post(url`/api/designs/${id}/history/${entry.timestamp}/restore`); ctx.navigate(ctx.link('seiten', id, { zurueck: old.saved_at })); } }),
            h('p', { class: 'feld__hinweis' }, 'Der jetzige Stand bleibt hier als eigene Fassung erhalten.'));
          await picture({ inline: old.design }, { clientId: 'verlauf', signal: mine, onPicture: (a) => view.show(a, { alt: `Stand von ${when}` }) });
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
          group = h('div', { class: 'zeilenliste', role: 'group', aria: { label: `Fassungen ${shownDay}` } });
          box.append(h('h3', null, shownDay), group);
        }
        const b = h('button', { class: 'zeile pages-fassung', type: 'button', aria: { pressed: false }, on: { click: () => open(entry, b) } }, h('span', { class: 'zeile__text' }, h('strong', null, `${time(at)} Uhr`), countOf(entry) && h('small', null, countOf(entry))));
        items.push(b);
        group.append(b);
        return b;
      });
      const rest = h('div', { class: 'stapel' });
      let { next, damaged } = page;
      const foot = () => fill(rest,
        damaged > 0 && notice({ kind: 'warning', text: 'Einige alte Fassungen lassen sich nicht mehr lesen. Die übrigen sind vollständig.' }),
        !next && page.total > PART && h('p', { class: 'feld__hinweis' }, `Das waren alle ${plural(page.total, 'Fassung', 'Fassungen')}.`));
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
const countOf = (entry) => { const n = / - (\d+) elements$/.exec(entry.description || '')?.[1]; return n && (n === '0' ? 'Leere Seite' : plural(Number(n), 'Element', 'Elemente')); };
export const stamp = (ts) => `${ts.slice(0, 11)}${ts.slice(11, 19).replaceAll('-', ':')}Z`;
