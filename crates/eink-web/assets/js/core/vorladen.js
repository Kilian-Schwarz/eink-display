// Zu Hause: Vorschaubilder der Fotos im Hintergrund holen, damit sie beim Blättern schon da sind. Der Browser behält sie danach von selbst,
// weil ihre Adresse Inhalt und Drehung nennt (api/media.rs). Unterwegs holt bilder.js nur, was zu sehen ist: Das schont das Datenvolumen.
import { remote } from './basis.js';

const LATER = 4000; // erst die Seite selbst
const MOST = 300;
/** Nur Adressen, die der Browser für immer behalten darf; alles andere würde jedes Mal neu geholt. */
export const lasting = (name) => /-[0-9a-f]{8}(-\d{1,7})?\.\w+$/.test(name);

const pause = (ms) => new Promise((go) => { setTimeout(go, ms); });
const visible = () => (document.hidden ? new Promise((go) => { document.addEventListener('visibilitychange', function seen() { if (document.hidden) return; document.removeEventListener('visibilitychange', seen); go(); }); }) : null);

/** Eines nach dem anderen, damit der Rahmen für alles andere frei bleibt. Beim ersten Fehler ist Schluss: Es ist nur eine Zugabe. */
export async function warm({ list, address, get = (src) => fetch(src, { credentials: 'same-origin', priority: 'low' }), wait = pause, shown = visible } = {}) {
  if (remote || globalThis.navigator?.connection?.saveData) return 0;
  let n = 0;
  try {
    await wait(LATER);
    await shown();
    for (const p of (await list(MOST)).filter((x) => lasting(x.filename)).slice(0, MOST)) {
      await shown();
      const answer = await get(await address(p.filename, p.rotate));
      if (!answer.ok) break;
      await answer.blob(); // erst ganz gelesen behält der Browser es
      n++;
    }
  } catch { /* Netz weg oder abgemeldet */ }
  return n;
}
