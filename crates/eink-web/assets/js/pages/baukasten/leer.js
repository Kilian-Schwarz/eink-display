// Leere Seite: ohne Fragen anlegen und gleich in den freien Editor.
import { api } from '../../core/api.js';
import { load, spinner } from '../../core/ui.js';
import { t } from '../../core/sprache.js';

export async function emptyPage(root, ctx) {
  ctx.setHeader({ title: t('New page'), back: { label: t('All templates'), href: ctx.link('seiten', 'neu') } });
  await load(root, () => api.post('/api/designs', { name: t('New page'), canvas: { width: 800, height: 480, background: '#FFFFFF' }, elements: [], folder: ctx.route.query.ordner }), {
    signal: ctx.signal, placeholder: () => spinner(t('Creating page')),
    render: (design) => { queueMicrotask(() => ctx.navigate(ctx.link('seiten', design.id, 'gestalten'), { replace: true })); return []; },
  });
}
