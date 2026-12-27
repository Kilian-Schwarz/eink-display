// Formular für einen Text, der sich nach der Tageszeit richtet. Gleich beim Ausfüllen und beim freien Gestalten.
import { api } from '../core/api.js';
import { fill, h } from '../core/dom.js';
import { choiceField, dateField, selectField, switchField, textArea, textField, timeField } from '../core/fields.js';
import { peopleRow } from '../core/people.js';
import { button, disclosure } from '../core/ui.js';
import { OCCASIONS, PARTS, TONES, asleep, clash, fillIn, isFeast, lines, momentOf, sayFor } from './tageszeit.js';

let known; // Ruhezeit, einmal je Fenster geholt
export const quietTime = () => (known ??= api.get('/settings').then((s) => (s.sleep_start && s.sleep_end ? { from: s.sleep_start, to: s.sleep_end } : null)).catch(() => { known = undefined; return null; }));

/** value: readGreeting(el). onChange(wert). preview(zeitpunkt | null) zeigt eine andere Tageszeit. fixed baut das Feld für den festen Text. */
export function greetingField({ value, onChange, preview, fixed, label = 'Text', max = 0, quiet }) {
  let g = value; let tone = 'liebevoll'; let look = '';
  const body = h('div', { class: 'stapel' }); const box = h('div', { class: 'stapel gruss' });
  const change = (next) => { g = { ...g, ...next }; onChange(g); };
  const choice = choiceField({ label: 'Was soll dort stehen?', layout: 'liste', value: g.mode, onChange: (mode) => { g = fillIn({ ...g, mode }, tone); onChange(g); look = ''; preview?.(null); draw(); },
    options: [{ value: 'fixed', label: 'Immer derselbe Text' }, ...(g.only ? [] : [{ value: 'parts', label: 'Passend zur Tageszeit', text: 'Morgens, mittags, abends, nachts' }]), ...(g.only || g.mode === 'daily' ? [{ value: 'daily', label: 'Jeden Tag ein anderer Text' }] : [])] });
  const chips = (key, get, set) => {
    const row = h('div', { class: 'gruss__saetze' });
    const show = () => fill(row, sayFor(key)[tone].filter((s) => !lines(get()).includes(s)).map((s) => button({ label: s.replace(/,? ?\{name\}/, g.name ? `, ${g.name}` : ''), icon: 'plus', small: true, onClick: () => { set([...lines(get()), s].join('\n')); show(); } })));
    show(); return { row, show };
  };
  const long = (text) => { const most = lines(text).map((l) => l.replace(/\{name\}/gi, g.name).length).reduce((a, b) => Math.max(a, b), 0); return max && most > max ? `Der längste Satz hat ${most} Zeichen, gut passen ${max}. Alle Sätze werden dann kleiner geschrieben.` : ''; };
  const sentences = (key, name, get, set) => {
    const note = h('p', { class: 'feld__hinweis', role: 'status' });
    const area = textArea({ label: name, rows: 3, value: get(), hint: 'Je Zeile ein Satz. Jeden Tag kommt der nächste.', onChange: (v) => { set(v); suggest?.show(); note.textContent = long(v); } });
    const suggest = key && chips(key, get, (v) => { set(v); area.value = v; note.textContent = long(v); });
    note.textContent = long(get());
    return [area, note, suggest?.row];
  };
  const tones = () => selectField({ label: 'Vorschläge im Ton', value: tone, options: TONES, onChange: (v) => { tone = v; draw(); } });
  const who = () => textField({ label: 'Für wen?', optional: true, value: g.name, maxlength: 30, hint: 'Der Name steht dort, wo du {name} schreibst. Den Tag setzt {wochentag} ein.', onChange: (v) => change({ name: v }) });
  const fromList = () => {
    const spot = h('div', { hidden: !g.useBirthdays }); const list = (people) => { g = { ...g, listDays: people.map((p) => p.day) }; };
    const fillSpot = () => { spot.hidden = !g.useBirthdays; if (g.useBirthdays && !spot.firstChild) fill(spot, peopleRow({ onList: list, onChange: () => preview?.(null) })); };
    fillSpot();
    return [switchField({ label: 'Geburtstage aus deiner Liste', hint: 'An diesem Tag steht dort zum Beispiel „Oma Erna wird heute 80“.', value: g.useBirthdays, onChange: (v) => { change({ useBirthdays: v }); fillSpot(); } }), spot];
  };
  const days = () => [
    isFeast(g) && h('p', { class: 'feld__hinweis' }, 'Heute ist ein besonderer Tag, darum zeigt das Bild den Glückwunsch dafür.'),
    switchField({ label: 'Festtage beachten', hint: `Weihnachten, Silvester, Neujahr und Ostern. Zum Beispiel „${OCCASIONS[0][1].replace(', {name}', '')}“.`, value: g.special, onChange: (v) => change({ special: v }) }),
    fromList(),
    dateField({ label: g.name ? `Geburtstag von ${g.name}` : 'Geburtstag', optional: true, value: g.birthday ? `2024-${g.birthday}` : '', hint: 'An diesem Tag gratuliert der Rahmen. Das Jahr spielt keine Rolle.', onChange: (v) => change({ birthday: v ? v.slice(5) : '' }) })];
  const watch = () => {
    const at = (key, from) => { look = look === key ? '' : key; preview(look ? momentOf(from, g) : null); show(); };
    const row = h('div', { class: 'gruss__zeiten', role: 'group', aria: { label: 'Vorschau für eine Tageszeit' } });
    const show = () => fill(row, [['', 'Jetzt'], ...Object.entries(PARTS).map(([k, p]) => [k, p.label])].map(([k, name]) => h('button', { type: 'button', class: 'gruss__zeit', aria: { pressed: look === k }, on: { click: () => (k ? at(k, g.parts[k].from) : (look = '', preview(null), show())) } }, name)));
    show(); return h('div', { class: 'stapel' }, h('strong', null, 'Im Bild ansehen'), row);
  };
  function draw() {
    if (g.mode === 'fixed') { fill(body, fixed((v) => change({ text: v }))); return; }
    if (g.mode === 'daily') { fill(body, who(), g.only && tones(), sentences(g.only, label, () => g.daily, (v) => change({ daily: v })), days()); return; }
    const warn = h('div', { class: 'stapel', role: 'status' });
    const check = () => {
      const night = Object.entries(PARTS).filter(([k]) => lines(g.parts[k].texts).length && asleep(g.parts[k].from, quiet)).map(([, p]) => p.label); const twice = clash(g);
      fill(warn, night.length > 0 && h('p', { class: 'feld__hinweis' }, `${night.join(' und ')} beginnt in der Ruhezeit (${quiet.from} bis ${quiet.to} Uhr). Dann wechselt das Bild nicht. Lass den Abschnitt früher beginnen.`), twice && h('p', { class: 'feld__hinweis' }, `${twice.map((k) => PARTS[k].label).join(' und ')} beginnen zur gleichen Zeit. Es gilt nur einer davon.`));
    };
    const part = ([key, p]) => {
      const put = (next) => { change({ parts: { ...g.parts, [key]: { ...g.parts[key], ...next } } }); check(); };
      return disclosure({ title: p.label, summary: `ab ${g.parts[key].from} Uhr`, children: h('div', { class: 'stapel' }, timeField({ label: 'Beginnt um', value: g.parts[key].from, onChange: (v) => { if (v) put({ from: v }); } }), sentences(key, `Sätze für ${p.label.toLowerCase()}`, () => g.parts[key].texts, (v) => put({ texts: v })), h('p', { class: 'feld__hinweis' }, 'Ohne Satz gilt der Abschnitt davor weiter.')) });
    };
    fill(body, preview && watch(), who(), tones(), Object.entries(PARTS).map(part), warn, days()); check();
  }
  draw(); fill(box, choice, body);
  return box;
}

/** „Nur zu bestimmter Zeit zeigen“ für jedes Element. */
export function shownField({ value, onChange }) {
  const box = h('div', { class: 'stapel' });
  const draw = () => fill(box, switchField({ label: 'Nur zu bestimmter Zeit zeigen', hint: 'Zum Beispiel ein Bild nur am Morgen.', value: !!value, onChange: (on) => { value = on ? { from: '05:00', to: '11:00' } : undefined; onChange(value); draw(); } }),
    value && h('div', { class: 'gruss__uhrzeiten' }, ['from', 'to'].map((k) => timeField({ label: k === 'from' ? 'Von' : 'Bis', value: value[k], onChange: (v) => { if (v) { value = { ...value, [k]: v }; onChange(value); } } }))));
  draw(); return box;
}
