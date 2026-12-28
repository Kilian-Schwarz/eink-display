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
import { t } from '../../core/sprache.js';

const drawn = new Map(); // Kennung, Stand und Displayart -> fertiges Bild; ein Bild kostet den Rahmen rund eine Sekunde

/** Zeichnet nacheinander und nur, was zu sehen ist. */
function painter(signal) {
  const wanted = new Set(); const jobs = new WeakMap(); let busy = false;
  const run = async () => {
    if (busy) return; busy = true;
    while (wanted.size && !signal.aborted) {
      const box = [...wanted][0]; wanted.delete(box); if (!box.isConnected) continue;
      const { tpl, color, view } = jobs.get(box); const own = frame.status?.panel?.mode; const mode = color ? 'color6' : own === 'color6' ? 'mono' : own;
      const key = `${tpl.id} ${tpl.updated_at} ${mode}`; delete view.dataset.fehlt;
      try {
        if (!drawn.has(key)) {
          const full = await api.get(url`/api/templates/${tpl.id}`, { signal });
          await picture({ inline: { id: '', version: 2, name: tpl.name, canvas: full.canvas, elements: withSamples(upcoming(complete(full.elements))) } }, { mode, clientId: 'meine-vorlagen', signal, onPicture: (a) => { drawn.set(key, a); } });
          if (drawn.size > 40) drawn.delete(drawn.keys().next().value);
        }
        if (drawn.has(key) && !signal.aborted) await view.show(drawn.get(key), { signal });
      } catch (error) { if (!isAborted(error)) { view.dataset.fehlt = 'ja'; if (!box.querySelector('.pages-ohne-bild')) box.append(h('span', { class: 'pages-ohne-bild' }, t('No preview'))); } }
    }
    busy = false;
  };
  const near = new IntersectionObserver((entries) => { for (const e of entries) if (e.isIntersecting) { near.unobserve(e.target); wanted.add(e.target); } run(); }, { rootMargin: '200px' });
  signal.addEventListener('abort', () => near.disconnect());
  return { add(box, job) { jobs.set(box, job); near.observe(box); } };
}

const rename = (tpl) => openDialog({ title: t('Rename template'), body: (d) => {
  const name = textField({ label: t('Template name'), value: tpl.name, maxlength: 80 }); const about = textField({ label: t('Description'), optional: true, value: tpl.about, maxlength: 120 });
  return form({ fields: [name, about], submit: t('Save name'), busy: t('Saving'), check: () => [!name.value.trim() && [name, t('Give the template a name.')]], onSubmit: async () => { await api.patch(url`/api/templates/${tpl.id}`, { name: name.value.trim(), about: about.value.trim() }); d.close(true); } });
} }).result;

/** Liefert { el, draw({ words, color }) }. Gibt es keine eigenen Vorlagen, bleibt el leer. more: Angaben für den Link zum Ausfüllen. */
export function ownSection(ctx, { more, color, words, focus }) {
  const { signal } = ctx; const el = h('section', { class: 'bk-meine', aria: { label: t('My templates') }, hidden: true }); const paint = painter(signal);
  const grid = h('ul', { class: 'kacheln bk-vorlagen', aria: { label: t('My templates') } }); const message = h('div'); const none = h('p', { class: 'feld__hinweis' });
  let list = []; const now = { words, color };
  const act = (fn) => async () => { fill(message); try { await fn(); } catch (error) { if (!isAborted(error)) fill(message, problem(error)); } };
  const tile = (tpl) => {
    const view = panelView({ alt: t('Preview of “{name}”', { name: tpl.name }), mode: 'thumb' }); const name = shorten(tpl.name, 30); const box = h('span', { class: 'kachel__bild' }, view);
    paint.add(box, { tpl, view, color: now.color });
    const path = url`/api/templates/${tpl.id}`;
    const items = [
      { label: t('Rename'), icon: 'pencil', onSelect: act(async () => { if (await rename(tpl)) await load(tpl.id); }) },
      !remote && { label: t('Edit design'), icon: 'layout-dashboard', onSelect: act(async () => { const full = await api.get(path, { signal }); const page = await api.post('/api/designs', { name: t('Draft: {name}', { name: tpl.name }).slice(0, 80), canvas: full.canvas, elements: complete(full.elements) }); ctx.navigate(ctx.link('seiten', page.id, 'gestalten', { vorlage: tpl.id })); }) },
      { label: t('Make a copy'), icon: 'copy', onSelect: act(async () => { const copy = await api.post(`${path}/duplicate`); await load(copy.id); announce(t('Copy made')); }) },
      can('GET /api/designs/{id}/file') && { label: t('Save as file'), icon: 'download', onSelect: act(async () => { const { saveAsFile } = await import('../share.js'); await saveAsFile({ id: tpl.id, name: tpl.name }, { signal }); }) },
      { label: t('Delete'), icon: 'trash-2', danger: true, onSelect: act(async () => { await api.delete(path); await load(); undoBar({ text: t('Template “{name}” is in the trash', { name }), undo: async () => { await api.post(url`/api/gone-templates/${tpl.id}/restore`); if (!signal.aborted) await load(tpl.id); } }); }) },
    ].filter(Boolean);
    return h('li', { class: 'kachel pages-karte', data: { id: tpl.id } }, h('a', { class: 'kachel__knopf', href: ctx.link('seiten', 'neu', tpl.id, ...more) }, box, h('span', { class: 'kachel__titel' }, tpl.name), tpl.about && h('span', { class: 'kachel__zusatz' }, tpl.about)), h('div', { class: 'knopfreihe' }, menu({ label: t('More about {name}', { name }), items, small: true })));
  };
  const draw = (change = {}) => {
    Object.assign(now, change); el.hidden = !list.length && !message.childElementCount;
    const hits = search(list, { words: now.words });
    fill(grid, hits.map(tile)); grid.hidden = !hits.length;
    fill(none, list.length && !hits.length ? t('None of your templates match this search.') : ''); none.hidden = !none.textContent;
  };
  async function load(target) {
    try { list = await ownTemplates(signal); fill(message); } catch (error) { if (isAborted(error)) return; fill(message, problem(error, { title: t('Your own templates can’t be shown right now'), retry: () => load() })); }
    draw();
    const card = target && grid.querySelector(`[data-id="${CSS.escape(target)}"]`);
    if (card) { card.scrollIntoView({ block: 'center' }); card.querySelector('a').focus({ preventScroll: true }); card.classList.add('kachel--neu'); }
  }
  fill(el, h('h2', null, t('My templates')), message, grid, none);
  load(focus);
  return { el, draw };
}
