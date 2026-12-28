// Was mehrere Ansichten der Seiten brauchen: Fotos, Alben, Ort, Kalender, Vorschaubilder.
import { remote } from '../core/basis.js';
import { renewMarks } from '../core/marken.js';
import { confirmDialog } from '../core/ui.js';
import { api, isAborted, url } from '../core/api.js';
import { h, uid } from '../core/dom.js';
import { renderPage } from '../core/panel.js';
import { pageImage } from '../core/thumbs.js';
import { quietTime } from './gruss.js';
import { calendarsIn } from './model.js';
import { t } from '../core/sprache.js';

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
/** Kalenderadressen aller Seiten. Unterwegs sind sie verborgen, dort lohnt das Fragen nicht. */
export const knownCalendars = async (signal) => (remote ? [] : calendarsIn(await fullPages(signal)));
const cancelled = () => Object.assign(new Error('abgebrochen'), { name: 'AbortError' });
/** Speichert eine Seite. Kennt der Rahmen eine Marke nicht mehr, gelten die Änderungen auf Wunsch für den neuen Stand. */
export async function putPage(id, value) {
  try { return await api.put(url`/api/designs/${id}`, value); } catch (error) {
    if (!remote || error.data?.rahmen !== 'marke_unbekannt') throw error;
    const now = await api.get(url`/api/designs/${id}`);
    const { elements, lost } = renewMarks(value.elements, now.elements);
    // Nach einem Neustart des Rahmens sind nur die Marken neu, an der Seite hat niemand etwas geändert.
    const same = !lost && value.updated_at && value.updated_at === now.updated_at;
    if (!same && !await confirmDialog({ title: t('This page was changed somewhere else'), text: [t('Your changes are still here. If you save now, your version counts and the other one stays under “Earlier versions”.'), lost && t('A calendar, place or Home Assistant will then be missing in one spot and has to be entered again.')].filter(Boolean).join(' '), confirm: t('Save my version') })) throw cancelled();
    return api.put(url`/api/designs/${id}`, { ...value, elements });
  }
}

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
      try { const answer = await renderPage(job.page, { clientId, signal }); await job.view.show(answer, { signal }); } catch (error) { if (!isAborted(error)) { job.view.dataset.fehlt = 'ja'; job.view.after(h('span', { class: 'pages-ohne-bild', id: uid('bild') }, t('No preview'))); } }
    }
    running = false;
  };
  const seen = new IntersectionObserver((entries) => { for (const e of entries) if (e.isIntersecting) { seen.unobserve(e.target); waiting.add(jobs.get(e.target)); } run(); }, { rootMargin: '200px' });
  const jobs = new WeakMap();
  signal.addEventListener('abort', () => seen.disconnect());
  return { add(view, page) { if (page.design) { view.replaceChildren(pageImage(page, { signal })); return; } jobs.set(view, { view, page }); seen.observe(view); } };
}
