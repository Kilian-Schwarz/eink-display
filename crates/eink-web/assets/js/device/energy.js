// Energie: geschätzter Verbrauch, Verlauf, Kosten, Sparvorschläge. Gerechnet wird auf dem Rahmen
// (eink-core/energy.rs), hier wird nur gezeigt. Lädt erst beim Aufklappen.
import { fill, h } from '../core/dom.js';
import { api } from '../core/api.js';
import { date, number } from '../core/format.js';
import { choiceField, form, numberField, textField } from '../core/fields.js';
import { button, load, notice, skeleton } from '../core/ui.js';
import { entityField } from '../pages/entity.js';

const MONTHS = ['Januar', 'Februar', 'März', 'April', 'Mai', 'Juni', 'Juli', 'August', 'September', 'Oktober', 'November', 'Dezember'];

export const energy = (wh) => (wh < 1000 ? `${number(wh, wh < 10 ? 1 : 0)} Wh` : `${number(wh / 1000, wh < 10000 ? 2 : 1)} kWh`);
/** Kosten aus Wattstunden und Cent je Kilowattstunde. */
export const cost = (wh, price) => {
  const cent = (wh / 1000) * price;
  if (cent === 0) return '0 Cent';
  if (cent < 0.1) return 'unter 0,1 Cent';
  if (cent < 10) return `${number(cent, 1)} Cent`;
  if (cent < 100) return `${number(cent)} Cent`;
  return new Intl.NumberFormat('de-DE', { style: 'currency', currency: 'EUR' }).format(cent / 100);
};
const watts = (w) => (w < 0.01 ? 'unter 0,01 W' : `${number(w, 2)} W`);

export function periodName(key) {
  if (key.length === 10) return date(`${key}T12:00:00Z`);
  if (key.length === 7) return `${MONTHS[Number(key.slice(5)) - 1]} ${key.slice(0, 4)}`;
  return key;
}

const SPAN = { days: 'der letzten 31 Tage', months: 'der letzten 12 Monate', years: 'der letzten Jahre' };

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

const source = (p) => (p.measured >= 0.9 ? 'gemessen' : p.measured > 0.05 ? 'teils gemessen, teils geschätzt' : 'geschätzt');
const describe = (key, p, price) => (p
  ? `${periodName(key)}: ${energy(p.wh)}, ${cost(p.wh, price)}, ${source(p)}, lief ${p.hours < 48 ? `${number(p.hours, p.hours < 10 ? 1 : 0)} Std.` : `${number(p.hours / 24, 0)} Tage`}`
  : `${periodName(key)}: keine Aufzeichnung`);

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
  const short = (key) => (kind === 'years' ? key : kind === 'days' ? `${Number(key.slice(8))}.${Number(key.slice(5, 7))}.` : MONTHS[Number(key.slice(5)) - 1].slice(0, 3));
  const every = kind === 'days' ? 10 : 1;
  const labels = h('div', { class: `strom__achse strom__achse--${kind}`, aria: { hidden: 'true' } }, list.map((c, i) => h('span', null, (list.length - 1 - i) % every === 0 ? short(c.key) : '')));
  const recorded = list.filter((c) => c.value);
  const label = `Balkenbild ${SPAN[kind]}: ${recorded.length} mit Aufzeichnung, zusammen ${energy(recorded.reduce((n, c) => n + c.value.wh, 0))}. Alle Werte stehen in der Tabelle.`;
  return h('div', { class: 'strom' }, readout,
    h('div', { class: 'strom__bild', role: 'img', aria: { label } },
      h('span', { class: 'strom__marke' }, energy(top)), h('span', { class: 'strom__marke strom__marke--unten' }, '0'), plot),
    labels,
    recorded.length < list.length && h('p', { class: 'feld__hinweis strom__legende' }, h('i', { class: 'strom__luecke' }), 'Gestrichelt: keine Aufzeichnung. Der Rahmen war aus oder noch nicht da.'));
}

function table(rows, price) {
  return h('div', { class: 'strom__tabelle' }, h('table', null,
    h('thead', null, h('tr', null, ['Zeitraum', 'Verbrauch', 'Kosten', 'Lief', 'Herkunft'].map((t) => h('th', { scope: 'col' }, t)))),
    h('tbody', null, rows.map((p) => h('tr', null, h('th', { scope: 'row' }, periodName(p.key)), h('td', null, energy(p.wh)), h('td', null, cost(p.wh, price)), h('td', null, `${number(p.hours)} Std.`), h('td', null, source(p)))))));
}

