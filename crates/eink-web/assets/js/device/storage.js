// Speicher: was die Karte belegt und was Platz schafft. Gelöscht wird nur auf Wunsch.
import { can } from '../core/basis.js';
import { fill, h } from '../core/dom.js';
import { api } from '../core/api.js';
import { bytes, date, plural } from '../core/format.js';
import { checkField } from '../core/fields.js';
import { button, load, notice, openDialog, skeleton } from '../core/ui.js';

const PARTS = [['photos', 'Fotos'], ['trash', 'Papierkorb'], ['versions', 'Frühere Fassungen'], ['cache', 'Zwischenspeicher'], ['safety', 'Sicherheitskopien'], ['other', 'Seiten, Schriften, Einstellungen']];
const LEVELS = {
  low: { kind: 'info', title: 'Der Platz wird langsam weniger', text: 'Noch ist genug da. Unten steht, was Platz schafft.' },
  tight: { kind: 'warning', title: 'Der Platz wird knapp', text: 'Der Rahmen leert jetzt von selbst seinen Zwischenspeicher. Fotos und Fassungen rührt er nicht an.' },
  full: { kind: 'error', title: 'Die Speicherkarte ist fast voll', text: 'Neue Fotos gehen erst wieder, wenn Platz ist. Seiten und Einstellungen kannst du weiter speichern.' },
};
const EVENTS = { start: 'Gestartet', update: 'Neue Version', panel_full: 'Bildwechsel', panel_partial: 'Uhr weitergestellt', photo_added: 'Fotos dazugekommen', optimized: 'Fotos kleiner gemacht', storage_low: 'Platz war knapp', panel_failed: 'Display hat nicht geantwortet', line_lost: 'Verbindung zum Server abgerissen' };

const numbers = (rows) => h('dl', { class: 'device-zahlen' }, rows.map(([k, v]) => h('div', null, h('dt', null, k), h('dd', null, v))));

/** Ergebnis des Laufs in Zahlen: { small, saved, differs } */
export function tally(items) {
  const small = items.filter((i) => i.result === 'smaller');
  return { small: small.length, saved: small.reduce((n, i) => n + i.before - i.after, 0), differs: items.filter((i) => i.result === 'differs').length };
}

/** Tagesprotokoll zu Zeilen, neueste zuerst. Fehler und Warnungen aller Programmteile zusammen. */
export function diaryRows({ periods }) {
  return Object.entries(periods).sort(([a], [b]) => (a < b ? 1 : -1)).map(([period, events]) => {
    const parts = Object.keys(EVENTS).filter((k) => events[k]).map((k) => (events[k].note ? `${EVENTS[k]} (${events[k].note})` : `${EVENTS[k]}: ${events[k].n}`));
    const count = (word) => Object.entries(events).filter(([k]) => k.startsWith(word)).reduce((n, [, e]) => n + e.n, 0);
    if (count('error_')) parts.push(plural(count('error_'), 'Fehler', 'Fehler'));
    if (count('warn_')) parts.push(plural(count('warn_'), 'Warnung', 'Warnungen'));
    const label = period.length === 10 ? date(`${period}T12:00:00Z`) : period.length === 7 ? `${period.slice(5)}.${period.slice(0, 4)}` : period;
    return [label, parts.join(', ')];
  }).filter(([, text]) => text);
}

