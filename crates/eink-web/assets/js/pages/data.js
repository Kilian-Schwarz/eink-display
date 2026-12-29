// Was mehrere Ansichten der Seiten brauchen: Fotos, Alben, Ort, Kalender, Vorschaubilder.
import { remote } from '../core/basis.js';
import { renewMarks } from '../core/marken.js';
import { confirmDialog } from '../core/ui.js';
import { rebase } from '../core/draft.js';
import { api, isAborted, url } from '../core/api.js';
import { h, uid } from '../core/dom.js';
import { dayTime } from '../core/format.js';
import { renderPage } from '../core/panel.js';
import { pageImage } from '../core/thumbs.js';
import { quietTime } from './gruss.js';
import { alike } from './entwurf.js';
import { calendarsIn } from './model.js';
import { t } from '../core/sprache.js';

const pause = (ms, signal) => new Promise((resolve) => { const t = setTimeout(resolve, ms); signal?.addEventListener('abort', () => { clearTimeout(t); resolve(); }, { once: true }); });

const photoList = (list) => ({ photos: list.filter((p) => !p.hidden), names: Object.fromEntries(list.map((p) => [p.filename, p.original_name || p.filename])) });
/** Nach dem Hinzufügen: Fotos in context neu holen. */
export async function refreshPhotos(context, signal) { Object.assign(context, photoList((await api.get('/api/photos?limit=500', { signal })).photos)); }

/** Im Dialog hochgeladene Fotos und neue Alben kennt die Seite ab jetzt auch. */
export const know = (context, { photos, albums }) => { Object.assign(context, photoList(photos), { albums }); };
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
/** Speichert eine Seite. base: Stand (updated_at), auf dem value aufbaut; ist er überholt, lehnt der Rahmen ab. Kennt der Rahmen eine Marke nicht mehr, gelten die Änderungen auf Wunsch für den neuen Stand. */
export async function putPage(id, value, base) {
  try { return await api.put(url`/api/designs/${id}`, { ...value, base }); } catch (error) {
    if (!remote || error.data?.rahmen !== 'marke_unbekannt') throw error;
    const now = await api.get(url`/api/designs/${id}`);
    const { elements, lost } = renewMarks(value.elements, now.elements);
    // Nach einem Neustart des Rahmens sind nur die Marken neu, an der Seite hat niemand etwas geändert.
    const same = !lost && base && base === now.updated_at;
    if (!same && !await confirmDialog({ title: t('This page was changed somewhere else'), text: [t('Your changes are still here. If you save now, your version counts and the other one stays under “Earlier versions”.'), lost && t('A calendar, place or Home Assistant will then be missing in one spot and has to be entered again.')].filter(Boolean).join(' '), confirm: t('Save my version') })) throw cancelled();
    return api.put(url`/api/designs/${id}`, { ...value, elements, base: now.updated_at });
  }
}

const outdated = (error) => error.status === 409 && [error.code, error.data?.rahmen].includes('seite_geaendert');
/** Setzt die Änderungen von base nach mine auf den Stand now. null: Beide haben dasselbe geändert. */
function merge(base, mine, now) {
  const part = (page) => ({ name: page.name, canvas: page.canvas, elements: page.elements && renewMarks(page.elements, now.elements || [], { keep: true }).elements });
  let clash = false;
  const both = rebase(part(base), part(mine), part(now), () => { clash = true; });
  return clash ? null : { ...mine, ...both };
}
/** Speichern einer vorhandenen Seite für createDraft. draft() liefert den Entwurf. Wurde sie woanders geändert, kommt beides zusammen; nur bei einem Widerspruch wird gefragt. */
export function pageSaver(id, draft, signal) {
  let tried = null; // ohne Antwort geblieben: Steht genau das jetzt auf dem Rahmen, war es kein anderes Gerät.
  return async (value) => {
    let base = draft().saved;
    // Zwischen Nachsehen und Speichern kann ein anderes Gerät schneller sein: Dann noch einmal vom neuen Stand aus.
    for (let round = 0; ; round++) {
      const now = await api.get(url`/api/designs/${id}`, { signal });
      if (now.updated_at !== base.updated_at) {
        const own = alike(now, value) || (tried && alike(now, tried, { hidden: true }));
        const both = own ? value : merge(base, value, now);
        if (!both && !(await confirmDialog({ title: t('This page was changed somewhere else'), text: t('Last changed {updated_at}, on another device or in another window. If you save now, your version counts. The other one stays under “Earlier versions”.', { updated_at: dayTime(now.updated_at) }), confirm: t('Save my version') }))) throw cancelled();
        value = both || value;
        base = now;
      }
      try { const done = await putPage(id, value, now.updated_at); tried = null; return done; } catch (error) {
        if (error.uncertain) tried = value;
        if (!outdated(error) || round > 3) throw error;
      }
    }
  };
}

/**
 * Legt eine Seite an, auch nach einer ausgebliebenen Antwort nur einmal. known: Promise auf die Kennungen, die es vorher schon gab, oder null.
 * Liefert save(value) für createDraft und id.
 */
export function pageMaker(folder, known) {
  let tried = null;
  const maker = {
    id: null,
    async save(value) {
      const { name, canvas, elements } = value;
      if (!maker.id && tried) {
        const before = await known; const { designs } = await api.get('/api/designs');
        const same = designs.filter((d) => d.name.trim() === tried.name.trim() && before && !before.includes(d.id));
        for (const d of same) { const page = await api.get(url`/api/designs/${d.id}`); if (alike(page, tried, { hidden: true })) { maker.id = d.id; break; } }
        if (maker.id && alike(value, tried)) return;
      }
      if (maker.id) { await api.put(url`/api/designs/${maker.id}`, { name, canvas, elements }); return; }
      try { maker.id = (await api.post('/api/designs', { name, canvas, elements, folder })).id; } catch (error) { if (error.uncertain) tried = { name, canvas, elements }; throw error; }
    },
  };
  return maker;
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
