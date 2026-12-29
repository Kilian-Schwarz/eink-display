// Leere Seite: ohne Fragen anlegen und gleich in den freien Editor.
import { api } from '../../core/api.js';
import { load, spinner } from '../../core/ui.js';
import { pageMaker } from '../data.js';
import { t } from '../../core/sprache.js';

export async function emptyPage(root, ctx) {
  ctx.setHeader({ title: t('New page'), back: { label: t('All templates'), href: ctx.link('seiten', 'neu') } });
  // Erst nachsehen, was es gibt: Bleibt die Antwort aus, findet „Erneut versuchen“ die schon angelegte Seite.
  const known = api.get('/api/designs', { signal: ctx.signal }).then((a) => a.designs.map((d) => d.id), () => null);
  const maker = pageMaker(ctx.route.query.ordner, known);
  await load(root, async () => { await known; await maker.save({ name: t('New page'), canvas: { width: 800, height: 480, background: '#FFFFFF' }, elements: [] }); return maker; }, {
    signal: ctx.signal, placeholder: () => spinner(t('Creating page')),
    render: (design) => { queueMicrotask(() => ctx.navigate(ctx.link('seiten', design.id, 'gestalten'), { replace: true })); return []; },
  });
}
