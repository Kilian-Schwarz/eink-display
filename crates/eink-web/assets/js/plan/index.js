// Bereich "Plan". Adressen:
//   #plan                  Mein Plan
//   #plan/kalender?tag=…   Was läuft wann
//   #plan/neu?vorlage=…    Neuer Eintrag (Was? Wann? Fertig)
//   #plan/abfolge/<id|neu> Abfolge
//   #plan/verlauf/<zeit>   Frühere Pläne
//   #plan/rahmen/<id>      Plan eines verbundenen Rahmens
//   #plan/<id>             Eintrag ändern
import { t } from '../core/sprache.js';
import { can } from '../core/basis.js';
import { h, fill } from '../core/dom.js';
import { button, load, skeleton } from '../core/ui.js';
import { loadData, planChanged } from './store.js';
import { overview, tabs } from './overview.js';
import { calendar } from './calendar.js';
import { wizard } from './wizard.js';
import { entryEditor, playlistEditor } from './editor.js';
import { historyView } from './history.js';
import { otherPlan, others } from './other.js';

export async function mount(root, ctx) {
  await ctx.loadCss(import.meta.url, './plan.css'); await ctx.loadCss(import.meta.url, '../diashow/diashow.css');
  const [first, second] = ctx.route.path;
  if (first === 'rahmen' && second) { await otherPlan(root, ctx, second); return undefined; }
  if (first === 'verlauf') { await historyView(root, ctx, second); return undefined; }
  const listing = !first || first === 'kalender';
  if (listing) ctx.setHeader({ title: t('Schedule'), actions: [can('PUT /api/plan') && button({ label: t('New entry'), icon: 'calendar-plus', kind: 'main', href: '#plan/neu' })] });

  const body = h('div');
  const fremd = !first && await others(ctx, () => begin());
  root.append(...(listing ? [tabs(first || ''), fremd, body].filter(Boolean) : [body]));
  let data;
  let current = null;
  let shown;
  const begin = () => load(body, loadData, {
    signal: ctx.signal,
    placeholder: () => skeleton('zeilen', 6),
    render: (loaded) => {
      data = loaded;
      if (first === 'neu') { current = wizard(data, ctx); return current.el; }
      if (first === 'kalender') return calendar(data, ctx);
      if (first === 'abfolge') return playlistEditor(data, ctx, second);
      if (first) return entryEditor(data, ctx, first);
      return draw();
    },
  });
  // Die Übersicht zeichnet sich nach jeder Änderung neu; Bearbeitungsseiten behalten ihre Felder.
  const draw = () => {
    shown?.abort();
    shown = new AbortController();
    ctx.signal.addEventListener('abort', () => shown.abort(), { once: true });
    return overview(data, { signal: shown.signal, view: ctx.signal });
  };
  const changed = () => {
    if (first || !data) return;
    const y = scrollY;
    const focus = document.activeElement?.closest('[data-id]');
    const label = document.activeElement?.getAttribute('aria-label');
    fill(body, draw());
    scrollTo(0, y);
    if (focus) [...body.querySelectorAll(`[data-id="${CSS.escape(focus.dataset.id)}"] [aria-label]`)].find((el) => el.getAttribute('aria-label') === label)?.focus({ preventScroll: true });
  };
  // "Rückgängig" nach dem Verlassen einer Seite speichert in deren Stand; hier neu laden.
  planChanged.addEventListener('change', ({ detail }) => {
    if (first) return;
    setTimeout(async () => {
      if (ctx.signal.aborted || !data) return;
      // Kam die Änderung aus einem anderen Stand, neu laden.
      if (detail !== data) { const fresh = await loadData(ctx.signal).catch(() => null); if (!fresh || ctx.signal.aborted) return; data = fresh; }
      changed();
    });
  }, { signal: ctx.signal });
  await begin();
  return {
    update(route) {
      if (first === 'neu' && route.path[0] === 'neu' && current) { current.show(route); return true; }
      return false;
    },
  };
}
