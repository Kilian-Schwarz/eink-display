// Leere Seite: ohne Fragen anlegen und gleich in den freien Editor.
import { api } from '../../core/api.js';
import { load, spinner } from '../../core/ui.js';

export async function emptyPage(root, ctx) {
  ctx.setHeader({ title: 'Neue Seite', back: { label: 'Alle Vorlagen', href: ctx.link('seiten', 'neu') } });
  await load(root, () => api.post('/api/designs', { name: 'Neue Seite', canvas: { width: 800, height: 480, background: '#FFFFFF' }, elements: [], folder: ctx.route.query.ordner }), {
    signal: ctx.signal, placeholder: () => spinner('Seite wird angelegt'),
    render: (design) => { queueMicrotask(() => ctx.navigate(ctx.link('seiten', design.id, 'gestalten'), { replace: true })); return []; },
  });
}
