// Formularfelder. Jedes Feld ist ein Element mit
//   .value            lesen und setzen (Setzen löst onChange nicht aus)
//   .setError(text)   Meldung am Feld, null entfernt sie
//   .input            das eigentliche Eingabeelement
// Gemeinsame Angaben: label (Pflicht), hint, optional, value, onChange(wert).
import { h, fill, icon, uid } from './dom.js';
import { WEEKDAYS } from './format.js';
import { button } from './ui.js';
import { lang, t } from './sprache.js';

function shell({ label, hint, optional, group = false }, id, control) {
  const hintId = uid('hinweis');
  const errorId = uid('fehler');
  const error = h('p', { class: 'feld__fehler', id: errorId, hidden: true });
  const name = [label, optional && h('span', { class: 'feld__optional' }, ' (optional)')];
  const note = hint && h('p', { class: 'feld__hinweis', id: hintId }, hint);
  const el = group
    ? h('fieldset', { class: 'feld' }, h('legend', { class: 'feld__name' }, name), note, control, error)
    : h('div', { class: 'feld' }, h('label', { class: 'feld__name', for: id }, name), note, control, error);
  const target = group ? el : control.matches('input,select,textarea') ? control : control.querySelector('input,select,textarea');
  const describe = (hasError) => {
    const ids = [hint && hintId, hasError && errorId].filter(Boolean).join(' ');
    if (ids) target.setAttribute('aria-describedby', ids); else target.removeAttribute('aria-describedby');
  };
  describe(false);
  el.setError = (text) => {
    fill(error, text && [icon('circle-alert', { size: 18 }), h('span', null, text)]);
    error.hidden = !text;
    el.classList.toggle('feld--fehler', !!text);
    if (!group) { if (text) target.setAttribute('aria-invalid', 'true'); else target.removeAttribute('aria-invalid'); }
    describe(!!text);
  };
  el.input = target;
  return el;
}
const accessor = (el, get, set) => Object.defineProperty(el, 'value', { get, set, configurable: true });
const symbolButton = (symbol, label, onClick) => h('button', { class: 'knopf knopf--plain knopf--symbol', type: 'button', aria: { label }, on: { click: onClick } }, icon(symbol, { size: 20 }));

function simple(tag, attrs, options) {
  const id = uid('feld');
  const input = h(tag, { id, class: 'eingabe', ...attrs, on: { input: () => { el.setError(null); options.onChange?.(input.value); } } });
  const el = shell(options, id, input);
  accessor(el, () => input.value, (v) => { input.value = v ?? ''; });
  el.value = options.value;
  return el;
}

/** type: text | email | url | search | tel; width: 'kurz' | 'mittel' passt die Breite an die erwartete Länge an. */
export const textField = ({ type = 'text', autocomplete = 'off', inputmode, maxlength, width, spellcheck, ...o }) => simple('input', { type, autocomplete, inputmode, maxlength: maxlength && String(maxlength), spellcheck, data: width ? { breite: width } : undefined }, o);
export const textArea = ({ rows = 3, ...o }) => simple('textarea', { rows }, o);
/** value: "2026-12-24"; min und max im selben Format */
export const dateField = ({ min, max, ...o }) => simple('input', { type: 'date', min, max, data: { breite: 'mittel' } }, o);
/** value: "07:30" */
export const timeField = (o) => simple('input', { type: 'time', data: { breite: 'kurz' } }, o);

export function passwordField({ autocomplete = 'current-password', ...o }) {
  const id = uid('feld');
  const input = h('input', { id, class: 'eingabe', type: 'password', autocomplete, on: { input: () => { el.setError(null); o.onChange?.(input.value); } } });
  const toggle = h('button', { class: 'knopf knopf--plain', type: 'button', aria: { controls: id }, on: { click: () => {
    const show = input.type === 'password';
    input.type = show ? 'text' : 'password';
    toggle.textContent = show ? t('Hide') : t('Show');
  } } }, t('Show'));
  const el = shell(o, id, h('div', { class: 'eingabe-reihe' }, input, toggle));
  accessor(el, () => input.value, (v) => { input.value = v ?? ''; });
  return el;
}

