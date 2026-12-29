// Energie: geschätzter Verbrauch, Verlauf, Kosten, Sparvorschläge. Gerechnet wird auf dem Rahmen
// (eink-core/energy.rs), hier wird nur gezeigt. Lädt erst beim Aufklappen.
import { fill, h } from '../core/dom.js';
import { api } from '../core/api.js';
import { MONTHS } from '../core/pickups.js';
import { lang, locale, t, tn } from '../core/sprache.js';
import { date, number } from '../core/format.js';
import { choiceField, form, numberField, textField } from '../core/fields.js';
import { button, load, notice, skeleton } from '../core/ui.js';
import { entityField } from '../pages/entity.js';

export const energy = (wh) => (wh < 1000 ? `${number(wh, wh < 10 ? 1 : 0)} Wh` : `${number(wh / 1000, wh < 10000 ? 2 : 1)} kWh`);
const cents = (n) => tn(n === number(1) ? 1 : 2, '{n} cent', '{n} cents', { n });
/** Kosten aus Wattstunden und Cent je Kilowattstunde. */
export const cost = (wh, price) => {
  const cent = (wh / 1000) * price;
  if (cent === 0) return cents('0');
  if (cent < 0.1) return t('under {n} cents', { n: number(0.1, 1) });
  if (cent < 10) return cents(number(cent, 1));
  if (cent < 100) return cents(number(cent));
  return new Intl.NumberFormat(locale, { style: 'currency', currency: 'EUR' }).format(cent / 100);
};
const watts = (w) => (w < 0.01 ? t('under {n} W', { n: number(0.01, 2) }) : `${number(w, 2)} W`);

export function periodName(key) {
  if (key.length === 10) return date(`${key}T12:00:00Z`);
  if (key.length === 7) return `${MONTHS[Number(key.slice(5)) - 1]} ${key.slice(0, 4)}`;
  return key;
}

const SPAN = { days: t('of the last 31 days'), months: t('of the last 12 months'), years: t('of recent years') };

/** Alle Tage, Monate oder Jahre bis heute; ohne Aufzeichnung steht `null` statt einer Null. */
export function columns(kind, { days, months, years, today }) {
  const known = new Map({ days, months, years }[kind].map((p) => [p.key, p]));
  const [y, m, d] = today.split('-').map(Number);
  if (kind === 'years') {
    const count = Math.min(10, Math.max(5, y - Number(years[0]?.key || y) + 1));
    return Array.from({ length: count }, (_, i) => String(y - count + 1 + i)).map((k) => ({ key: k, value: known.get(k) || null }));
  }
  const key = (i) => (kind === 'days' ? new Date(Date.UTC(y, m - 1, d - i)).toISOString().slice(0, 10) : new Date(Date.UTC(y, m - 1 - i, 1)).toISOString().slice(0, 7));
  return Array.from({ length: kind === 'days' ? 31 : 12 }, (_, i) => key(i)).reverse().map((k) => ({ key: k, value: known.get(k) || null }));
}

/** Runde Obergrenze der Achse: 1, 2 oder 5 mal Zehnerpotenz. */
export function niceMax(max) {
  if (!(max > 0)) return 1;
  const ten = 10 ** Math.floor(Math.log10(max));
  return [1, 2, 5, 10].map((f) => f * ten).find((v) => v >= max * 0.999);
}

const source = (p) => (p.measured >= 0.9 ? t('measured') : p.measured > 0.05 ? t('partly measured, partly estimated') : t('estimated'));
const dayShort = (key) => (lang === 'en' ? `${Number(key.slice(8))} ${MONTHS[Number(key.slice(5, 7)) - 1].slice(0, 3)}` : `${Number(key.slice(8))}.${Number(key.slice(5, 7))}.`);
const describe = (key, p, price) => (p
  ? t('{period}: {energy}, {cost}, {source}, ran {duration}', { period: periodName(key), energy: energy(p.wh), cost: cost(p.wh, price), source: source(p),
    duration: p.hours < 48 ? t('{n} hrs', { n: number(p.hours, p.hours < 10 ? 1 : 0) }) : t('{n} days|ran', { n: number(p.hours / 24, 0) }) })
  : t('{period}: no record', { period: periodName(key) }));