const TIPS = {
  busy: (t) => ({ title: `Der Pi rechnet dauernd, im Mittel ${number(t.amount)} % der Zeit`, text: 'Üblich sind wenige Prozent. Ein Neustart hilft oft. Bleibt es so, läuft auf dem Gerät etwas, das nicht zum Rahmen gehört.', label: 'Zum Neustart', href: '#geraet/neustart' }),
  fast_wifi: () => ({ title: '„Immer schnell erreichbar“ ist an', text: 'Das WLAN döst nie. Ausgeschaltet öffnet sich diese Oberfläche manchmal einen Moment später.', label: 'Zum Schalter', href: '#geraet/wlan', most: true }),
  clock: (t) => ({ title: `Eine Uhr stellt sich etwa ${number(t.amount)}-mal am Tag weiter`, text: 'Das kostet kaum Strom, nutzt aber das Display ab. Den Takt stellst du an der Uhr auf der Seite ein.', label: 'Zu den Seiten', href: '#seiten' }),
  vpn: () => ({ title: 'Der Fernzugriff (VPN) ist an', text: 'Er hält die Verbindung auch dann offen, wenn sie niemand nutzt.', label: 'Zum Fernzugriff', href: '#geraet/unterwegs' }),
};

function tips(report) {
  if (!report.tips.length) return report.known && h('p', null, 'Hier ist nichts mehr zu holen: Der Rahmen läuft schon so sparsam, wie es dieser Pi zulässt.');
  return report.tips.filter((t) => TIPS[t.id]).map((t) => {
    const x = TIPS[t.id](t);
    const wh = t.kwh_year * 1000;
    // Nicht jeder Rahmen hat jeden Abschnitt (Neustart nur mit dem fertigen Abbild).
    const [area, section] = x.href.slice(1).split('/');
    const there = area !== 'geraet' || document.getElementById(`device-${section}`);
    return h('div', { class: 'device-tipp' }, h('p', null, h('strong', null, x.title), h('br'), x.text),
      h('p', { class: 'feld__hinweis' }, `Spart ${x.most ? 'höchstens' : 'etwa'} ${energy(wh)} im Jahr (${cost(wh, report.price_ct)}).`),
      there && button({ label: x.label, href: x.href, small: true }));
  });
}

const line = (name, value) => h('div', null, h('dt', null, name), h('dd', null, value));

