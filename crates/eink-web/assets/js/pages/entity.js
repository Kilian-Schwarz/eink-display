// Geräte aus Home Assistant aus einer Liste wählen; Eintippen bleibt als Ausweg.
import { api } from '../core/api.js';
import { fill, h } from '../core/dom.js';
import { textField } from '../core/fields.js';
import { number } from '../core/format.js';
import { autoLoad, button, disclosure, load, notice, openDialog, skeleton } from '../core/ui.js';
import { t, tn } from '../core/sprache.js';

const WORDS = {
  temperature: { title: t('Choose readings'), count: (n) => tn(n, '{n} reading', '{n} readings'), many: t('Readings'), none: t('Home Assistant has no number values right now.') },
  alarm: { title: t('Choose alarm system'), count: (n) => tn(n, '{n} alarm system', '{n} alarm systems'), one: t('Alarm system'), many: t('Alarm systems'), none: t('No alarm system is set up in Home Assistant.') },
  energy: { title: t('Choose smart plug meter'), count: (n) => tn(n, '{n} smart plug meter', '{n} meters'), one: t('Smart plug meter'), many: t('Counter'), none: t('Home Assistant has no energy meter in kWh.') },
  presence: { title: t('Choose people and devices'), count: (n) => tn(n, '{n} person or device', '{n} people and devices'), many: t('People and devices'), none: t('No people or tracking devices are set up in Home Assistant.') },
};
const STATE = { home: t('at home'), not_home: t('away'), disarmed: t('off'), armed_home: t('armed (home)'), armed_away: t('armed (away)'), armed_night: t('armed (night)'), armed_vacation: t('armed (vacation)'), armed_custom_bypass: t('armed'), arming: t('arming'), pending: t('waiting'), triggered: t('triggered'), unavailable: t('unavailable'), unknown: t('unknown') };
const reading = (e) => {
  const value = Number(e.state);
  if (e.state.trim() !== '' && Number.isFinite(value)) return `${number(value, 1)}${e.unit ? ` ${e.unit}` : ''}`;
  return STATE[e.state] || e.state;
};
const split = (value) => String(value || '').split(',').map((s) => s.trim()).filter(Boolean);
const SHOWN = 60;

// Namen für die Anzeige des Gewählten, sobald die Liste einmal geladen war.
const names = new Map();

/** Zeigt die Auswahl. Liefert die neuen Kennungen oder null. */
async function choose({ mode, chosen, signal }) {
  const many = !['alarm', 'energy'].includes(mode);
  const words = WORDS[mode] || WORDS.temperature;
  const picked = new Set(chosen);
  const area = h('div', { class: 'stapel' });
  const dialog = openDialog({
    title: words.title, body: area, wide: true,
    actions: many ? (d) => [button({ label: t('Cancel'), onClick: () => d.close() }), button({ label: t('Use selection'), kind: 'main', onClick: () => d.close([...picked]) })] : undefined,
  });
  load(area, (s) => api.get(`/api/hass/entities?kind=${encodeURIComponent(mode)}`, { signal: s, timeout: 70000 }), {
    signal, placeholder: () => skeleton('zeilen', 5),
    render: ({ entities }) => {
      for (const e of entities) names.set(e.id, e.name || e.id);
      if (!entities.length) return notice({ kind: 'info', text: words.none });
      const list = h('div', { class: 'entitaeten', role: 'group', aria: { label: words.many } });
      const count = h('p', { class: 'feld__hinweis', role: 'status' });
      let hits = [];
      let line;
      let n = SHOWN;
      const rest = autoLoad({ signal, more: () => { list.append(...hits.slice(n, n + SHOWN).map(line)); n += SHOWN; return n < hits.length; } });
      const draw = () => {
        const parts = search.value.trim().toLowerCase().split(/\s+/).filter(Boolean);
        hits = entities.filter((e) => { const text = `${e.name} ${e.area} ${e.id}`.toLowerCase(); return parts.every((p) => text.includes(p)); });
        // Schon Gewähltes steht oben, damit man es wieder abwählen kann.
        hits.sort((a, b) => picked.has(b.id) - picked.has(a.id));
        line = (e) => {
          const text = h('span', { class: 'zeile__text' }, h('strong', null, e.name || e.id), h('small', null, [e.area, reading(e)].filter(Boolean).join(' · ')), h('small', { class: 'entitaeten__kennung' }, e.id));
          if (!many) return h('button', { class: 'zeile', type: 'button', aria: { pressed: picked.has(e.id) }, on: { click: () => dialog.close([e.id]) } }, text);
          return h('label', { class: 'zeile' }, h('input', { type: 'checkbox', class: 'haken', checked: picked.has(e.id), on: { change: (ev) => { if (ev.target.checked) picked.add(e.id); else picked.delete(e.id); } } }), text);
        };
        n = SHOWN;
        fill(list, hits.slice(0, n).map(line));
        rest.reset();
        count.textContent = !hits.length ? t('Nothing found. Search by name, room or ID.') : words.count(hits.length);
      };
      const search = textField({ label: t('Search'), type: 'search', hint: t('Name or room, for example “Bathroom”'), onChange: draw });
      draw();
      return [search, count, list, rest];
    },
  });
  return (await dialog.result) || null;
}

/** Feld im Editor: was gewählt ist, „Aus der Liste wählen“, Eintippen aufklappbar. */
export function entityField({ value, mode = 'temperature', onChange, signal }) {
  let ids = split(value);
  const words = WORDS[mode] || WORDS.temperature;
  const shown = h('ul', { class: 'entitaeten__gewaehlt' });
  const paint = () => fill(shown, ids.length ? ids.map((id) => h('li', null, names.has(id) ? h('strong', null, names.get(id)) : null, h('span', { class: 'entitaeten__kennung' }, id))) : h('li', { class: 'feld__hinweis' }, t('Nothing chosen yet.')));
  const set = (next) => { ids = next; typed.value = next.join(', '); paint(); onChange(next.join(', ')); };
  const typed = textField({ label: t('IDs'), value: ids.join(', '), hint: t('As they are named in Home Assistant, separated by commas.'), onChange: (v) => { ids = split(v); paint(); onChange(v); } });
  paint();
  return h('div', { class: 'stapel entitaeten-feld' },
    h('p', { class: 'feld__name' }, ['alarm', 'energy'].includes(mode) ? words.one : words.many), shown,
    button({ label: t('Choose from the list'), icon: 'search', onClick: async () => { const next = await choose({ mode, chosen: ids, signal }); if (next) set(next); } }),
    disclosure({ title: t('Type it in yourself'), children: typed }));
}
