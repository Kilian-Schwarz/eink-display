// Kleines Bild einer Fotosammlung: bis zu vier echte Fotos nebeneinander.
import { h, icon } from '../core/dom.js';
import { thumb } from '../photos/common.js';

export function mosaic(photos) {
  const some = photos.length >= 4 ? photos.slice(0, 4) : photos.slice(0, 1);
  if (!some.length) return h('span', { class: 'kachel__fehlt' }, icon('images'));
  return h('span', { class: `diashow-mosaik${some.length > 1 ? ' diashow-mosaik--vier' : ''}`, aria: { hidden: 'true' } },
    some.map((p) => h('img', { src: thumb(p.filename, p.rotate), alt: '', loading: 'lazy', decoding: 'async', on: { error: (e) => { e.target.style.visibility = 'hidden'; } } })));
}
