// "Als Vorlage speichern": aus einer Seite wird eine eigene Vorlage. Gefragt wird nur, was die Person auswählt.
import { api, url } from '../core/api.js';
import { h } from '../core/dom.js';
import { form, selectField, switchField, textField } from '../core/fields.js';
import { button, notice, openDialog } from '../core/ui.js';
import { askOf } from './baukasten/felder.js';
import { withoutQr } from './baukasten/wlan.js';
import { kindOf } from './catalog.js';
import { isOrnament } from './hilfe.js';
import { nameOf, setProps, textOf } from './model.js';

export const ownTemplates = (signal) => api.get('/api/templates', { signal });
const ALWAYS = { calendar: 'Kalender', event: 'Termin', place: 'Ort', state: 'Bundesland', wifi: 'WLAN', hass: 'Gerät', news: 'Nachrichtenquelle', period: 'Zeitraum' };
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
    found.set(key, { key, kind, ids: [el.id], name: nameOf(el, names), on, had: !!p.ask, ask: p.ask || (kind === 'photo' ? 'Welches Foto?' : text ? `Was soll statt „${brief(text)}“ stehen?` : 'Welcher Text?') });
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
  return openDialog({ title: 'Als Vorlage speichern', body: (d) => {
    const first = own.find((t) => t.id === replace);
    const name = textField({ label: 'Name der Vorlage', value: first?.name || pageName, maxlength: 80 });
    const about = textField({ label: 'Beschreibung', optional: true, value: first?.about || '', maxlength: 120, hint: 'Steht in der Galerie unter dem Namen.' });
    const target = own.length > 0 && selectField({ label: 'Speichern als', value: replace, options: [{ value: '', label: 'Neue Vorlage' }, ...own.map((t) => ({ value: t.id, label: `Ersetzt „${brief(t.name)}“` }))], onChange: (id) => { const t = own.find((x) => x.id === id); name.value = t?.name || pageName; about.value = t?.about || ''; } });
    const rows = list.map((part) => {
      const ask = textField({ label: 'Frage dazu', value: part.ask, maxlength: 80, onChange: (v) => { part.ask = v; } });
      ask.hidden = !part.on; ask.querySelector('input').setAttribute('aria-label', `Frage zu ${part.name}`);
      const on = switchField({ label: part.name, value: part.on, onChange: (v) => { part.on = v; ask.hidden = !v; } });
      return { part, ask, el: h('div', { class: 'pages-frage' }, on, ask) };
    });
    const choice = h('fieldset', { class: 'feld' }, h('legend', { class: 'feld__name' }, 'Was soll beim Ausfüllen gefragt werden?'),
      rows.length ? [h('p', { class: 'feld__hinweis' }, 'Alles andere bleibt so, wie es jetzt auf der Seite steht.'), rows.map((r) => r.el)] : h('p', { class: 'feld__hinweis' }, 'Auf der Seite sind keine Texte oder Fotos.'),
      always.length > 0 && h('p', { class: 'feld__hinweis' }, `Immer gefragt: ${always.join(', ')}. Kalenderadresse, WLAN-Zugang, Ort und Geräte werden nicht mitgespeichert.`));
    return form({
      fields: [target, name, about, choice].filter(Boolean), submit: 'Vorlage speichern', busy: 'Wird gespeichert',
      check: () => [!name.value.trim() && [name, 'Gib der Vorlage einen Namen.'], ...rows.map((r) => r.part.on && !r.part.ask.trim() && [r.ask, 'Schreib eine Frage oder schalte das Feld aus.'])],
      onSubmit: async () => {
        const body = { name: name.value.trim(), about: about.value.trim(), canvas, elements: asTemplate(elements, list) };
        if (!target?.value) { const made = await api.post('/api/templates', body); d.close({ ...made, undo: () => api.delete(url`/api/templates/${made.id}`) }); return; }
        const path = url`/api/templates/${target.value}`; const before = await api.get(path);
        const made = await api.patch(path, body);
        d.close({ ...made, replaced: true, undo: () => api.patch(path, { name: before.name, about: before.about, canvas: before.canvas, elements: before.elements }) });
      },
    });
  } }).result;
}

/** Für die Menüs: fragt, speichert und liefert die Meldung für die Stelle, an der sie stehen bleibt (oder null). */
export async function templateNotice(page, options) {
  const made = await saveAsTemplate(page, options); if (!made) return null;
  const box = h('div'); const say = (...n) => box.replaceChildren(...n);
  say(notice({ kind: 'success', title: made.replaced ? 'Vorlage ersetzt' : 'Vorlage gespeichert', text: `„${made.name}“ steht unter „Neue Seite“ bei „Meine Vorlagen“.`, actions: [
    button({ label: 'Ansehen', small: true, href: `#seiten/neu?meine=${encodeURIComponent(made.id)}` }),
    button({ label: 'Rückgängig', icon: 'undo-2', small: true, onClick: async () => { await made.undo(); say(notice({ kind: 'info', text: made.replaced ? 'Die Vorlage ist wieder wie vorher.' : 'Die Vorlage liegt im Papierkorb.' })); } })] }));
  return box;
}
