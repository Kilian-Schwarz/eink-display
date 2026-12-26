import { api, url } from '../core/api.js';
import { h, fill } from '../core/dom.js';
import { showNow } from '../core/status.js';
import { button, notice } from '../core/ui.js';

// ?r= ändert die Adresse mit der Drehung, damit kein altes Vorschaubild stehen bleibt.
export const thumb = (name, rotate) => url`/api/media/images/thumb/${name}` + (rotate === undefined ? '' : `?r=${rotate}`);
export const original = (name) => url`/image/${name}`;
export const titleOf = (photo) => photo.title || photo.caption || (photo.original_name || photo.filename).replace(/\.[^.]*$/, '');

/** Knopf "Jetzt anzeigen" mit dem ehrlichen Verlauf darunter. before() läuft vorher und darf abbrechen. */
export function showControl({ override, signal, before, label = 'Jetzt anzeigen', kind = 'main' }) {
  const line = h('div', { class: 'photos-verlauf', aria: { live: 'polite' } });
  const go = button({
    label, icon: 'monitor', kind, busy: 'Wird angezeigt',
    onClick: async () => {
      fill(line);
      if (before && !(await before())) return;
      await showNow(override(), ({ phase, text }) => fill(line, notice({ kind: phase === 'error' ? 'error' : phase === 'done' ? 'success' : 'info', text })), { signal });
    },
  });
  return h('div', { class: 'photos-zeigen' }, go, line);
}

/** Alle Fotos vom Rahmen, seitenweise geholt. */
export async function allPhotos(signal, params = '') {
  const all = [];
  for (let page = 1; ; page++) {
    const answer = await api.get(`/api/photos?limit=500&page=${page}${params}`, { signal });
    all.push(...answer.photos);
    if (answer.photos.length < 500 || all.length >= answer.total) return all;
  }
}
