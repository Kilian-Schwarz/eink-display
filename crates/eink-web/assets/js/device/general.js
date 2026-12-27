// Häufiges: Ruhezeit, Name, Ort, WLAN. Alles in einem Entwurf mit einer Speicherleiste.
import { remote } from '../core/basis.js';
import { isOffline, offlineNote } from '../core/offline.js';
import { h, fill } from '../core/dom.js';
import { api, ApiError, query, reach } from '../core/api.js';
import { selectField, switchField, textField, timeRangeField } from '../core/fields.js';
import { button, card, confirmDialog, notice, row, section, spinner } from '../core/ui.js';
import { peopleRow } from '../core/people.js';
import { netName, signal } from './text.js';
import { refreshFields, refreshPatch, refreshValue } from './refresh.js';

const STATES = [['', 'Nur bundesweite Feiertage'], ['BW', 'Baden-Württemberg'], ['BY', 'Bayern'], ['BE', 'Berlin'], ['BB', 'Brandenburg'], ['HB', 'Bremen'], ['HH', 'Hamburg'], ['HE', 'Hessen'], ['MV', 'Mecklenburg-Vorpommern'], ['NI', 'Niedersachsen'], ['NW', 'Nordrhein-Westfalen'], ['RP', 'Rheinland-Pfalz'], ['SL', 'Saarland'], ['SN', 'Sachsen'], ['ST', 'Sachsen-Anhalt'], ['SH', 'Schleswig-Holstein'], ['TH', 'Thüringen']];
const ZONES = [['Europe/Berlin', 'Deutschland'], ['Europe/Vienna', 'Österreich'], ['Europe/Zurich', 'Schweiz'], ['Europe/London', 'Großbritannien, Irland'], ['Europe/Lisbon', 'Portugal'], ['Europe/Athens', 'Griechenland'], ['Europe/Istanbul', 'Türkei'], ['America/New_York', 'USA, Ostküste'], ['America/Los_Angeles', 'USA, Westküste']];

export const draftValue = (prefs, settings) => ({
  device_name: prefs.device_name,
  place: prefs.place,
  timezone: prefs.timezone || 'Europe/Berlin',
  holiday_state: prefs.holiday_state || '',
  fast_wifi: prefs.fast_wifi,
  rotate180: prefs.rotate180,
  panel_mode: prefs.panel_mode || 'auto',
  auto_update: prefs.auto_update,
  update_channel: prefs.update_channel || 'stable',
  sleep: settings.sleep_start && settings.sleep_end ? { from: settings.sleep_start, to: settings.sleep_end } : null,
  ...refreshValue(settings),
});

/** Speichert nur Geändertes. Wirft, wenn etwas nicht passt. */
/** Diese Angaben nimmt der Rahmen auch von unterwegs an. */
export const FROM_AFAR = ['timezone', 'place', 'holiday_state', 'device_name'];
export async function saveDraft(next, old) {
  if (next.sleep && (!next.sleep.from || !next.sleep.to || next.sleep.from === next.sleep.to)) throw new ApiError('rejected', 'Ruhezeit: Bitte gib zwei verschiedene Zeiten an.');
  const name = netName(next.device_name);
  if (!name) throw new ApiError('rejected', 'Bitte gib dem Rahmen einen Namen.');
  const patch = {};
  for (const key of ['place', 'timezone', 'holiday_state', 'fast_wifi', 'rotate180', 'panel_mode', 'auto_update', 'update_channel']) if (JSON.stringify(next[key]) !== JSON.stringify(old[key])) patch[key] = next[key];
  if (next.device_name !== old.device_name) patch.device_name = name;
  // Unterwegs lehnt der Rahmen die ganze Anfrage ab, wenn etwas dabei ist, das nur zu Hause geht.
  if (remote) for (const key of Object.keys(patch)) if (!FROM_AFAR.includes(key)) delete patch[key];
  if (Object.keys(patch).length) await api.patch('/api/prefs', patch);
  const settings = {};
  if (JSON.stringify(next.sleep) !== JSON.stringify(old.sleep)) Object.assign(settings, { sleep_start: next.sleep?.from || '', sleep_end: next.sleep?.to || '' });
  const due = { ...next };
  Object.assign(settings, refreshPatch(due, old));
  if (Object.keys(settings).length) await api.post('/update_settings', settings);
  return { ...due, device_name: name };
}

export function sleepSection(draft) {
  const range = timeRangeField({ label: 'Nachtruhe von … bis', allDay: false, value: draft.value.sleep || { from: '23:00', to: '06:00' }, onChange: (v) => draft.set({ sleep: v }) });
  const on = switchField({
    label: 'Nachts Ruhe geben', value: !!draft.value.sleep,
    hint: 'In dieser Zeit bleibt das Bild stehen. Nichts flackert und eine Uhr läuft nicht weiter.',
    onChange: (v) => { range.hidden = !v; draft.set({ sleep: v ? range.value : null }); },
  });
  const refill = () => { on.value = !!draft.value.sleep; range.hidden = !draft.value.sleep; range.value = draft.value.sleep || { from: '23:00', to: '06:00' }; };
  range.hidden = !draft.value.sleep;
  draft.onReset(refill);
  return section({ title: 'Ruhezeit und Aktualisieren', children: [card(on, range), card(refreshFields(draft))] });
}

