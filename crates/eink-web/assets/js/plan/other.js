// Plan eines verbundenen Rahmens: #plan/rahmen/<id>. Nur ansehen; einzelne Einträge kommen in den eigenen Plan.
import { api, errorText, isAborted, url } from '../core/api.js';
import { can, mayChange } from '../core/basis.js';
import { announce, fill, h, icon } from '../core/dom.js';
import { wallNow } from '../core/format.js';
import { button, emptyState, load, section, skeleton } from '../core/ui.js';
import { t, tn } from '../core/sprache.js';
import { codeOf } from '../photos/shelf-model.js';
import { quoted, shelfTiles } from '../photos/shelf.js';
import { gapText, peerText, SHELF, start, takePanel } from '../photos/take.js';
import { conflictText, isOccasion, isPast, lower, periodText, whenText } from './model.js';
import { clashes, needs, partText, showsText } from './other-model.js';
import { loadData } from './store.js';

const css = (ctx) => ctx.loadCss(import.meta.url, '../photos/photos.css');

/** Über dem eigenen Plan: eine Kachel je Rahmen und der Stand des letzten Auftrags. */
export async function others(ctx, onEnd) {
  if (!can(SHELF)) return null;
  await css(ctx);
  return h('div', { class: 'plan-fremde' }, takePanel({ signal: ctx.signal, onEnd }), shelfTiles({ signal: ctx.signal, what: 'plan' }));
}

const ICONS = { page: 'layout-dashboard', photo: 'image', album: 'folder', all: 'images' };