function chart(kind, report) {
  const list = columns(kind, report);
  const top = niceMax(Math.max(...list.map((c) => c.value?.wh || 0)));
  const readout = h('p', { class: 'strom__wert', role: 'status' });
  const bars = list.map((c) => {
    const bar = h('i', { class: c.value ? 'strom__balken' : 'strom__luecke' });
    if (c.value) bar.style.height = `${Math.max(1, (c.value.wh / top) * 100)}%`;
    return h('span', { class: 'strom__spalte' }, bar);
  });
  const pick = (i) => {
    bars.forEach((b, n) => b.classList.toggle('strom__spalte--gewaehlt', n === i));
    readout.textContent = describe(list[i].key, list[i].value, report.price_ct);
  };
  const last = list.findLastIndex((c) => c.value);
  pick(last < 0 ? list.length - 1 : last);
  // Die ganze Fläche zählt, sonst wären schmale Balken am Handy nicht zu treffen.
  const plot = h('div', { class: 'strom__flaeche' }, bars);
  const at = (e) => { const r = plot.getBoundingClientRect(); pick(Math.min(list.length - 1, Math.max(0, Math.floor(((e.clientX - r.left) / r.width) * list.length)))); };
  plot.addEventListener('pointermove', at);
  plot.addEventListener('pointerdown', at);
  const short = (key) => (kind === 'years' ? key : kind === 'days' ? dayShort(key) : MONTHS[Number(key.slice(5)) - 1].slice(0, 3));
  const every = kind === 'days' ? 10 : 1;
  const labels = h('div', { class: `strom__achse strom__achse--${kind}`, aria: { hidden: 'true' } }, list.map((c, i) => h('span', null, (list.length - 1 - i) % every === 0 ? short(c.key) : '')));
  const recorded = list.filter((c) => c.value);
  const label = t('Bar chart {span}: {count} with a record, {energy} in total. All values are in the table.', { span: SPAN[kind], count: recorded.length, energy: energy(recorded.reduce((n, c) => n + c.value.wh, 0)) });
  return h('div', { class: 'strom' }, readout,
    h('div', { class: 'strom__bild', role: 'img', aria: { label } },
      h('span', { class: 'strom__marke' }, energy(top)), h('span', { class: 'strom__marke strom__marke--unten' }, '0'), plot),
    labels,
    recorded.length < list.length && h('p', { class: 'feld__hinweis strom__legende' }, h('i', { class: 'strom__luecke' }), t('Dashed: no record. The frame was off or not there yet.')));
}

function table(rows, price) {
  return h('div', { class: 'strom__tabelle' }, h('table', null,
    h('thead', null, h('tr', null, [t('Period'), t('Consumption'), t('Cost'), t('Ran'), t('Source')].map((head) => h('th', { scope: 'col' }, head)))),
    h('tbody', null, rows.map((p) => h('tr', null, h('th', { scope: 'row' }, periodName(p.key)), h('td', null, energy(p.wh)), h('td', null, cost(p.wh, price)), h('td', null, t('{n} hrs', { n: number(p.hours) })), h('td', null, source(p)))))));
}

const TIPS = {
  busy: (tip) => ({ title: t('The Pi is busy all the time, {amount} % of the time on average', { amount: number(tip.amount) }), text: t('A few percent is normal. A restart often helps. If it stays like this, something that isn’t part of the frame is running on the device.'), label: t('Go to restart'), href: '#geraet/neustart' }),
  fast_wifi: () => ({ title: t('“Always quickly reachable” is on'), text: t('The Wi-Fi never dozes. With it off, this screen sometimes opens a moment later.'), label: t('Go to the switch'), href: '#geraet/wlan', most: true }),
  clock: (tip) => ({ title: t('A clock moves on about {amount} times a day', { amount: number(tip.amount) }), text: t('This hardly uses any power, but it wears the display. You set the interval on the clock on the page.'), label: t('Go to pages'), href: '#seiten' }),
  vpn: () => ({ title: t('Remote access (VPN) is on'), text: t('It keeps the connection open even when nobody uses it.'), label: t('Go to remote access'), href: '#geraet/unterwegs' }),
};