/** Eins aus 5 bis 15. options: [{ value, label }] oder [{ label: 'Gruppe', options: […] }] */
export function selectField({ options, ...o }) {
  const id = uid('feld');
  const make = (x) => (x.options ? h('optgroup', { label: x.label }, x.options.map(make)) : h('option', { value: x.value }, x.label));
  const input = h('select', { id, class: 'eingabe', on: { change: () => { el.setError(null); o.onChange?.(input.value); } } }, options.map(make));
  const el = shell(o, id, h('div', { class: 'auswahl' }, input, icon('chevron-down', { size: 20 })));
  accessor(el, () => input.value, (v) => { if (v !== undefined && v !== null) input.value = v; });
  el.value = o.value;
  return el;
}

/** Eins aus 2 bis 4, alles sichtbar. options: [{ value, label, text, icon }]; layout: 'reihe' | 'liste' */
export function choiceField({ options, layout = 'reihe', ...o }) {
  const name = uid('wahl');
  const inputs = options.map((x) => h('input', { type: 'radio', name, value: x.value, on: { change: () => { el.setError(null); o.onChange?.(x.value); } } }));
  const list = h('div', { class: `wahl wahl--${layout}` }, options.map((x, i) => h('label', { class: 'wahl__punkt' }, inputs[i], x.icon && icon(x.icon, { size: 20 }), h('span', null, x.label, x.text && h('small', null, x.text)))));
  const el = shell({ ...o, group: true }, null, list);
  accessor(el, () => inputs.find((i) => i.checked)?.value ?? null, (v) => { for (const i of inputs) i.checked = i.value === v; });
  el.value = o.value;
  el.input = inputs[0];
  return el;
}

function toggle(kind, { label, hint, value, onChange }) {
  const id = uid('feld');
  const hintId = uid('hinweis');
  const input = h('input', { id, type: 'checkbox', role: kind === 'schalter' ? 'switch' : undefined, class: kind, aria: { describedby: hint ? hintId : undefined }, on: { change: () => { el.setError(null); onChange?.(input.checked); } } });
  const error = h('p', { class: 'feld__fehler', hidden: true, role: 'alert' });
  const el = h('div', { class: `umschalter umschalter--${kind}` }, h('label', { for: id }, h('span', null, label), input), hint && h('p', { class: 'feld__hinweis', id: hintId }, hint), error);
  el.setError = (text) => { error.hidden = !text; error.textContent = text || ''; };
  accessor(el, () => input.checked, (v) => { input.checked = !!v; });
  el.value = value;
  el.input = input;
  return el;
}
/** An oder aus. value: boolean */
export const switchField = (o) => toggle('schalter', o);
/** Zustimmung oder Auswahl mehrerer Dinge. value: boolean */
export const checkField = (o) => toggle('haken', o);

/** Kleine Zahl nahe am Üblichen, mit Minus und Plus, auch tippbar. */
export function numberField({ min = 0, max = 99, step = 1, unit, ...o }) {
  const id = uid('feld');
  let value = o.value ?? min;
  const set = (n, tell) => {
    value = Number(Math.min(max, Math.max(min, Math.round(n / step) * step)).toFixed(4));
    input.value = lang === 'de' ? String(value).replace('.', ',') : String(value);
    el.setError(null);
    if (tell) o.onChange?.(value);
  };
  const take = () => {
    const n = Number(input.value.replace(',', '.'));
    if (!input.value.trim() || Number.isNaN(n)) el.setError(t('Please enter a number.'));
    else if (n < min || n > max) el.setError(t('Choose a number from {min} to {max}.', { min, max }));
    else set(n, true);
  };
  // Am iPhone verlässt ein Tippen auf einen Knopf das Feld nicht, „change“ käme erst danach. Darum gilt die Zahl schon beim Antippen.
  let typed = false;
  let early = false; // schon übernommen, das folgende „change“ sagt nichts Neues
  const outside = (e) => {
    if (e.target === input) return;
    removeEventListener('pointerdown', outside, true);
    if (typed && input.isConnected) { typed = false; early = true; take(); }
  };
  const input = h('input', { id, class: 'eingabe', type: 'text', inputmode: step % 1 ? 'decimal' : 'numeric', autocomplete: 'off', on: {
    input: () => { typed = true; early = false; addEventListener('pointerdown', outside, true); },
    change: () => { if (early) { early = false; return; } typed = false; removeEventListener('pointerdown', outside, true); take(); },
    keydown: (e) => { const d = { ArrowUp: step, ArrowDown: -step }[e.key]; if (d) { e.preventDefault(); set(value + d, true); } },
  } });
  const el = shell(o, id, h('div', { class: 'zaehler' }, symbolButton('minus', t('{label}: less', { label: o.label }), () => set(value - step, true)), input, symbolButton('plus', t('{label}: more', { label: o.label }), () => set(value + step, true)), unit && h('span', { class: 'zaehler__einheit' }, unit)));
  accessor(el, () => value, (v) => set(v ?? min));
  set(value);
  return el;
}

