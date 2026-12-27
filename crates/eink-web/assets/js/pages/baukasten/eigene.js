// "Meine Vorlagen" oben in der Galerie: ansehen, benennen, kopieren, ändern, löschen.
import { can, remote } from '../../core/basis.js';
import { api, isAborted, url } from '../../core/api.js';
import { announce, fill, h } from '../../core/dom.js';
import { form, textField } from '../../core/fields.js';
import { plural, shorten } from '../../core/format.js';
import { panelView } from '../../core/panel.js';
import { menu, openDialog, problem, undoBar } from '../../core/ui.js';
import { frame } from '../../core/status.js';
import { picture } from '../data.js';
import { ownTemplates } from '../vorlage.js';
import { complete, upcoming, withSamples } from './felder.js';
import { search } from './vorlagen.js';

const drawn = new Map(); // Kennung, Stand und Displayart -> fertiges Bild; ein Bild kostet den Rahmen rund eine Sekunde

/** Zeichnet nacheinander und nur, was zu sehen ist. */
function painter(signal) {
  const wanted = new Set(); const jobs = new WeakMap(); let busy = false;
  const run = async () => {
    if (busy) return; busy = true;
    while (wanted.size && !signal.aborted) {
      const box = [...wanted][0]; wanted.delete(box); if (!box.isConnected) continue;
      const { t, color, view } = jobs.get(box); const own = frame.status?.panel?.mode; const mode = color ? 'color6' : own === 'color6' ? 'mono' : own;
      const key = `${t.id} ${t.updated_at} ${mode}`; delete view.dataset.fehlt;
      try {
        if (!drawn.has(key)) {
          const full = await api.get(url`/api/templates/${t.id}`, { signal });
          await picture({ inline: { id: '', version: 2, name: t.name, canvas: full.canvas, elements: withSamples(upcoming(complete(full.elements))) } }, { mode, clientId: 'meine-vorlagen', signal, onPicture: (a) => { drawn.set(key, a); } });
          if (drawn.size > 40) drawn.delete(drawn.keys().next().value);
        }
        if (drawn.has(key) && !signal.aborted) await view.show(drawn.get(key), { signal });
      } catch (error) { if (!isAborted(error)) { view.dataset.fehlt = 'ja'; if (!box.querySelector('.pages-ohne-bild')) box.append(h('span', { class: 'pages-ohne-bild' }, 'Keine Vorschau')); } }
    }
    busy = false;
  };
  const near = new IntersectionObserver((entries) => { for (const e of entries) if (e.isIntersecting) { near.unobserve(e.target); wanted.add(e.target); } run(); }, { rootMargin: '200px' });
  signal.addEventListener('abort', () => near.disconnect());
  return { add(box, job) { jobs.set(box, job); near.observe(box); } };
}

const rename = (t) => openDialog({ title: 'Vorlage umbenennen', body: (d) => {
  const name = textField({ label: 'Name der Vorlage', value: t.name, maxlength: 80 }); const about = textField({ label: 'Beschreibung', optional: true, value: t.about, maxlength: 120 });
  return form({ fields: [name, about], submit: 'Namen speichern', busy: 'Wird gespeichert', check: () => [!name.value.trim() && [name, 'Gib der Vorlage einen Namen.']], onSubmit: async () => { await api.patch(url`/api/templates/${t.id}`, { name: name.value.trim(), about: about.value.trim() }); d.close(true); } });
} }).result;

/** Liefert { el, draw({ words, color }) }. Gibt es keine eigenen Vorlagen, bleibt el leer. more: Angaben für den Link zum Ausfüllen. */
export function ownSection(ctx, { more, color, words, focus }) {
  const { signal } = ctx; const el = h('section', { class: 'bk-meine', aria: { label: 'Meine Vorlagen' }, hidden: true }); const paint = painter(signal);
  const grid = h('ul', { class: 'kacheln bk-vorlagen', aria: { label: 'Meine Vorlagen' } }); const message = h('div'); const none = h('p', { class: 'feld__hinweis' });
  let list = []; const now = { words, color };
  const act = (fn) => async () => { fill(message); try { await fn(); } catch (error) { if (!isAborted(error)) fill(message, problem(error)); } };
  const tile = (t) => {
    const view = panelView({ alt: `Vorschau von „${t.name}“`, mode: 'thumb' }); const name = shorten(t.name, 30); const box = h('span', { class: 'kachel__bild' }, view);
    paint.add(box, { t, view, color: now.color });
    const path = url`/api/templates/${t.id}`;
    const items = [
      { label: 'Umbenennen', icon: 'pencil', onSelect: act(async () => { if (await rename(t)) await load(t.id); }) },
      !remote && { label: 'Gestaltung ändern', icon: 'layout-dashboard', onSelect: act(async () => { const full = await api.get(path, { signal }); const page = await api.post('/api/designs', { name: `Entwurf: ${t.name}`.slice(0, 80), canvas: full.canvas, elements: complete(full.elements) }); ctx.navigate(ctx.link('seiten', page.id, 'gestalten', { vorlage: t.id })); }) },
      { label: 'Kopie anlegen', icon: 'copy', onSelect: act(async () => { const copy = await api.post(`${path}/duplicate`); await load(copy.id); announce('Kopie angelegt'); }) },
      can('GET /api/designs/{id}/file') && { label: 'Als Datei speichern', icon: 'download', onSelect: act(async () => { const { saveAsFile } = await import('../share.js'); await saveAsFile({ id: t.id, name: t.name }, { signal }); }) },
      { label: 'Löschen', icon: 'trash-2', danger: true, onSelect: act(async () => { await api.delete(path); await load(); undoBar({ text: `Vorlage „${name}“ liegt im Papierkorb`, undo: async () => { await api.post(url`/api/gone-templates/${t.id}/restore`); if (!signal.aborted) await load(t.id); } }); }) },
    ].filter(Boolean);
    return h('li', { class: 'kachel pages-karte', data: { id: t.id } }, h('a', { class: 'kachel__knopf', href: ctx.link('seiten', 'neu', t.id, ...more) }, box, h('span', { class: 'kachel__titel' }, t.name), t.about && h('span', { class: 'kachel__zusatz' }, t.about)), h('div', { class: 'knopfreihe' }, menu({ label: `Mehr zu ${name}`, items, small: true })));
  };
  const draw = (change = {}) => {
    Object.assign(now, change); el.hidden = !list.length && !message.childElementCount;
    const hits = search(list, { words: now.words });
    fill(grid, hits.map(tile)); grid.hidden = !hits.length;
    fill(none, list.length && !hits.length ? 'Keine deiner Vorlagen passt zu dieser Suche.' : ''); none.hidden = !none.textContent;
  };
  async function load(target) {
    try { list = await ownTemplates(signal); fill(message); } catch (error) { if (isAborted(error)) return; fill(message, problem(error, { title: 'Deine eigenen Vorlagen fehlen gerade', retry: () => load() })); }
    draw();
    const card = target && grid.querySelector(`[data-id="${CSS.escape(target)}"]`);
    if (card) { card.scrollIntoView({ block: 'center' }); card.querySelector('a').focus({ preventScroll: true }); card.classList.add('kachel--neu'); }
  }
  fill(el, h('h2', null, 'Meine Vorlagen'), message, grid, none);
  load(focus);
  return { el, draw };
}
