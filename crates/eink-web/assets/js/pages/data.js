// Was mehrere Ansichten der Seiten brauchen: Fotos, Alben, Ort, Kalender, Vorschaubilder.
import { api, isAborted, url } from '../core/api.js';
import { h, uid } from '../core/dom.js';
import { renderPage } from '../core/panel.js';
import { pageImage } from '../core/thumbs.js';
import { quietTime } from './gruss.js';
import { calendarsIn } from './model.js';

const pause = (ms, signal) => new Promise((resolve) => { const t = setTimeout(resolve, ms); signal?.addEventListener('abort', () => { clearTimeout(t); resolve(); }, { once: true }); });

const photoList = (list) => ({ photos: list.filter((p) => !p.hidden), names: Object.fromEntries(list.map((p) => [p.filename, p.original_name || p.filename])) });
/** Nach dem Hinzufügen: Fotos in context neu holen. */
export async function refreshPhotos(context, signal) { Object.assign(context, photoList((await api.get('/api/photos?limit=500', { signal })).photos)); }

/** Ort, Fotos und Alben. Fehlt etwas davon, geht das Gestalten trotzdem; loadError sagt es. */
export async function loadContext(signal) {
  const [prefs, photos, albums, quiet] = await Promise.allSettled([api.get('/api/prefs', { signal }), api.get('/api/photos?limit=500', { signal }), api.get('/api/albums', { signal }), quietTime()]);
  return {
    quiet: quiet.value || null,
    place: prefs.value?.place || null,
    state: prefs.value?.holiday_state || '',
    ...photoList(photos.value?.photos || []),
    albums: albums.value || [],
    loadError: [prefs, photos, albums].find((x) => x.status === 'rejected' && !isAborted(x.reason))?.reason || null,
  };
}
/** Alle Seiten mit Inhalt, nacheinander geholt, damit der Rahmen nicht zehn Anfragen zugleich bekommt. */
export async function fullPages(signal) {
  const { designs } = await api.get('/api/designs', { signal });
  const full = [];
  for (const d of designs) { try { full.push({ ...await api.get(url`/api/designs/${d.id}`, { signal }), active: d.active }); } catch (error) { if (isAborted(error)) throw error; } }
  return full;
}
/** Kalenderadressen aller Seiten. */
export const knownCalendars = async (signal) => calendarsIn(await fullPages(signal));

/**
 * Panelbild vom Rahmen; hat er noch nicht alle Daten, wird bis zu viermal nachgefragt.
 * onPicture(antwort, fertig) läuft je Bild. Abgebrochene Anfragen enden still. Kommt kein Bild, endet das
 * nach spätestens 65 s mit einem Fehler, damit die Ansicht einen neuen Versuch anbieten kann.
 */
export async function picture(page, { at, mode, clientId, signal, onPicture }) {
  const began = Date.now();
  for (let i = 0; i < 5; i++) {
    let answer;
    try { answer = await renderPage(page, { at, mode, clientId, signal }); } catch (error) { if (signal?.aborted) return; if (![409, 503].includes(error?.status) || i > 2 || Date.now() - began > 25000) throw error; await pause(1500 * (i + 1), signal); if (signal?.aborted) return; continue; } // 503: Der Rahmen zeichnet gerade selbst. 409: verdrängt, obwohl das Bild noch gebraucht wird
    if (signal?.aborted) return;
    await onPicture(answer, !answer.loading);
    if (!answer.loading) return;
    await pause(1500 * (i + 1), signal);
    if (signal?.aborted) return;
  }
}

/**
 * Vorschaubilder. queue.add(panelView, page): Gespeicherte Seiten ({ design }) zeigen das fertige kleine Bild vom Rahmen,
 * alles andere wird nacheinander gezeichnet und erst, wenn es zu sehen ist.
 */
export function previewQueue(signal, clientId) {
  const waiting = new Set();
  let running = false;
  const run = async () => {
    if (running) return;
    running = true;
    while (waiting.size && !signal.aborted) {
      const job = [...waiting].sort((a, b) => a.view.getBoundingClientRect().top - b.view.getBoundingClientRect().top)[0];
      waiting.delete(job);
      try { const answer = await renderPage(job.page, { clientId, signal }); await job.view.show(answer, { signal }); } catch (error) { if (!isAborted(error)) { job.view.dataset.fehlt = 'ja'; job.view.after(h('span', { class: 'pages-ohne-bild', id: uid('bild') }, 'Keine Vorschau')); } }
    }
    running = false;
  };
  const seen = new IntersectionObserver((entries) => { for (const e of entries) if (e.isIntersecting) { seen.unobserve(e.target); waiting.add(jobs.get(e.target)); } run(); }, { rootMargin: '200px' });
  const jobs = new WeakMap();
  signal.addEventListener('abort', () => seen.disconnect());
  return { add(view, page) { if (page.design) { view.replaceChildren(pageImage(page, { signal })); return; } jobs.set(view, { view, page }); seen.observe(view); } };
}