/**
 * Regler für ungefähre Werte mit sofort sichtbarer Wirkung. ends: ['Dunkler', 'Heller'].
 * onInput läuft beim Ziehen, onChange nach dem Loslassen. reset: Wert für "Zurücksetzen". format(zahl) -> Text
 */
export function sliderField({ min = -100, max = 100, step = 1, ends, reset, format = String, onInput, ...o }) {
  const id = uid('feld');
  const out = h('output', { for: id, class: 'regler__wert' });
  const input = h('input', { id, type: 'range', class: 'regler', min: String(min), max: String(max), step: String(step), on: { input: () => { show(); onInput?.(el.value); }, change: () => o.onChange?.(el.value) } });
  const change = (v) => { el.value = v; onInput?.(el.value); o.onChange?.(el.value); };
  const nudge = Math.max(step, Math.round((max - min) / 20 / step) * step);
  const back = reset !== undefined && h('button', { class: 'knopf knopf--quiet knopf--klein', type: 'button', aria: { label: t('Reset {label}', { label: o.label }) }, on: { click: () => { change(reset); input.focus(); } } }, t('Reset'));
  const show = () => {
    out.textContent = format(el.value);
    input.setAttribute('aria-valuetext', format(el.value));
    input.style.setProperty('--anteil', String((el.value - min) / (max - min)));
    if (back) back.classList.toggle('unsichtbar', el.value === reset);
  };
  const el = shell(o, id, h('div', { class: 'regler-block' },
    h('div', { class: 'regler-reihe' }, symbolButton('minus', t('{label}: less', { label: o.label }), () => change(el.value - nudge)), input, symbolButton('plus', t('{label}: more', { label: o.label }), () => change(el.value + nudge))),
    h('div', { class: 'regler-fuss' }, ends && h('span', { aria: { hidden: 'true' } }, ends[0]), h('span', { class: 'regler-mitte' }, out, back), ends && h('span', { aria: { hidden: 'true' } }, ends[1]))));
  accessor(el, () => Number(input.value), (v) => { input.value = String(v ?? 0); show(); });
  el.value = o.value ?? 0;
  return el;
}

/** Wochentage. value: ["mo","tu",…] wie im Plan; leer heißt jeden Tag. Vor dem Speichern isValid() prüfen. */
export function weekdayField({ label = t('On these days'), value = [], onChange, ...o }) {
  const boxes = WEEKDAYS.map(([id]) => h('input', { type: 'checkbox', value: id, on: { change: () => emit() } }));
  const read = () => boxes.filter((b) => b.checked).map((b) => b.value);
  const emit = () => { el.setError(null); mark(); onChange?.(el.value); };
  const quick = [[t('Every day'), '0123456'], [t('Mon to Fri'), '01234'], [t('Weekend'), '56']].map(([text, days]) => h('button', { class: 'knopf knopf--plain knopf--klein', type: 'button', data: { tage: days }, on: { click: () => { boxes.forEach((b, i) => { b.checked = days.includes(i); }); emit(); } } }, text));
  const mark = () => { const now = boxes.map((b, i) => (b.checked ? i : '')).join(''); for (const q of quick) q.setAttribute('aria-pressed', String(q.dataset.tage === now)); };
  const el = shell({ label, ...o, group: true }, null, h('div', { class: 'stapel' },
    h('div', { class: 'tage' }, WEEKDAYS.map(([, short, long], i) => h('label', { class: 'tage__tag' }, boxes[i], h('span', { aria: { hidden: 'true' } }, short), h('span', { class: 'nur-vorlesen' }, long)))),
    h('div', { class: 'tage__schnell' }, quick)));
  // Kein Tag angekreuzt hieße für Menschen "nie", im Plan aber "immer". Darum isValid().
  el.isValid = () => read().length > 0;
  el.problem = () => (el.isValid() ? null : t('Choose at least one day.'));
  accessor(el, () => { const days = read(); return days.length === 7 ? [] : days; }, (v) => { boxes.forEach((b) => { b.checked = !v?.length || v.includes(b.value); }); mark(); });
  el.value = value;
  el.input = boxes[0];
  return el;
}