export function storageBody({ signal }) {
  const area = h('div');
  let timer;
  signal.addEventListener('abort', () => clearTimeout(timer));
  const reload = () => load(area, (s) => api.get('/api/device/storage', { signal: s }), { signal, placeholder: () => skeleton('zeilen', 5), render });
  const act = (label, busy, run) => button({ label, busy, small: true, onClick: async () => { await run(); await reload(); } });

  function photos(state) {
    if (!state) return null;
    const box = h('div', { class: 'stapel', role: 'status' });
    const start = async (body) => { await api.post('/api/device/storage/optimize', body); await reload(); };
    const t = tally(state.items);
    if (state.running) {
      fill(box, h('p', null, `${state.apply ? 'Fotos werden kleiner gemacht' : 'Fotos werden geprüft'}: ${state.items.length} von ${state.total}. Du kannst die Seite verlassen.`),
        act('Anhalten', 'Wird angehalten', () => api.delete('/api/device/storage/optimize')));
      clearTimeout(timer);
      timer = setTimeout(async () => {
        let now;
        try { now = (await api.get('/api/device/storage', { signal })).optimize; } catch { now = state; }
        if (signal.aborted) return;
        if (now?.running) box.replaceWith(photos(now)); else reload();
      }, 5000);
      return box;
    }
    const again = button({ label: state.done ? 'Noch einmal prüfen' : 'Fotos prüfen', small: true, busy: 'Einen Moment', onClick: () => start({ apply: false }) });
    if (!state.done) { fill(box, h('p', null, 'Ältere Fotos sind oft größer gespeichert, als das Display zeigen kann. Die Prüfung ändert noch nichts.'), again); return box; }
    if (state.apply) { fill(box, h('p', null, t.small ? `Fertig: ${plural(t.small, 'Foto braucht', 'Fotos brauchen')} zusammen ${bytes(t.saved)} weniger.` : 'Fertig: Alle Fotos waren schon klein genug.'), again); return box; }
    fill(box, h('p', null, t.small ? `${plural(t.small, 'Foto kann', 'Fotos können')} zusammen ${bytes(t.saved)} kleiner werden, ohne dass sich das Bild auf dem Display sichtbar ändert.` : 'Es gibt nichts zu verkleinern.'),
      t.differs > 0 && h('p', { class: 'feld__hinweis' }, `${plural(t.differs, 'Foto bleibt', 'Fotos bleiben')}, wie ${t.differs === 1 ? 'es ist' : 'sie sind'}. Kleiner sähe es auf dem Display anders aus.`),
      t.small > 0 && h('details', null, h('summary', null, 'Welche Fotos?'), h('ul', null, state.items.filter((i) => i.result === 'smaller').map((i) => h('li', null, `${i.name}: ${bytes(i.before)} wird ${bytes(i.after)}`)))),
      h('div', { class: 'knopfreihe' }, t.small > 0 && button({ label: 'Fotos kleiner machen', kind: 'main', onClick: () => confirmSmaller(start) }), again));
    return box;
  }

  function render(s) {
    const share = Math.min(100, Math.max(1, Math.round(((s.total - s.free) / s.total) * 100)));
    const tips = [
      s.trash.files > 0 && h('div', { class: 'device-tipp' }, h('p', null, `Im Papierkorb liegen ${bytes(s.trash.bytes)}.`), button({ label: 'Papierkorb ansehen', href: '#fotos/papierkorb', small: true })),
      s.safety.bytes > 1e6 && can('POST /api/device/storage/clear') && h('div', { class: 'device-tipp' }, h('p', null, 'Nach dem Einspielen einer Sicherung hebt der Rahmen den Stand davor auf.'), act('Stand davor löschen', 'Wird gelöscht', () => api.post('/api/device/storage/clear', { what: 'before_restore' }))),
      s.cache.bytes > 5e6 && can('POST /api/device/storage/clear') && h('div', { class: 'device-tipp' }, h('p', null, `Der Zwischenspeicher (${bytes(s.cache.bytes)}) entsteht von selbst neu. Seiten laden danach einmal langsamer.`), act('Zwischenspeicher leeren', 'Wird geleert', () => api.post('/api/device/storage/clear', { what: 'cache' }))),
    ];
    const log = h('div');
    const more = can('GET /api/device/diary') && button({ label: 'Tagesprotokoll zeigen', small: true, busy: 'Einen Moment', onClick: async () => { const rows = diaryRows(await api.get('/api/device/diary', { signal })); fill(log, rows.length ? h('ul', { class: 'device-protokoll' }, rows.map(([when, what]) => h('li', null, h('strong', null, when), h('span', null, what)))) : h('p', null, 'Noch keine Einträge.')); more.hidden = true; } });
    return h('div', { class: 'stapel' },
      LEVELS[s.level] && notice(LEVELS[s.level]),
      h('p', null, `${bytes(s.free)} von ${bytes(s.total)} sind frei.`),
      h('progress', { class: 'device-balken', max: 100, value: share, aria: { label: 'Belegter Speicher' } }),
      numbers(PARTS.map(([key, label]) => [label, s[key].files ? bytes(s[key].bytes) : 'leer'])),
      h('p', { class: 'feld__hinweis' }, 'Den Rest belegt das Betriebssystem. Fotos und frühere Fassungen löscht der Rahmen nie von selbst.'),
      tips, can('POST /api/device/storage/optimize') && [s.optimize && h('h3', null, 'Fotos kleiner speichern'), photos(s.optimize)], more && h('h3', null, 'Tagesprotokoll'), more, log);
  }
  reload();
  return area;
}

function confirmSmaller(start) {
  const sure = checkField({ label: 'Ich habe eine aktuelle Sicherung heruntergeladen.' });
  openDialog({
    title: 'Fotos kleiner machen?',
    body: h('div', { class: 'stapel' }, h('p', null, 'Die Dateien werden durch kleinere ersetzt. Auf dem Display sehen sie gleich aus, die großen Originale sind danach weg.'), sure),
    actions: (d) => [
      button({ label: 'Abbrechen', onClick: () => d.close() }),
      button({ label: 'Kleiner machen', kind: 'main', busy: 'Einen Moment', onClick: async () => {
        if (!sure.value) { sure.setError('Lade die Sicherung zuerst herunter und setze dann den Haken.'); sure.input.focus(); return; }
        await start({ apply: true, backed_up: true });
        d.close();
      } }),
    ],
  });
}
