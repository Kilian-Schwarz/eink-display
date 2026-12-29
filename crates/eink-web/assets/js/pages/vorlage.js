// "Als Vorlage speichern": aus einer Seite wird eine eigene Vorlage. Gefragt wird nur, was die Person auswählt.
import { api, url } from '../core/api.js';
import { h } from '../core/dom.js';
import { form, selectField, switchField, textField } from '../core/fields.js';
import { button, confirmDialog, notice, openDialog } from '../core/ui.js';
import { askOf } from './baukasten/felder.js';
import { withoutQr } from './baukasten/wlan.js';
import { kindOf } from './catalog.js';
import { once } from './entwurf.js';
import { isOrnament } from './hilfe.js';
import { nameOf, setProps, textOf } from './model.js';
import { t } from '../core/sprache.js';

export const ownTemplates = (signal) => api.get('/api/templates', { signal });
const ALWAYS = { calendar: t('Calendar'), event: t('Event'), place: t('Place'), state: t('State'), wifi: t('Wi-Fi'), hass: t('Device'), news: t('News source'), period: t('Time period') };
const asked = (el) => (el.visible === false || el.properties?.fill ? null : kindOf(el) === 'text' ? 'text' : kindOf(el) === 'image' ? 'photo' : null);
const keyOf = (el, kind) => [kind, el.properties?.slot || el.id, kind === 'text' && el.properties.part].filter(Boolean).join(':');
const brief = (t) => { const s = t.replace(/\s+/g, ' ').trim(); return s.length > 32 ? `${s.slice(0, 31).trimEnd()}…` : s; };

/** Texte und Fotos mit einem Vorschlag, ob und wie danach gefragt wird: { key, kind, ids, name, on, ask } */
export function parts(elements, names) {
  const guided = elements.some((el) => el.properties?.ask); const found = new Map();
  for (const el of [...elements].sort((a, b) => Math.round(a.y / 40) - Math.round(b.y / 40) || a.x - b.x)) {
    const kind = asked(el); if (!kind) continue;
    const key = keyOf(el, kind); const p = el.properties; const old = found.get(key);
    if (old) { old.ids.push(el.id); if (p.ask && !old.had) Object.assign(old, { ask: p.ask, on: true, had: true }); continue; }
    const text = kind === 'text' && textOf(el).trim();
    // Stammt die Seite aus einer Vorlage, war Nichtgefragtes dort Absicht.
    const on = kind === 'photo' ? !p.fixed : !!p.ask || (!guided && !!text && !isOrnament(el));
    found.set(key, { key, kind, ids: [el.id], name: nameOf(el, names), on, had: !!p.ask, ask: p.ask || (kind === 'photo' ? t('Which photo?') : text ? t('What should replace “{text}”?', { text: brief(text) }) : t('Which text?')) });
  }
  return [...found.values()].map(({ had, ...x }) => x);
}
/** Kurze Namen der Angaben, nach denen ohnehin immer gefragt wird. */
export const alwaysAsked = (elements) => [...new Set(elements.filter((el) => el.visible !== false).map((el) => ALWAYS[askOf(el)]).filter(Boolean))];

/** Trägt die Auswahl in die Elemente ein. */
export function asTemplate(elements, chosen) {
  const by = new Map(chosen.flatMap((part) => part.ids.map((id) => [id, part])));
  return withoutQr(elements).map((el) => {
    const part = by.get(el.id); if (!part) return el;
    if (part.on) return setProps(el, { ask: part.ask, slot: el.properties.slot || el.id, fixed: undefined });
    return setProps(el, part.kind === 'photo' ? { fixed: true, ask: undefined } : { ask: undefined });
  });
}

/**
 * Dialog zu einer Seite { name, canvas, elements } (auch ungespeichert). replace: Kennung der Vorlage, die ersetzt werden soll.
 * Liefert die gespeicherte Vorlage mit undo() oder undefined.
 */