/** Zeitraum am Tag. value: { from: "06:00", to: "09:00" } oder null für den ganzen Tag. */
export function timeRangeField({ label = t('Time'), value = null, onChange, allDay = true, ...o }) {
  const from = timeField({ label: t('From|time'), onChange: () => emit() });
  const to = timeField({ label: t('To|time'), onChange: () => emit() });
  const whole = allDay && switchField({ label: t('All day'), onChange: () => { show(); if (!whole.value) from.input.focus(); emit(); } });
  const note = h('p', { class: 'feld__hinweis', role: 'status' });
  const times = h('div', { class: 'feld-paar' }, from, to);
  const show = () => {
    times.hidden = !!whole && whole.value;
    note.textContent = !times.hidden && from.value && to.value && to.value < from.value ? t('Runs past midnight into the next day.') : '';
    note.hidden = !note.textContent;
  };
  // Auch Unfertiges melden, sonst verfällt es beim Verlassen ohne Rückfrage. Vor dem Speichern problem() prüfen.
  const emit = () => { el.setError(null); show(); onChange?.(el.value); };
  const el = shell({ label, ...o, group: true }, null, h('div', { class: 'stapel' }, whole, times, note));
  el.isValid = () => (!!whole && whole.value) || (!!from.value && !!to.value && from.value !== to.value);
  el.problem = () => (el.isValid() ? null : from.value && from.value === to.value ? t('Start and end are the same. Choose two different times.') : t('Please enter start and end.'));
  accessor(el, () => (whole && whole.value ? null : { from: from.value, to: to.value }), (v) => { if (whole) whole.value = !v; from.value = v?.from ?? '08:00'; to.value = v?.to ?? '20:00'; show(); });
  el.value = value;
  el.input = whole ? whole.input : from.input;
  return el;
}

/** Datei wählen oder hierher ziehen. onFiles(Datei[]) */
export function filePicker({ label, hint, accept, multiple = false, onFiles, icon: symbol = 'image-plus', kind = 'main' }) {
  const input = h('input', { type: 'file', hidden: true, accept, multiple, on: { change: () => { const files = [...input.files]; input.value = ''; if (files.length) onFiles(files); } } });
  const el = h('div', { class: 'ablegen' }, h('button', { class: `knopf knopf--${kind}`, type: 'button', on: { click: () => input.click() } }, icon(symbol, { size: 20 }), label), hint && h('p', { class: 'feld__hinweis' }, hint), input);
  let depth = 0;
  const mark = (on) => el.classList.toggle('ablegen--ziel', on);
  el.addEventListener('dragenter', (e) => { e.preventDefault(); depth++; mark(true); });
  el.addEventListener('dragover', (e) => e.preventDefault());
  el.addEventListener('dragleave', () => { if (--depth <= 0) { depth = 0; mark(false); } });
  el.addEventListener('drop', (e) => { e.preventDefault(); depth = 0; mark(false); const files = [...e.dataTransfer.files]; if (files.length) onFiles(multiple ? files : files.slice(0, 1)); });
  el.input = input;
  return el;
}

/**
 * Formular mit Prüfung beim Absenden. Der Knopf ist nie grau; ein Klick zeigt, was fehlt.
 *   form({ fields: [name], submit: 'Album anlegen', busy: 'Wird angelegt',
 *          check: () => [!name.value.trim() && [name, 'Gib dem Album einen Namen.']],
 *          onSubmit: async () => … })
 */
export function form({ fields, submit, busy, check, onSubmit, footer }) {
  const go = button({ label: submit, kind: 'main', busy, type: 'submit', onClick: (event) => {
    event.preventDefault();
    for (const f of fields) f.setError?.(null);
    const wrong = (check?.() || []).filter(Boolean);
    for (const [field, text] of wrong) field.setError(text);
    if (wrong.length) { wrong[0][0].input.focus(); return undefined; }
    return onSubmit();
  } });
  return h('form', { class: 'formular', novalidate: true, on: { submit: (e) => e.preventDefault() } }, fields, h('div', { class: 'formular__fuss' }, go, footer));
}