export async function otherPlan(root, ctx, id) {
  const { signal } = ctx;
  await css(ctx);
  let name = '';
  const head = () => ctx.setHeader({ title: name ? t('Schedule of {name}', { name: quoted(name) }) : t('Schedule of another frame'), back: { label: t('My schedule'), href: '#plan' } });
  head();
  if (!can(SHELF)) {
    fill(root, mayChange() ? emptyState({ icon: 'calendar-days', title: t('This frame needs an update'), action: button({ label: t('Go to update'), href: '#geraet/update' }) })
      : emptyState({ icon: 'calendar-days', title: t('You can only look at this frame'), text: t('Only members of the household can copy entries.') }));
    return;
  }
  const area = h('div');
  let mine = null;
  let answer = null;
  let open = null;
  const panel = takePanel({ signal, onEnd: async () => { mine = await loadData(signal).catch(() => mine); if (answer && !signal.aborted) fill(area, draw()); }, idle: () => {} });

  function detail(e, box) {
    const today = wallNow(mine.zone).date;
    const hint = (symbol, text, kind = '') => h('p', { class: `plan-hinweis${kind}` }, icon(symbol, { size: 18 }), h('span', null, text));
    const n = needs(e);
    const past = isPast(e, today);
    const full = n.size > answer.room;
    const hits = past || n.none ? [] : clashes(mine.plan.entries, e, today);
    const problem = h('p', { class: 'feld__fehler', role: 'alert', hidden: true });
    const take = async () => {
      problem.hidden = true;
      try { await start(id, [e.id], 'plan'); panel.focus({ preventScroll: true }); } catch (error) {
        if (isAborted(error) || signal.aborted) return;
        problem.textContent = peerText(codeOf(error), name, 'plan') || errorText(error); problem.hidden = false;
      }
    };
    fill(box,
      e.parts.length > 1 && h('ul', { class: 'plan-fremdteile' }, e.parts.map((p) => h('li', null, icon(ICONS[p.kind], { size: 18 }), h('span', null, partText(p))))),
      past ? hint('history', t('This date has passed.')) : n.none ? hint('eye-off', t('What it shows is hidden or deleted there. That’s why it can’t be copied.'))
        : [n.lacks > 0 && hint('eye-off', tn(n.lacks, '{n} part is hidden or deleted there and stays out.', '{n} parts are hidden or deleted there and stay out.')),
          n.all && hint('images', t('Here it shows the photos of your own frame.')),
          n.gaps.length > 0 && hint('pencil', gapText(n.gaps)),
          !e.enabled && hint('eye-off', t('It is off there. Here it will be on.')),
          hits.slice(0, 3).map((c) => h('div', { class: 'plan-hinweis plan-hinweis--treffen' }, icon('info', { size: 18 }), h('span', null, conflictText(c, today)))),
          full ? hint('triangle-alert', t('There is not enough room here for this.'), ' plan-hinweis--warnung')
            : h('div', { class: 'knopfreihe' }, button({ label: t('Copy this entry'), kind: 'main', icon: 'calendar-plus', busy: t('One moment'), onClick: take }))],
      problem);
  }

  function item(e, at) {
    const box = h('div', { class: 'plan-fremddetail', id: `fremd-${at}`, hidden: open !== e.id });
    const shows = h('small', null, e.parts.length === 1 && e.parts[0].lacks ? showsText(e) : t('Shows: {show}', { show: showsText(e) }), e.every_minutes && `, ${lower(periodText(e.every_minutes))}`);
    const text = h('span', null, h('strong', null, e.name || showsText(e)), h('span', null, whenText(e.when)), shows);
    const press = h('button', { type: 'button', class: 'plan-eintrag__kopf plan-fremdkopf', aria: { expanded: String(open === e.id), controls: box.id }, on: { click: () => {
      const on = box.hidden;
      for (const b of area.querySelectorAll('.plan-fremdkopf[aria-expanded="true"]')) { b.setAttribute('aria-expanded', 'false'); b.nextElementSibling.hidden = true; }
      open = on ? e.id : null;
      press.setAttribute('aria-expanded', String(on)); box.hidden = !on;
      if (on) detail(e, box);
    } } }, h('span', { class: 'plan-mini', aria: { hidden: 'true' } }, icon(ICONS[e.parts[0].kind], { size: 24 })), text, icon('chevron-down', { size: 20 }));
    if (open === e.id) detail(e, box);
    return h('li', { class: `plan-eintrag plan-eintrag--fremd${e.enabled && !isPast(e, wallNow(mine.zone).date) ? '' : ' plan-eintrag--aus'}` }, press, box);
  }

  function draw() {
    const all = answer.entries || [];
    const real = all.filter((e) => e.id);
    if (!all.length) return emptyState({ icon: 'calendar-days', title: t('Nothing is planned on {name} yet', { name: quoted(name) }) });
    const group = (title, list) => list.length > 0 && section({ title, children: h('ol', { class: 'plan-liste' }, list.map((e) => item(e, real.indexOf(e)))) });
    const rest = all.find((e) => !e.id);
    return h('div', { class: 'plan-seite' },
      real.length > 0 && h('p', null, t('Tap an entry to copy it. The rest of your schedule stays as it is.')),
      group(t('On special days'), real.filter(isOccasion)), group(t('Every week'), real.filter((e) => !isOccasion(e))),
      rest && section({ title: t('The rest of the time'), children: h('div', { class: 'plan-standard' }, h('span', { class: 'plan-mini', aria: { hidden: 'true' } }, icon(ICONS[rest.parts[0].kind], { size: 24 })), h('p', null, h('strong', null, showsText(rest)))) }));
  }

  function closed(code) {
    const text = { closed: t('You can allow it there under Settings, More frames.'), needs_update: t('Open it and start the update there.') }[code];
    const action = code === 'unreachable' ? button({ label: t('Try again'), icon: 'refresh-cw', kind: 'main', onClick: () => show() })
      : ['not_found', 'not_trusted'].includes(code) ? button({ label: t('Go to “More frames”'), href: '#geraet/rahmen' })
        : code === 'invalid' ? button({ label: t('Go to update'), href: '#geraet/update' }) : null;
    const title = code === 'invalid' ? t('This frame needs an update') : peerText(code, name, 'plan').replace(/\.$/, '');
    return emptyState({ icon: code === 'unreachable' ? 'wifi-off' : 'calendar-days', title, text, action });
  }
  const show = () => load(area, async (s) => {
    const own = loadData(s);
    own.catch(() => {});
    try {
      const data = await api.get(url`/api/frames/${id}/shelf/plan`, { signal: s, timeout: 60000 });
      return { data, own: await own };
    } catch (e) {
      const code = codeOf(e);
      if (!['unreachable', 'needs_update', 'closed', 'not_found', 'not_trusted', 'invalid'].includes(code)) throw e;
      name ||= await api.get('/api/frames', { signal: s }).then((x) => x.peers.find((p) => p.card.id === id)?.card.name || '', () => '');
      return { code };
    }
  }, { signal, placeholder: () => skeleton('zeilen', 5), render: ({ code, data, own }) => {
    if (data) { name = data.name; answer = data; mine = own; }
    head();
    if (code) { announce(peerText(code, name, 'plan') || ''); return closed(code); }
    return draw();
  } });
  fill(root, h('div', { class: 'photos-regal' }, area, h('div', { class: 'photos-fuss' }, panel)));
  await show();
}