export async function saveAsTemplate({ name: pageName, canvas, elements }, { names, replace = '', signal } = {}) {
  const own = await ownTemplates(signal);
  if (!own.some((t) => t.id === replace)) replace = '';
  const list = parts(elements, names); const always = alwaysAsked(elements);
  const make = once(() => ownTemplates(signal), Promise.resolve(own.map((t) => t.id))); let tried = null; let touched = false;
  return openDialog({ title: t('Save as template'), mayClose: async () => !touched || confirmDialog({ title: t('Discard entries?'), text: t('This template is not saved yet.'), confirm: t('Discard'), cancel: t('Keep editing') }), body: (d) => {
    const first = own.find((t) => t.id === replace);
    const name = textField({ label: t('Template name'), value: first?.name || pageName, maxlength: 80 });
    const about = textField({ label: t('Description'), optional: true, value: first?.about || '', maxlength: 120, hint: t('Shown below the name in the gallery.') });
    let filled = [name.value, about.value]; // Selbst Getipptes bleibt beim Wechsel der Vorlage stehen.
    const target = own.length > 0 && selectField({ label: t('Save as'), value: replace, options: [{ value: '', label: t('New template') }, ...own.map((x) => ({ value: x.id, label: t('Replaces “{name}”', { name: brief(x.name) }) }))], onChange: (id) => { const old = own.find((x) => x.id === id); const next = [old?.name || pageName, old?.about || '']; [name, about].forEach((f, i) => { if (f.value === filled[i]) f.value = next[i]; }); filled = next; } });
    const rows = list.map((part) => {
      const ask = textField({ label: t('Question to ask'), value: part.ask, maxlength: 80, onChange: (v) => { part.ask = v; } });
      ask.hidden = !part.on; ask.querySelector('input').setAttribute('aria-label', t('Question for {name}', { name: part.name }));
      const on = switchField({ label: part.name, value: part.on, onChange: (v) => { part.on = v; ask.hidden = !v; } });
      return { part, ask, el: h('div', { class: 'pages-frage' }, on, ask) };
    });
    const choice = h('fieldset', { class: 'feld' }, h('legend', { class: 'feld__name' }, t('What should people be asked when they fill it in?')),
      rows.length ? [h('p', { class: 'feld__hinweis' }, t('Everything else stays just as it is on the page now.')), rows.map((r) => r.el)] : h('p', { class: 'feld__hinweis' }, t('There are no texts or photos on this page.')),
      always.length > 0 && h('p', { class: 'feld__hinweis' }, t('Always asked: {x1}. Calendar address, Wi-Fi details, place and devices are not saved with it.', { x1: always.join(', ') })));
    const el = form({
      fields: [target, name, about, choice].filter(Boolean), submit: t('Save template'), busy: t('Saving'),
      check: () => [!name.value.trim() && [name, t('Give the template a name.')], ...rows.map((r) => r.part.on && !r.part.ask.trim() && [r.ask, t('Write a question or turn this one off.')])],
      onSubmit: async () => {
        const body = { name: name.value.trim(), about: about.value.trim(), canvas, elements: asTemplate(elements, list) };
        if (!target?.value) { const last = tried; tried = body; let made = await make(() => api.post('/api/templates', body), (x) => x.name === last.name); if (!made.elements && JSON.stringify(last) !== JSON.stringify(body)) made = await api.patch(url`/api/templates/${made.id}`, body); d.close({ ...made, undo: () => api.delete(url`/api/templates/${made.id}`) }); return; }
        const path = url`/api/templates/${target.value}`; const before = await api.get(path);
        const made = await api.patch(path, body);
        d.close({ ...made, replaced: true, undo: () => api.patch(path, { name: before.name, about: before.about, canvas: before.canvas, elements: before.elements }) });
      },
    });
    el.addEventListener('input', () => { touched = true; });
    return el;
  } }).result;
}

/** Für die Menüs: fragt, speichert und liefert die Meldung für die Stelle, an der sie stehen bleibt (oder null). */
export async function templateNotice(page, options) {
  const made = await saveAsTemplate(page, options); if (!made) return null;
  const box = h('div'); const say = (...n) => box.replaceChildren(...n);
  say(notice({ kind: 'success', title: made.replaced ? t('Template replaced') : t('Template saved'), text: t('You will find “{name}” under “New page”, “My templates”.', { name: made.name }), actions: [
    button({ label: t('View|verb'), small: true, href: `#seiten/neu?meine=${encodeURIComponent(made.id)}` }),
    button({ label: t('Undo'), icon: 'undo-2', small: true, onClick: async () => { await made.undo(); say(notice({ kind: 'info', text: made.replaced ? t('The template is back to how it was.') : t('The template is in the trash.') })); } })] }));
  return box;
}
