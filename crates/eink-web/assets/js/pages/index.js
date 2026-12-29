// Bereich "Seiten".
//   #seiten               alle Seiten
//   #seiten/ordner/<id>   ein Ordner
//   #seiten/neu           Vorlagen, Baukasten, leere Seite
//   #seiten/neu/<vorlage> ausfüllen, auch "baukasten" und "leer"
//   #seiten/rahmen/<id>   Seiten eines verbundenen Rahmens
//   #seiten/<id>          ausfüllen, wenn die Seite Felder dafür hat, sonst freier Editor
//   #seiten/<id>/ausfuellen, #seiten/<id>/gestalten  ausdrücklich eins von beiden
//   #seiten/<id>/verlauf  frühere Fassungen
import { button, notice } from '../core/ui.js';
import * as way from '../core/way.js';
import { t } from '../core/sprache.js';

export async function mount(root, ctx) {
  await ctx.loadCss(import.meta.url, './pages.css');
  const [first, second] = ctx.route.path;
  if (!first || first === 'ordner') return (await import('./list.js')).listView(root, ctx, second);
  if (first === 'rahmen' && second) {
    await ctx.loadCss(import.meta.url, '../photos/photos.css');
    return (await import('../photos/shelf.js')).shelfView(root, ctx, second, 'pages');
  }
  if (first === 'neu') {
    // Kam jemand aus einer Auswahl hierher, bleibt der Weg zurück sichtbar.
    const back = way.pending();
    if (back) root.append(notice({ kind: 'info', text: t('Once the page is created, one tap takes you back to where you were.'), actions: button({ label: t('Back without a new page'), small: true, href: back.hash }) }));
    if (second === 'leer') return (await import('./baukasten/leer.js')).emptyPage(root, ctx);
    return second ? (await import('./baukasten/seite.js')).createView(root, ctx, second) : (await import('./baukasten/galerie.js')).galleryView(root, ctx);
  }
  if (second === 'verlauf') return (await import('./versions.js')).versionsView(root, ctx, first);
  if (second === 'gestalten') return (await import('./editor.js')).editorView(root, ctx, first);
  return (await import('./baukasten/oeffnen.js')).openPage(root, ctx, first, second === 'ausfuellen');
}