export function placeSection(draft, signalAbort) {
  const address = h('p', { class: 'feld__hinweis' });
  const showAddress = () => { const n = netName(name.value); address.textContent = n ? `${reach.away ? 'Zu Hause' : 'Im Browser'} erreichbar unter http://${n}.local` : ''; };
  const name = textField({ label: 'Name des Rahmens', hint: 'Zum Beispiel Küche. Umlaute und Leerzeichen werden ersetzt.', value: draft.value.device_name, onChange: (v) => { draft.set({ device_name: v }); showAddress(); } });
  name.append(address);
  showAddress();

  const current = h('p', { class: 'device-ort' });
  const showPlace = () => { current.textContent = draft.value.place ? draft.value.place.name : 'Noch kein Ort gewählt. Wetter braucht einen Ort.'; };
  const results = h('div', { class: 'stapel', role: 'status' });
  const q = textField({ label: 'Ort oder Postleitzahl', type: 'search' });
  const search = async () => {
    if (q.value.trim().length < 2) { q.setError('Bitte gib mindestens 2 Zeichen ein.'); return; }
    fill(results, spinner('Wird gesucht'));
    const found = await api.get(`/location_search${query({ q: q.value.trim() })}`, { signal: signalAbort, timeout: 20000 });
    if (!found.length) { fill(results, notice({ kind: 'info', text: 'Nichts gefunden. Prüfe die Schreibweise oder nimm die nächste größere Stadt. Ohne Internet geht die Suche nicht.' })); return; }
    fill(results, h('div', { class: 'zeilenliste' }, found.slice(0, 6).map((p) => row({ icon: 'map-pin', title: p.name || p.label, text: p.label, onClick: () => {
      draft.set({ place: { name: p.name || p.label, lat: Number(p.lat), lon: Number(p.lon) } });
      showPlace(); box.hidden = true; fill(results); change.focus();
    } }))));
  };
  const go = button({ label: 'Ort suchen', icon: 'search', busy: 'Wird gesucht', onClick: () => search().catch((e) => { fill(results); throw e; }) });
  q.input.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); go.click(); } });
  const box = h('div', { class: 'stapel', hidden: true }, isOffline() ? offlineNote('Die Ortssuche fragt im Internet nach.') : [q, h('div', { class: 'knopfreihe' }, go), results]);
  const change = button({ label: draft.value.place ? 'Ort ändern' : 'Ort wählen', icon: 'map-pin', onClick: () => { box.hidden = !box.hidden; if (!box.hidden && !isOffline()) q.input.focus(); } });
  showPlace();
  const state = selectField({ label: 'Bundesland (für Feiertage)', options: STATES.map(([value, label]) => ({ value, label })), value: draft.value.holiday_state, onChange: (v) => draft.set({ holiday_state: v }) });
  const zones = ZONES.some(([v]) => v === draft.value.timezone) ? ZONES : [...ZONES, [draft.value.timezone, draft.value.timezone]];
  const zone = selectField({ label: 'Zeitzone', options: zones.map(([value, label]) => ({ value, label })), value: draft.value.timezone, onChange: (v) => draft.set({ timezone: v }) });
  draft.onReset(() => { name.value = draft.value.device_name; showAddress(); showPlace(); state.value = draft.value.holiday_state; zone.value = draft.value.timezone; box.hidden = true; });
  return section({ title: 'Name und Ort', children: card(name, h('div', { class: 'feld' }, h('p', { class: 'feld__name' }, 'Ort für das Wetter'), current, h('div', { class: 'knopfreihe' }, change)), box, state, zone) });
}

/** Speichert sofort, nicht mit der Leiste: Die Liste hat ihren eigenen Dialog mit „Rückgängig“. */
export const peopleSection = (signalAbort, known, onChange) => section({ title: 'Geburtstage und Jahrestage', children: card(peopleRow({ signal: signalAbort, known, onChange })) });

export function wifiSection(draft, { wifi, managed, away }) {
  const fast = switchField({
    label: 'Immer schnell erreichbar', value: draft.value.fast_wifi,
    hint: 'Der Rahmen lässt sein WLAN dann nie dösen. Er antwortet sofort, braucht aber etwas mehr Strom.',
    onChange: (v) => draft.set({ fast_wifi: v }),
  });
  draft.onReset(() => { fast.value = draft.value.fast_wifi; });
  const change = managed && button({ label: 'WLAN wechseln', icon: 'wifi', onClick: () => { confirmDialog({
    title: 'WLAN wechseln?',
    text: 'Der Rahmen verlässt das jetzige WLAN und diese Seite funktioniert dann nicht mehr. Es geht am Rahmen weiter: Er zeigt ein eigenes WLAN mit QR-Code. Verbinde dein Handy damit und wähle das neue Netz.',
    confirm: 'Verbindung trennen und wechseln', busy: 'Einen Moment',
    onConfirm: async () => { await api.post('/api/device/wifi/change'); away({ title: 'Weiter am Rahmen', text: 'Schau auf das Display. Nach etwa einer Minute zeigt es ein eigenes WLAN mit QR-Code. Scanne ihn mit der Handykamera und folge der Seite, die sich öffnet.' }); },
  }); } });
  const now = wifi && (wifi.mode === 'online' ? `Verbunden mit „${wifi.ssid}“${signal(wifi.signal) ? `, ${signal(wifi.signal)}` : ''}.` : 'Gerade nicht verbunden.');
  return section({ title: 'WLAN', children: card(now && h('p', null, now), fast, change && h('div', { class: 'knopfreihe' }, change)) });
}
