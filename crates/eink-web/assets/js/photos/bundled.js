// Offer to add the pictures that ship with the frame, or to bring back deleted ones.
import { h } from '../core/dom.js';
import { button } from '../core/ui.js';
import { t } from '../core/sprache.js';

export const offers = ({ albumId, onlyHidden, missing, allowed }) => !albumId && !onlyHidden && allowed && missing > 0;

export function bundledOffer({ add, ...state }) {
  if (!offers(state)) return null;
  return h('div', { class: 'stapel' },
    h('p', null, t('The frame comes with 16 hand-drawn landscapes.')),
    h('div', null, button({ label: t('Add included pictures'), icon: 'images', small: true, busy: t('One moment'), onClick: add })));
}
