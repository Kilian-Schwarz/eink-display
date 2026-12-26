// Geräte aus Home Assistant aus einer Liste wählen; Eintippen bleibt als Ausweg.
import { api } from '../core/api.js';
import { fill, h } from '../core/dom.js';
import { textField } from '../core/fields.js';
import { number, plural } from '../core/format.js';
import { autoLoad, button, disclosure, load, notice, openDialog, skeleton } from '../core/ui.js';

const WORDS = {
  temperature: { one: 'Messwert', many: 'Messwerte', none: 'Home Assistant nennt gerade keine Zahlenwerte.' },
  alarm: { one: 'Alarmanlage', many: 'Alarmanlagen', none: 'In Home Assistant ist keine Alarmanlage eingerichtet.' },
  energy: { one: 'Zähler der Steckdose', many: 'Zähler', none: 'Home Assistant nennt keinen Energiezähler in kWh.' },
  presence: { one: 'Person oder Gerät', many: 'Personen und Geräte', none: 'In Home Assistant sind keine Personen oder Ortungsgeräte eingerichtet.' },
};
const STATE = { home: 'zu Hause', not_home: 'unterwegs', disarmed: 'aus', armed_home: 'scharf (zu Hause)', armed_away: 'scharf (abwesend)', armed_night: 'scharf (Nacht)', armed_vacation: 'scharf (Urlaub)', armed_custom_bypass: 'scharf', arming: 'wird scharf', pending: 'wartet', triggered: 'ausgelöst', unavailable: 'nicht erreichbar', unknown: 'unbekannt' };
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
    title: many ? `${words.many} wählen` : `${words.one} wählen`, body: area, wide: true,
    actions: many ? (d) => [button({ label: 'Abbrechen', onClick: () => d.close() }), button({ label: 'Auswahl übernehmen', kind: 'main', onClick: () => d.close([...picked]) })] : undefined,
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
        count.textContent = !hits.length ? 'Nichts gefunden. Suche nach Name, Raum oder Kennung.' : plural(hits.length, words.one, words.many);
      };
      const search = textField({ label: 'Suchen', type: 'search', hint: 'Name oder Raum, zum Beispiel „Bad“', onChange: draw });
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
  const paint = () => fill(shown, ids.length ? ids.map((id) => h('li', null, names.has(id) ? h('strong', null, names.get(id)) : null, h('span', { class: 'entitaeten__kennung' }, id))) : h('li', { class: 'feld__hinweis' }, 'Noch nichts gewählt.'));
  const set = (next) => { ids = next; typed.value = next.join(', '); paint(); onChange(next.join(', ')); };
  const typed = textField({ label: 'Kennungen', value: ids.join(', '), hint: 'So, wie sie in Home Assistant heißen, mit Komma getrennt.', onChange: (v) => { ids = split(v); paint(); onChange(v); } });
  paint();
  return h('div', { class: 'stapel entitaeten-feld' },
    h('p', { class: 'feld__name' }, ['alarm', 'energy'].includes(mode) ? words.one : words.many), shown,
    button({ label: 'Aus der Liste wählen', icon: 'search', onClick: async () => { const next = await choose({ mode, chosen: ids, signal }); if (next) set(next); } }),
    disclosure({ title: 'Selbst eintippen', children: typed }));
}
