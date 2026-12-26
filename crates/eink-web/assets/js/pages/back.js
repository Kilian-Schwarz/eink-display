// Wohin „zurück“ aus dem Editor führt: in den zuletzt geöffneten Ordner.
let folder = null;

export const lastList = (next) => { folder = next; };
export const backToList = (ctx) => (folder ? { label: folder.name, href: ctx.link('seiten', 'ordner', folder.id) } : { label: 'Alle Seiten', href: ctx.link('seiten') });
