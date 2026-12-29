// "Was läuft wann": ein Tag, Abschnitt für Abschnitt mit echtem Panelbild und Grund.
import { api, isAborted } from '../core/api.js';
import { can } from '../core/basis.js';
import { h, fill } from '../core/dom.js';
import { dateField } from '../core/fields.js';
import { time, wallNow } from '../core/format.js';
import { panelView, renderPage } from '../core/panel.js';
import { hint } from '../core/thumbs.js';
import { pageTitle } from '../core/start.js';
import { autoLoad, button, load, openDialog, problem, row, section, skeleton } from '../core/ui.js';
import { addDays, fullDate, minuteOf, skipReason, upcoming, why, nearDay } from './model.js';
import { thumb } from './thumb.js';
import { t } from '../core/sprache.js';

const FIRST = 12;
const LONG = [t('Sunday'), t('Monday'), t('Tuesday'), t('Wednesday'), t('Thursday'), t('Friday'), t('Saturday')];

export function calendar(data, ctx) {
  const today = wallNow(data.zone).date;
  const wanted = ctx.route.query.tag;
  const day = /^\d{4}-\d\d-\d\d$/.test(wanted || '') && !Number.isNaN(Date.parse(wanted)) ? wanted : today;
  const href = (d) => `#plan/kalender?tag=${d}`;
  const go = (d) => ctx.navigate(href(d), { replace: true });
  const title = `${LONG[new Date(`${day}T12:00:00Z`).getUTCDay()]}, ${fullDate(day)}`;
  const list = h('div', { class: 'plan-verlauf' });
  // Beim Tippen ist schon jede Ziffer ein gültiger Tag. Dann erst mit Enter oder beim Verlassen wechseln.
  let typing = false;
  const jump = (v) => { if (v >= '2000' && v !== day) go(v); };
  const picker = dateField({ label: t('Pick a day'), value: day, onChange: (v) => { if (!typing) jump(v); } });
  picker.input.addEventListener('keydown', (e) => { if (e.key === 'Enter') { typing = false; jump(picker.value); } else if (e.key !== 'Tab') typing = true; });
  picker.input.addEventListener('pointerdown', () => { typing = false; });
  picker.input.addEventListener('blur', () => { if (typing && !ctx.signal.aborted) jump(picker.value); });

  const describe = (segment) => {
    const at = wallNow(data.zone, new Date(segment.from));
    return why(segment.reason, data.plan.entries.filter((e) => e.id === segment.reason.entry || !skipReason(e.show, data.catalog, data.plan.playlists)), at.date, minuteOf(at.time));
  };
  const name = (s) => pageTitle(s.target, data.catalog.designs, s.label);
  const range = (s) => {
    const end = wallNow(data.zone, new Date(s.to));
    return t('{from} to {to}|times', { from: time(s.from), to: end.time === '00:00' ? '24:00' : time(s.to) });
  };
  const open = (s) => openDialog({
    title: `${range(s)}: ${name(s)}`, wide: true,
    body: () => {
      const view = panelView({ alt: t('Preview {s}', { s: name(s) }), mode: 'gross' });
      const state = h('p', { class: 'plan-leise', hidden: true }, t('Drawing the exact picture'));
      const failed = h('div');
      hint(view, s.target, { signal: ctx.signal });
      const draw = () => {
        if (!can('POST /api/render')) return;
        const slow = setTimeout(() => { state.hidden = false; }, 400);
        return renderPage('plan_at', { at: s.from, clientId: 'plan-kalender', signal: ctx.signal }).then((r) => { fill(failed); return view.show(r); })
          .catch((error) => { if (!isAborted(error) && error.status !== 409) fill(failed, problem(error, { title: t('The exact picture isn’t available right now'), retry: draw })); })
          .finally(() => { clearTimeout(slow); state.hidden = true; });
      };
      draw();
      return [view, state, failed, h('p', null, describe(s))];
    },
    actions: (d) => [button({ label: t('Close'), onClick: () => d.close() }), s.reason.entry && can('PUT /api/plan') && button({ label: t('Change entry'), kind: 'main', href: `#plan/${encodeURIComponent(s.reason.entry)}` })],
  });
  const card = (s) => {
    const image = thumb(s.target, { alt: t('Preview {s}: {x2}', { s: range(s), x2: name(s) }), signal: ctx.signal });
    const link = h('button', { class: 'plan-abschnitt__bild', type: 'button', aria: { label: t('View {s} larger', { s: name(s) }) }, on: { click: () => open(s) } }, image);
    return h('li', { class: 'plan-abschnitt' }, link, h('div', null, h('p', { class: 'plan-abschnitt__zeit' }, range(s)), h('h3', null, name(s)), h('p', { class: 'plan-leise' }, describe(s))));
  };

  load(list, (signal) => api.get(`/api/plan/timeline?from=${day}&days=1`, { signal }), {
    signal: ctx.signal,
    placeholder: () => skeleton('bild', 3),
    render: ({ segments }) => {
      if (!segments.length) return h('p', { class: 'plan-leise' }, t('There’s nothing to show for this day.'));
      const ol = h('ol', { class: 'plan-liste' }, segments.slice(0, FIRST).map(card));
      let n = FIRST;
      const more = segments.length > n && autoLoad({ signal: ctx.signal, more: () => { ol.append(...segments.slice(n, n + FIRST).map(card)); n += FIRST; return n < segments.length; } });
      return h('div', { class: 'stapel' }, ol, more);
    },
  });

  const soon = upcoming(data.plan.entries, today);
  return h('div', { class: 'plan-seite' },
    h('div', { class: 'plan-tag' },
      h('h2', null, day === today ? t('Today, {day}', { day: fullDate(day) }) : title),
      h('div', { class: 'knopfreihe' },
        button({ label: t('Day before'), icon: 'chevron-left', onClick: () => go(addDays(day, -1)) }),
        day !== today && button({ label: t('Today'), onClick: () => go(today) }),
        button({ label: t('Day after'), icon: 'chevron-right', onClick: () => go(addDays(day, 1)) })),
      picker),
    list,
    soon.length > 0 && section({ title: t('Upcoming special days'), children: h('div', { class: 'zeilenliste plan-tage' }, soon.map((x) => row({ title: x.entry.name, text: nearDay(x.date, today).replace(t('On|day'), ''), icon: 'calendar-days', href: href(x.date) }))) }));
}
