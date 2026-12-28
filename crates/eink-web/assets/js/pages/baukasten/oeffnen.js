// Vorhandene Seite öffnen: Hat sie Felder aus Vorlage oder Baukasten, zum Ausfüllen, sonst im freien Editor.
import { homeOnly } from '../zuhause.js';
import { api, url } from '../../core/api.js';
import { h } from '../../core/dom.js';
import { load, skeleton } from '../../core/ui.js';
import { backToList } from '../back.js';
import { editorView } from '../editor.js';
import { isGuided } from './felder.js';
import { fillView } from './seite.js';
import { t } from '../../core/sprache.js';

export async function openPage(root, ctx, id, always) {
  ctx.setHeader({ title: t('Page'), back: backToList(ctx) });
  let view = null; let next = null;
  const area = h('div'); root.append(area);
  await load(area, (s) => api.get(url`/api/designs/${id}`, { signal: s }), { signal: ctx.signal, placeholder: () => skeleton('bild'), render: (design) => { if (design.nur_zuhause) return homeOnly(ctx, design); const box = h('div'); next = always || isGuided(design.elements) ? fillView(box, ctx, id, design) : editorView(box, ctx, id); return box; } });
  view = await next;
  return { unmount: () => view?.unmount?.() };
}
