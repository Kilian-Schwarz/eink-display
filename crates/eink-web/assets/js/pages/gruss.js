// Formular für einen Text, der sich nach der Tageszeit richtet. Gleich beim Ausfüllen und beim freien Gestalten.
import { api } from '../core/api.js';
import { fill, h } from '../core/dom.js';
import { choiceField, dateField, selectField, switchField, textArea, textField, timeField } from '../core/fields.js';
import { peopleRow } from '../core/people.js';
import { listed } from '../core/format.js';
import { button, disclosure } from '../core/ui.js';
import { PARTS, TONES, asleep, clash, fillIn, isFeast, lines, momentOf, occasions, sayFor } from './tageszeit.js';
import { lang, t, tn, weekdayMark } from '../core/sprache.js';

let known; // Ruhezeit, einmal je Fenster geholt
export const quietTime = () => (known ??= api.get('/settings').then((s) => (s.sleep_start && s.sleep_end ? { from: s.sleep_start, to: s.sleep_end } : null)).catch(() => { known = undefined; return null; }));

/** value: readGreeting(el). onChange(wert). preview(zeitpunkt | null) zeigt eine andere Tageszeit. fixed baut das Feld für den festen Text. */
export function greetingField({ value, onChange, preview, fixed, label = t('Text'), max = 0, quiet }) {
  let g = value; let tone = 'liebevoll'; let look = '';
  const body = h('div', { class: 'stapel' }); const box = h('div', { class: 'stapel gruss' });
  const change = (next) => { g = { ...g, ...next }; onChange(g); };
  const choice = choiceField({ label: t('What should it say?'), layout: 'liste', value: g.mode, onChange: (mode) => { g = fillIn({ ...g, mode }, tone); onChange(g); look = ''; preview?.(null); draw(); },
    options: [{ value: 'fixed', label: t('Always the same text') }, ...(g.only ? [] : [{ value: 'parts', label: t('Fits the time of day'), text: t('Morning, midday, evening, night') }]), ...(g.only || g.mode === 'daily' ? [{ value: 'daily', label: t('A different text every day') }] : [])] });
  const chips = (key, get, set) => {
    const row = h('div', { class: 'gruss__saetze' });
    const show = () => fill(row, sayFor(key)[tone].filter((s) => !lines(get()).includes(s)).map((s) => button({ label: s.replace(/,? ?\{name\}/, g.name ? `, ${g.name}` : ''), icon: 'plus', small: true, onClick: () => { set([...lines(get()), s].join('\n')); show(); } })));
    show(); return { row, show };
  };
  const long = (text) => { const most = lines(text).map((l) => l.replace(/\{name\}/gi, g.name).length).reduce((a, b) => Math.max(a, b), 0); return max && most > max ? t('The longest sentence has {most} characters, {max} fit well. All sentences will then be written smaller.', { most, max }) : ''; };
  const sentences = (key, name, get, set) => {
    const note = h('p', { class: 'feld__hinweis', role: 'status' });
    const area = textArea({ label: name, rows: 3, value: get(), hint: t('One sentence per line. Each day brings the next one.'), onChange: (v) => { set(v); suggest?.show(); note.textContent = long(v); } });
    const suggest = key ? chips(key, get, (v) => { set(v); area.value = v; note.textContent = long(v); }) : null;
    note.textContent = long(get());
    return [area, note, suggest?.row];
  };
  const tones = () => selectField({ label: t('Tone of the suggestions'), value: tone, options: TONES, onChange: (v) => { tone = v; draw(); } });
  const who = () => textField({ label: t('Who is it for?'), optional: true, value: g.name, maxlength: 30, hint: t('The name appears where you write {name}. {weekday} adds the day of the week.', { name: '{name}', weekday: weekdayMark(lang) }), onChange: (v) => change({ name: v }) });
  const fromList = () => {
    const spot = h('div', { hidden: !g.useBirthdays }); const list = (people) => { g = { ...g, listDays: people.map((p) => p.day) }; };
    const fillSpot = () => { spot.hidden = !g.useBirthdays; if (g.useBirthdays && !spot.firstChild) fill(spot, peopleRow({ onList: list, onChange: () => preview?.(null) })); };
    fillSpot();
    return [switchField({ label: t('Birthdays from your list'), hint: t('On the day it will say, for example, “Grandma Rose turns 80 today”.'), value: g.useBirthdays, onChange: (v) => { change({ useBirthdays: v }); fillSpot(); } }), spot];
  };
  const days = () => [
    isFeast(g) && h('p', { class: 'feld__hinweis' }, t('Today is a special day, so the picture shows the greeting for it.')),
    switchField({ label: t('Celebrate holidays'), hint: t('Christmas, New Year’s Eve, New Year’s Day and Easter. For example “{text}”.', { text: occasions()[0][1].replace(', {name}', '') }), value: g.special, onChange: (v) => change({ special: v }) }),
    fromList(),
    dateField({ label: g.name ? t('Birthday of {name}', { name: g.name }) : t('Birthday'), optional: true, value: g.birthday ? `2024-${g.birthday}` : '', hint: t('On this day the frame says happy birthday. The year does not matter.'), onChange: (v) => change({ birthday: v ? v.slice(5) : '' }) })];
  const watch = () => {
    const at = (key, from) => { look = look === key ? '' : key; preview(look ? momentOf(from, g) : null); show(); };
    const row = h('div', { class: 'gruss__zeiten', role: 'group', aria: { label: t('Preview for a time of day') } });
    const show = () => fill(row, [['', t('Now')], ...Object.entries(PARTS).map(([k, p]) => [k, p.label])].map(([k, name]) => h('button', { type: 'button', class: 'gruss__zeit', aria: { pressed: look === k }, on: { click: () => (k ? at(k, g.parts[k].from) : (look = '', preview(null), show())) } }, name)));
    show(); return h('div', { class: 'stapel' }, h('strong', null, t('See it in the picture')), row);
  };
  function draw() {
    // Ein fester Text steht zuerst: Wer einen Text antippt, will ihn meistens nur ändern.
    if (g.mode === 'fixed') choice.before(body); else choice.after(body);
    if (g.mode === 'fixed') { fill(body, fixed((v) => change({ text: v }))); return; }
    if (g.mode === 'daily') { fill(body, who(), g.only && tones(), sentences(g.only, label, () => g.daily, (v) => change({ daily: v })), days()); return; }
    const warn = h('div', { class: 'stapel', role: 'status' });
    const check = () => {
      const night = Object.entries(PARTS).filter(([k]) => lines(g.parts[k].texts).length && asleep(g.parts[k].from, quiet)).map(([, p]) => p.label); const twice = clash(g);
      fill(warn, night.length > 0 && h('p', { class: 'feld__hinweis' }, tn(night.length, '{parts} starts during quiet hours ({from} to {to}), when the picture does not change. Choose an earlier time.', '{parts} start during quiet hours ({from} to {to}), when the picture does not change. Choose earlier times.', { parts: listed(night), from: quiet.from, to: quiet.to })), twice && h('p', { class: 'feld__hinweis' }, t('{parts} start at the same time. Only one of them counts.', { parts: listed(twice.map((k) => PARTS[k].label)) })));
    };
    const part = ([key, p]) => {
      const put = (next) => { change({ parts: { ...g.parts, [key]: { ...g.parts[key], ...next } } }); check(); };
      return disclosure({ title: p.label, summary: t('from {time}', { time: g.parts[key].from }), children: h('div', { class: 'stapel' }, timeField({ label: t('Starts at'), value: g.parts[key].from, onChange: (v) => { if (v) put({ from: v }); } }), sentences(key, t('{part} sentences', { part: lang === 'en' ? p.label : p.label.toLowerCase() }), () => g.parts[key].texts, (v) => put({ texts: v })), h('p', { class: 'feld__hinweis' }, t('With no sentence here, the part before it carries on.'))) });
    };
    fill(body, preview && watch(), who(), tones(), Object.entries(PARTS).map(part), warn, days()); check();
  }
  fill(box, choice); draw();
  return box;
}

/** „Nur zu bestimmter Zeit zeigen“ für jedes Element. */
export function shownField({ value, onChange }) {
  const box = h('div', { class: 'stapel' });
  const draw = () => fill(box, switchField({ label: t('Only show at certain times'), hint: t('For example, a picture only in the morning.'), value: !!value, onChange: (on) => { value = on ? { from: '05:00', to: '11:00' } : undefined; onChange(value); draw(); } }),
    value && h('div', { class: 'gruss__uhrzeiten' }, ['from', 'to'].map((k) => timeField({ label: k === 'from' ? t('From') : t('Until'), value: value[k], onChange: (v) => { if (v) { value = { ...value, [k]: v }; onChange(value); } } }))));
  draw(); return box;
}