export function energyBody({ signal, hass }) {
  const area = h('div');
  let kind = 'months';
  let open = false;
  const reload = () => load(area, (s) => api.get('/api/device/energy', { signal: s }), { signal, placeholder: () => skeleton('zeilen', 5), render });

  function render(r) {
    const all = h('div', { class: 'stapel' });
    const content = (report) => {
      const find = (list, key) => list.find((p) => p.key === key);
      const year = report.today.slice(0, 4);
      const figures = [['Heute', find(report.days, report.today)], ['Dieser Monat', find(report.months, report.today.slice(0, 7))], ['Dieses Jahr', find(report.years, year)], ['Letztes Jahr', find(report.years, String(year - 1))]]
        .filter(([, p]) => p).map(([name, p]) => h('div', { class: 'strom__zahl' }, h('dt', null, name), h('dd', null, h('strong', null, energy(p.wh)), h('small', null, `${cost(p.wh, report.price_ct)}, ${source(p)}`))));
      const again = async (patch, text) => { const now = await api.patch('/api/device/energy', patch); fill(all, content(now)); const note = notice({ kind: 'success', text }); note.tabIndex = -1; all.prepend(note); note.scrollIntoView({ block: 'nearest' }); note.focus({ preventScroll: true }); };
      return [
        !report.known && notice({ kind: 'info', title: 'Für dieses Gerät gibt es noch keine Schätzung', text: `Belegte Werte fehlen${report.model ? ` für „${report.model}“` : ''}. Miss den Verbrauch mit einem Messgerät und trage ihn unten ein, dann rechnet der Rahmen damit.` }),
        report.watts !== null && h('p', { class: 'strom__haupt' }, h('strong', null, `Etwa ${energy(report.year_kwh * 1000)} im Jahr, ${cost(report.year_kwh * 1000, report.price_ct)}`), h('span', null, `Hochgerechnet aus ${watts(report.watts)} im Mittel, mit Netzteil.${report.prefs.plug ? '' : ' Der Rahmen kann Strom nicht selbst messen, das ist eine Schätzung.'}`)),
        figures.length > 0 && h('dl', { class: 'strom__zahlen' }, figures),
        h('h3', null, 'Verlauf'),
        report.since ? history(report) : h('p', null, 'Die Aufzeichnung beginnt gerade. Morgen stehen hier die ersten Werte.'),
        report.parts && h('h3', null, 'Wofür der Strom draufgeht (geschätzt)'),
        report.own_hotspot && h('p', { class: 'feld__hinweis' }, 'Geschätzt für den Betrieb im WLAN. Mit eigenem Hotspot ist der Verbrauch nicht gemessen: Dauernd sendend dürfte er etwas höher liegen, mit Zeitfenster niedriger.'),
        report.parts && h('dl', { class: 'device-zahlen' }, line('Pi und WLAN, auch wenn nichts passiert', watts(report.parts.idle)), line('Verlust im Netzteil', watts(report.parts.supply)), line('Rechnen', watts(report.parts.cpu)), report.parts.wifi > 0 && line('WLAN ohne Pause', watts(report.parts.wifi)), line('Display', watts(report.parts.panel))),
        (report.known || report.tips.length > 0) && h('h3', null, 'Sparen'), tips(report),
        h('h3', null, 'Strompreis und Messwert'), price(report, again), own(report, again),
        hass && plug(report, again),
      ];
    };
    return fill(all, content(r));
  }

  function history(report) {
    const box = h('div', { class: 'stapel strom__verlauf' });
    const list = h('div');
    const choose = choiceField({ label: 'Zeitraum', options: [{ value: 'days', label: '31 Tage' }, { value: 'months', label: '12 Monate' }, { value: 'years', label: 'Jahre' }], value: kind, onChange: (v) => { kind = v; draw(); } });
    let shown = false;
    const rows = () => report[kind].toReversed();
    const toggle = button({ label: 'Als Tabelle zeigen', small: true, onClick: () => { shown = !shown; draw(); } });
    const view = h('div');
    const draw = () => {
      fill(view, chart(kind, report));
      fill(list, shown && table(rows(), report.price_ct));
      toggle.setLabel(shown ? 'Tabelle ausblenden' : 'Als Tabelle zeigen');
      toggle.setAttribute('aria-expanded', String(shown));
    };
    draw();
    fill(box, h('p', { class: 'feld__hinweis' }, `Aufzeichnung seit ${periodName(report.since)}.`), choose, view, h('div', { class: 'knopfreihe' }, toggle), list);
    return box;
  }

  const price = (report, again) => {
    const field = numberField({ label: 'Strompreis', unit: 'Cent je kWh', min: 0, max: 200, step: 0.1, value: report.price_ct, hint: report.price_is_default ? 'Vorgabe: Durchschnitt für Haushalte in Deutschland, Oktober 2026 (BDEW). Deiner steht auf der Stromrechnung.' : 'Steht auf der Stromrechnung.' });
    return form({ fields: [field], submit: 'Strompreis speichern', busy: 'Wird gespeichert', check: () => [], onSubmit: () => again({ price_ct: field.value }, 'Strompreis gespeichert.') });
  };

  const own = (report, again) => {
    const m = report.prefs.measured;
    const w = textField({ label: 'Selbst gemessen, in Watt', inputmode: 'decimal', width: 'kurz', value: m ? String(m.watts).replace('.', ',') : '', hint: 'Mittelwert über mindestens einen Tag im normalen Betrieb. Danach rechnet der ganze Verlauf mit deinem Wert.' });
    const where = choiceField({ label: 'Wo gemessen?', layout: 'liste', options: [{ value: 'plug', label: 'An der Steckdose', text: 'Mit Netzteil, etwa mit einem Zwischenstecker' }, { value: 'usb', label: 'Am USB-Kabel', text: 'Ohne Netzteil, dessen Verlust kommt geschätzt dazu' }], value: m && !m.at_plug ? 'usb' : 'plug' });
    const value = () => Number(w.value.trim().replace(',', '.'));
    return h('div', { class: 'stapel' },
      form({ fields: [w, where], submit: 'Messwert übernehmen', busy: 'Wird übernommen', check: () => [!(value() >= 0.05 && value() <= 30) && [w, 'Bitte gib einen Wert zwischen 0,05 und 30 Watt ein.']], onSubmit: () => again({ measured: { watts: value(), at_plug: where.value === 'plug' } }, 'Der Verlauf rechnet jetzt mit deinem Messwert.') }),
      m && button({ label: 'Messwert entfernen', small: true, busy: 'Wird entfernt', onClick: () => again({ measured: null }, 'Es gilt wieder die Schätzung.') }));
  };

  const plug = (report, again) => {
    let entity = report.prefs.plug || '';
    return h('div', { class: 'stapel' },
      h('p', null, 'Steckt der Rahmen in einer messenden Steckdose, die Home Assistant kennt? Dann zeigt der Verlauf ab jetzt gemessene Werte, Netzteil inbegriffen. An der Steckdose darf nur der Rahmen hängen.'),
      entityField({ value: entity, mode: 'energy', signal, onChange: (v) => { entity = v.trim(); } }),
      button({ label: 'Steckdose speichern', busy: 'Wird gespeichert', onClick: () => again({ plug: entity }, entity ? 'Gespeichert. Der Rahmen liest den Zähler alle sechs Stunden ab, die ersten Werte kommen nach dem zweiten Mal.' : 'Steckdose entfernt.') }));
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
