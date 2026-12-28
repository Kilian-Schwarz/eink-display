import { api, url } from '../core/api.js';
import { at } from '../core/basis.js';
import { h, fill } from '../core/dom.js';
import { showNow } from '../core/status.js';
import { button, notice } from '../core/ui.js';
import { t } from '../core/sprache.js';

// Ein unbrauchbarer Name ergibt ein fehlendes Bild, nicht eine fehlende Seite.
const safe = (make) => { try { return make(); } catch { return ''; } };
// ?r= ändert die Adresse mit der Drehung, damit kein altes Vorschaubild stehen bleibt.
export const thumb = (name, rotate) => safe(() => at(url`/api/media/images/thumb/${name}`) + (rotate === undefined ? '' : `?r=${encodeURIComponent(rotate)}`));
export const original = (name) => safe(() => at(url`/image/${name}`));
export const titleOf = (photo) => photo.title || photo.caption || (photo.original_name || photo.filename).replace(/\.[^.]*$/, '');

/** Knopf "Jetzt anzeigen" mit dem ehrlichen Verlauf darunter. before() läuft vorher und darf abbrechen. */
export function showControl({ override, signal, before, label = t('Show now|plan'), kind = 'main' }) {
  const line = h('div', { class: 'photos-verlauf', aria: { live: 'polite' } });
  const go = button({
    label, icon: 'monitor', kind, busy: t('Showing'),
    onClick: async () => {
      fill(line);
      if (before && !(await before())) return;
      await showNow(override(), ({ phase, text }) => fill(line, notice({ kind: phase === 'error' ? 'error' : phase === 'done' ? 'success' : 'info', text })), { signal });
    },
  });
  return h('div', { class: 'photos-zeigen' }, go, line);
}

/** Alle Fotos vom Rahmen, seitenweise geholt. Bringt ein Block nichts Neues, ist Schluss, auch wenn der Rahmen mehr verspricht. */
export async function allPhotos(signal, params = '') {
  const all = new Map();
  for (let page = 1; page <= 200; page++) {
    const answer = await api.get(`/api/photos?limit=500&page=${page}${params}`, { signal });
    const before = all.size;
    for (const p of answer.photos) all.set(p.filename, p);
    if (all.size === before || answer.photos.length < 500 || all.size >= answer.total) break;
  }
  return [...all.values()];
}
