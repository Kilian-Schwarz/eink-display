// Wohin „zurück“ aus dem Editor führt: in den zuletzt geöffneten Ordner.
import { t } from '../core/sprache.js';
let folder = null;

export const lastList = (next) => { folder = next; };
export const backToList = (ctx) => (folder ? { label: folder.name, href: ctx.link('seiten', 'ordner', folder.id) } : { label: t('All pages'), href: ctx.link('seiten') });
