// Bereich "Fotos" (Paket F1).
//   #fotos                     alle Fotos          #fotos?nur=ausgeblendet
//   #fotos/hinzufuegen         Auswahl zum Hochladen steht bereit
//   #fotos/album/<id>          ein Album
//   #fotos/bild/<name>         ein Foto bearbeiten
//   #fotos/papierkorb
import { editView } from './edit.js';
import { listView } from './list.js';
import { trashView } from './trash.js';

export async function mount(root, ctx) {
  await ctx.loadCss(import.meta.url, './photos.css');
  const [view, id] = ctx.route.path;
  if (view === 'bild' && id) await editView(root, ctx, id);
  else if (view === 'papierkorb') await trashView(root, ctx);
  else await listView(root, ctx, view === 'album' ? id : undefined);
}
