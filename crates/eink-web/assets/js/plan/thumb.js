// Vorschaubild im Plan: sofort das kleine vom Rahmen, für Unbekanntes einmal zeichnen lassen.
import { h, icon } from '../core/dom.js';
import { pageImage } from '../core/thumbs.js';
import { mosaic } from '../diashow/mosaic.js';
import { albumPhotos, skipReason } from './model.js';

/** page: { design }, { photo } oder 'builtin' */
export const thumb = (page, { alt, signal }) => h('div', { class: 'plan-bild' }, pageImage(page, { alt, signal }));

/** Kleines Bild neben einem Text, der schon alles sagt. Fehlt das Ziel, steht dort ein Zeichen. */
export function showImage(show, { catalog, plan }, signal) {
  const picture = (s) => {
    if (!s || skipReason(s, catalog, plan.playlists)) return icon('image', { size: 24 });
    if (s.type === 'design') return pageImage({ design: s.id }, { alt: '', signal });
    if (s.type === 'photo') return pageImage({ photo: s.name }, { alt: '', signal });
    if (s.type === 'album') return mosaic(albumPhotos(catalog, s.id));
    return picture(plan.playlists.find((p) => p.id === s.id).items.find((i) => i.type !== 'playlist' && !skipReason(i, catalog)));
  };
  return h('span', { class: 'plan-mini', aria: { hidden: 'true' } }, picture(show));
}