function tips(report) {
  if (!report.tips.length) return report.known && h('p', null, t('There’s nothing more to gain here: the frame already runs as sparingly as this Pi allows.'));
  return report.tips.filter((tip) => TIPS[tip.id]).map((tip) => {
    const x = TIPS[tip.id](tip);
    const wh = tip.kwh_year * 1000;
    // Nicht jeder Rahmen hat jeden Abschnitt (Neustart nur mit dem fertigen Abbild).
    const [area, section] = x.href.slice(1).split('/');
    const there = area !== 'geraet' || document.getElementById(`device-${section}`);
    return h('div', { class: 'device-tipp' }, h('p', null, h('strong', null, x.title), h('br'), x.text),
      h('p', { class: 'feld__hinweis' }, x.most ? t('Saves at most {energy} a year ({cost}).', { energy: energy(wh), cost: cost(wh, report.price_ct) }) : t('Saves about {energy} a year ({cost}).', { energy: energy(wh), cost: cost(wh, report.price_ct) })),
      there && button({ label: x.label, href: x.href, small: true }));
  });
}

const line = (name, value) => h('div', null, h('dt', null, name), h('dd', null, value));

export function energyBody({ signal, hass }) {
  const area = h('div');
  let kind = 'months';
  let open = false;
  // Ein Speichern zeichnet den Abschnitt neu. Die anderen Formulare bleiben dieselben Elemente, sonst wäre Getipptes weg.
  const forms = {};
  const reload = () => load(area, (s) => api.get('/api/device/energy', { signal: s }), { signal, placeholder: () => skeleton('zeilen', 5), render });

  function render(r) {
    const all = h('div', { class: 'stapel' });
    const content = (report) => {
      const find = (list, key) => list.find((p) => p.key === key);
      const year = report.today.slice(0, 4);
      const figures = [[t('Today'), find(report.days, report.today)], [t('This month'), find(report.months, report.today.slice(0, 7))], [t('This year'), find(report.years, year)], [t('Last year'), find(report.years, String(year - 1))]]
        .filter(([, p]) => p).map(([name, p]) => h('div', { class: 'strom__zahl' }, h('dt', null, name), h('dd', null, h('strong', null, energy(p.wh)), h('small', null, `${cost(p.wh, report.price_ct)}, ${source(p)}`))));
      const again = async (patch, text) => { const now = await api.patch('/api/device/energy', patch); delete forms[Object.keys(patch)[0]]; fill(all, content(now)); const note = notice({ kind: 'success', text }); note.tabIndex = -1; all.prepend(note); note.scrollIntoView({ block: 'nearest' }); note.focus({ preventScroll: true }); };
      return [
        !report.known && notice({ kind: 'info', title: t('There is no estimate for this device yet'), text: [report.model ? t('There are no reliable figures for “{model}”.', { model: report.model }) : t('There are no reliable figures.'), t('Measure the consumption with a power meter and enter it below, then the frame uses that.')].join(' ') }),
        report.watts !== null && h('p', { class: 'strom__haupt' }, h('strong', null, t('About {energy} a year, {cost}', { energy: energy(report.year_kwh * 1000), cost: cost(report.year_kwh * 1000, report.price_ct) })), h('span', null, [t('Projected from {watts} on average, including the power supply.', { watts: watts(report.watts) }), !report.prefs.plug && t('The frame cannot measure power itself, so this is an estimate.')].filter(Boolean).join(' '))),
        figures.length > 0 && h('dl', { class: 'strom__zahlen' }, figures),
        h('h3', null, t('History')),
        report.since ? history(report) : h('p', null, t('Recording is just starting. The first figures will be here tomorrow.')),
        report.parts && h('h3', null, t('Where the power goes (estimated)')),
        report.own_hotspot && h('p', { class: 'feld__hinweis' }, t('Estimated for use on Wi-Fi. With its own hotspot the consumption hasn’t been measured: sending all the time it is likely a bit higher, with a time window lower.')),
        report.parts && h('dl', { class: 'device-zahlen' }, line(t('Pi and Wi-Fi, even when nothing happens'), watts(report.parts.idle)), line(t('Loss in the power supply'), watts(report.parts.supply)), line(t('Computing'), watts(report.parts.cpu)), report.parts.wifi > 0 && line(t('Wi-Fi without breaks'), watts(report.parts.wifi)), line(t('Display|panel'), watts(report.parts.panel))),
        (report.known || report.tips.length > 0) && h('h3', null, t('Save power')), tips(report),
        h('h3', null, t('Electricity price and measurement')), (forms.price_ct ||= price(report, again)), (forms.measured ||= own(report, again)),
        hass && (forms.plug ||= plug(report, again)),
      ];
    };
    return fill(all, content(r));
  }

  function history(report) {
    const box = h('div', { class: 'stapel strom__verlauf' });
    const list = h('div');
    const choose = choiceField({ label: t('Period'), options: [{ value: 'days', label: t('31 days') }, { value: 'months', label: t('12 months') }, { value: 'years', label: t('Years') }], value: kind, onChange: (v) => { kind = v; draw(); } });
    let shown = false;
    const rows = () => report[kind].toReversed();
    const toggle = button({ label: t('Show as table'), small: true, onClick: () => { shown = !shown; draw(); } });
    const view = h('div');
    const draw = () => {
      fill(view, chart(kind, report));
      fill(list, shown && table(rows(), report.price_ct));
      toggle.setLabel(shown ? t('Hide table') : t('Show as table'));
      toggle.setAttribute('aria-expanded', String(shown));
    };
    draw();
    fill(box, h('p', { class: 'feld__hinweis' }, t('Recording since {since}.', { since: periodName(report.since) })), choose, view, h('div', { class: 'knopfreihe' }, toggle), list);
    return box;
  }

  const price = (report, again) => {
    const field = numberField({ label: t('Electricity price'), unit: t('cents per kWh'), min: 0, max: 200, step: 0.1, value: report.price_ct, hint: report.price_is_default ? t('Default: average for households in Germany, October 2026 (BDEW). Yours is on your electricity bill.') : t('It’s on your electricity bill.') });
    // Die Prüfung liest das Getippte: Sonst gälte bei Unsinn still der alte Wert als gespeichert.
    const check = () => {
      const typed = field.input.value.trim().replace(',', '.');
      const n = Number(typed);
      return [(!typed || Number.isNaN(n)) ? [field, t('Please enter a number.')] : (n < 0 || n > 200) && [field, t('Choose a number from {min} to {max}.', { min: 0, max: 200 })]];
    };
    return form({ fields: [field], submit: t('Save electricity price'), busy: t('Saving'), check, onSubmit: () => again({ price_ct: field.value }, t('Electricity price saved.')) });
  };

  const own = (report, again) => {
    const m = report.prefs.measured;
    const w = textField({ label: t('Your own measurement, in watts'), inputmode: 'decimal', width: 'kurz', value: m ? (lang === 'en' ? String(m.watts) : String(m.watts).replace('.', ',')) : '', hint: t('Average over at least one day of normal use. From then on the whole history uses your figure.') });
    const where = choiceField({ label: t('Where did you measure?'), layout: 'liste', options: [{ value: 'plug', label: t('At the wall socket'), text: t('Including the power supply, for example with a plug-in meter') }, { value: 'usb', label: t('At the USB cable'), text: t('Without the power supply, whose loss is added as an estimate') }], value: m && !m.at_plug ? 'usb' : 'plug' });
    const value = () => Number(w.value.trim().replace(',', '.'));
    return h('div', { class: 'stapel' },
      form({ fields: [w, where], submit: t('Use measurement'), busy: t('Applying'), check: () => [!(value() >= 0.05 && value() <= 30) && [w, t('Please enter a value between 0.05 and 30 watts.')]], onSubmit: () => again({ measured: { watts: value(), at_plug: where.value === 'plug' } }, t('The history now uses your measurement.')) }),
      m && button({ label: t('Remove measurement'), small: true, busy: t('Removing'), onClick: () => again({ measured: null }, t('The estimate applies again.')) }));
  };

  const plug = (report, again) => {
    let entity = report.prefs.plug || '';
    return h('div', { class: 'stapel' },
      h('p', null, t('Is the frame plugged into a metering smart plug that Home Assistant knows? Then the history shows measured values from now on, power supply included. Only the frame may be on that plug.')),
      entityField({ value: entity, mode: 'energy', signal, onChange: (v) => { entity = v.trim(); } }),
      button({ label: t('Save smart plug'), busy: t('Saving'), onClick: () => again({ plug: entity }, entity ? t('Saved. The frame reads the meter every six hours; the first figures arrive after the second reading.') : t('Smart plug removed.')) }));
  };

  // Der Rahmen soll dafür nicht rechnen, solange es niemand sehen will.
  queueMicrotask(() => {
    const fold = area.closest('details');
    const start = () => { if (!open && (!fold || fold.open)) { open = true; reload(); } };
    fold?.addEventListener('toggle', start);
    start();
  });
  return area;
}
