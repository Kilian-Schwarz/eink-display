// Häufiges: Ruhezeit, Name, Ort, WLAN. Alles in einem Entwurf mit einer Speicherleiste.
import { lang, t } from '../core/sprache.js';
import { languageButton } from '../core/sprachwahl.js';
import { remote } from '../core/basis.js';
import { isOffline, offlineNote } from '../core/offline.js';
import { h, fill } from '../core/dom.js';
import { api, ApiError, query, reach } from '../core/api.js';
import { choiceField, selectField, switchField, textField, timeRangeField } from '../core/fields.js';
import { button, card, confirmDialog, notice, row, section, spinner } from '../core/ui.js';
import { peopleRow } from '../core/people.js';
import { netName, signal } from './text.js';
import { refreshFields, refreshPatch, refreshValue } from './refresh.js';

const STATES = [['', t('Nationwide holidays only')], ['BW', 'Baden-Württemberg'], ['BY', 'Bayern'], ['BE', 'Berlin'], ['BB', 'Brandenburg'], ['HB', 'Bremen'], ['HH', 'Hamburg'], ['HE', 'Hessen'], ['MV', 'Mecklenburg-Vorpommern'], ['NI', 'Niedersachsen'], ['NW', 'Nordrhein-Westfalen'], ['RP', 'Rheinland-Pfalz'], ['SL', 'Saarland'], ['SN', 'Sachsen'], ['ST', 'Sachsen-Anhalt'], ['SH', 'Schleswig-Holstein'], ['TH', 'Thüringen']];
const ZONES = [['Europe/Berlin', t('Germany')], ['Europe/Vienna', t('Austria')], ['Europe/Zurich', t('Switzerland')], ['Europe/London', t('United Kingdom, Ireland')], ['Europe/Lisbon', t('Portugal')], ['Europe/Athens', t('Greece')], ['Europe/Istanbul', t('Turkey')], ['America/New_York', t('USA, East Coast')], ['America/Los_Angeles', t('USA, West Coast')]];

export const draftValue = (prefs, settings) => ({
  device_name: prefs.device_name,
  place: prefs.place,
  timezone: prefs.timezone || 'Europe/Berlin',
  holiday_state: prefs.holiday_state || '',
  fast_wifi: prefs.fast_wifi,
  rotate180: prefs.rotate180,
  panel_mode: prefs.panel_mode || 'auto',
  auto_update: prefs.auto_update,
  usage_reports: prefs.usage_reports ?? null,
  update_channel: prefs.update_channel || 'stable',
  language: settings.language, // missing on older frames
  sleep: settings.sleep_start && settings.sleep_end ? { from: settings.sleep_start, to: settings.sleep_end } : null,
  ...refreshValue(settings),
});

/** Speichert nur Geändertes. Wirft, wenn etwas nicht passt. */
/** Diese Angaben nimmt der Rahmen auch von unterwegs an. */
export const FROM_AFAR = ['timezone', 'place', 'holiday_state', 'device_name'];
export async function saveDraft(next, old) {
  if (next.sleep && (!next.sleep.from || !next.sleep.to || next.sleep.from === next.sleep.to)) throw new ApiError('rejected', t('Quiet hours: Please enter two different times.'));
  const name = netName(next.device_name);
  if (!name) throw new ApiError('rejected', t('Please give the frame a name.'));
  const patch = {};
  for (const key of ['place', 'timezone', 'holiday_state', 'fast_wifi', 'rotate180', 'panel_mode', 'auto_update', 'update_channel', 'usage_reports']) if (JSON.stringify(next[key]) !== JSON.stringify(old[key])) patch[key] = next[key];
  if (next.device_name !== old.device_name) patch.device_name = name;
  // Unterwegs lehnt der Rahmen die ganze Anfrage ab, wenn etwas dabei ist, das nur zu Hause geht.
  if (remote) for (const key of Object.keys(patch)) if (!FROM_AFAR.includes(key)) delete patch[key];
  const settings = {};
  if (JSON.stringify(next.sleep) !== JSON.stringify(old.sleep)) Object.assign(settings, { sleep_start: next.sleep?.from || '', sleep_end: next.sleep?.to || '' });
  if (next.language !== old.language) settings.language = next.language;
  const due = { ...next };
  Object.assign(settings, refreshPatch(due, old));
  // Erst jetzt schreiben: Lehnt die Prüfung oben etwas ab, ist noch nichts halb gespeichert.
  if (Object.keys(patch).length) await api.patch('/api/prefs', patch);
  if (Object.keys(settings).length) await api.post('/update_settings', settings);
  return { ...due, device_name: name };
}

export function sleepSection(draft) {
  const range = timeRangeField({ label: t('Night rest from … to'), allDay: false, value: draft.value.sleep || { from: '23:00', to: '06:00' }, onChange: (v) => draft.set({ sleep: v }) });
  const on = switchField({
    label: t('Rest at night'), value: !!draft.value.sleep,
    hint: t('During this time the picture stays still. Nothing flickers, and a clock does not move on.'),
    onChange: (v) => { range.hidden = !v; draft.set({ sleep: v ? range.value : null }); },
  });
  const refill = () => { on.value = !!draft.value.sleep; range.hidden = !draft.value.sleep; range.value = draft.value.sleep || { from: '23:00', to: '06:00' }; };
  range.hidden = !draft.value.sleep;
  // Auch eine unfertige Zeit gehört in den Entwurf: Speichern sagt dann, was fehlt, statt still die alte zu behalten.
  range.addEventListener('input', () => { if (on.value) draft.set({ sleep: range.value }); });
  draft.onReset(refill);
  return section({ title: t('Quiet hours and refresh'), children: [card(on, range), card(refreshFields(draft))] });
}

export function placeSection(draft, signalAbort) {
  const address = h('p', { class: 'feld__hinweis' });
  const showAddress = () => { const n = netName(name.value); const url = `http://${n}.local`; address.textContent = !n ? '' : reach.away ? t('At home you can open it at {url}', { url }) : t('Open it in your browser at {url}', { url }); };
  const name = textField({ label: t('Name of the frame'), hint: t('For example Kitchen. Spaces and accented letters are replaced.'), value: draft.value.device_name, onChange: (v) => { draft.set({ device_name: v }); showAddress(); } });
  name.append(address);
  showAddress();

  const current = h('p', { class: 'device-ort' });
  const showPlace = () => { current.textContent = draft.value.place ? draft.value.place.name : t('No place chosen yet. The weather needs one.'); };
  const results = h('div', { class: 'stapel', role: 'status' });
  const q = textField({ label: t('Place or postal code'), type: 'search' });
  const search = async () => {
    if (q.value.trim().length < 2) { q.setError(t('Please enter at least 2 characters.')); return; }
    fill(results, spinner(t('Searching')));
    const found = await api.get(`/location_search${query({ q: q.value.trim() })}`, { signal: signalAbort, timeout: 20000 });
    if (!found.length) { fill(results, notice({ kind: 'info', text: t('Nothing found. Check the spelling or try the nearest larger town. The search needs internet.') })); return; }
    fill(results, h('div', { class: 'zeilenliste' }, found.slice(0, 6).map((p) => row({ icon: 'map-pin', title: p.name || p.label, text: p.label, onClick: () => {
      draft.set({ place: { name: p.name || p.label, lat: Number(p.lat), lon: Number(p.lon) } });
      showPlace(); box.hidden = true; fill(results); change.focus();
    } }))));
  };
  const go = button({ label: t('Search place'), icon: 'search', busy: t('Searching'), onClick: () => search().catch((e) => { fill(results); throw e; }) });
  q.input.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); go.click(); } });
  const box = h('div', { class: 'stapel', hidden: true }, isOffline() ? offlineNote(t('The place search looks things up on the internet.')) : [q, h('div', { class: 'knopfreihe' }, go), results]);
  const change = button({ label: draft.value.place ? t('Change place') : t('Choose place'), icon: 'map-pin', onClick: () => { box.hidden = !box.hidden; if (!box.hidden && !isOffline()) q.input.focus(); } });
  showPlace();
  const state = selectField({ label: t('German state (for holidays)'), options: STATES.map(([value, label]) => ({ value, label })), value: draft.value.holiday_state, onChange: (v) => draft.set({ holiday_state: v }) });
  const zones = ZONES.some(([v]) => v === draft.value.timezone) ? ZONES : [...ZONES, [draft.value.timezone, draft.value.timezone]];
  const zone = selectField({ label: t('Time zone'), options: zones.map(([value, label]) => ({ value, label })), value: draft.value.timezone, onChange: (v) => draft.set({ timezone: v }) });
  draft.onReset(() => { name.value = draft.value.device_name; showAddress(); showPlace(); state.value = draft.value.holiday_state; zone.value = draft.value.timezone; box.hidden = true; });
  return section({ title: t('Name and place'), children: card(name, h('div', { class: 'feld' }, h('p', { class: 'feld__name' }, t('Place for the weather')), current, h('div', { class: 'knopfreihe' }, change)), box, state, zone) });
}

/** Speichert sofort, nicht mit der Leiste: Die Liste hat ihren eigenen Dialog mit „Rückgängig“. */
export const peopleSection = (signalAbort, known, onChange) => section({ title: t('Birthdays and anniversaries'), children: card(peopleRow({ signal: signalAbort, known, onChange })) });

export function wifiSection(draft, { wifi, managed, away }) {
  const fast = switchField({
    label: t('Always quick to respond'), value: draft.value.fast_wifi,
    hint: t('The frame then never lets its Wi-Fi doze. It answers right away but uses a little more power.'),
    onChange: (v) => draft.set({ fast_wifi: v }),
  });
  draft.onReset(() => { fast.value = draft.value.fast_wifi; });
  const change = managed && button({ label: t('Change Wi-Fi'), icon: 'wifi', onClick: () => { confirmDialog({
    title: t('Change Wi-Fi?'),
    text: t('The frame leaves the current Wi-Fi, and this page then stops working. Continue at the frame: It shows its own Wi-Fi with a QR code. Connect your phone to it and choose the new network.'),
    confirm: t('Disconnect and change'), busy: t('One moment'),
    onConfirm: async () => { await api.post('/api/device/wifi/change'); away({ title: t('Continue at the frame'), text: t('Look at the display. After about a minute it shows its own Wi-Fi with a QR code. Scan it with your phone camera and follow the page that opens.') }); },
  }); } });
  const now = wifi && (wifi.mode === 'online' ? (signal(wifi.signal) ? t('Connected to “{wifi}”, {signal}.', { wifi: wifi.ssid, signal: signal(wifi.signal) }) : t('Connected to “{wifi}”.', { wifi: wifi.ssid })) : t('Not connected right now.'));
  return section({ title: t('Wi-Fi'), children: card(now && h('p', null, now), fast, change && h('div', { class: 'knopfreihe' }, change)) });
}

/** Two languages: the interface in this browser (at once) and the display (with the save bar). */
export function languageSection(draft) {
  const change = languageButton();
  change.classList.remove('knopf--quiet');
  const own = h('div', { class: 'feld' }, h('p', { class: 'feld__name' }, t('Language of this interface')), h('p', { class: 'feld__hinweis' }, t('Applies only to this browser. The page loads again.')),
    h('p', null, lang === 'en' ? 'English' : 'Deutsch'), h('div', { class: 'knopfreihe' }, change));
  if (!draft.value.language) return section({ title: t('Language'), children: card(own) });
  const differs = h('p', { class: 'feld__hinweis', role: 'status' });
  const tell = () => { const to = draft.value.language; differs.textContent = to === lang ? '' : to === 'en' ? t('Your frame writes in English.') : t('Your frame writes in German.'); differs.hidden = to === lang; };
  const display = choiceField({
    label: t('Language on the display'), hint: t('For weekdays, dates and messages. Your own texts are not translated.'),
    options: [{ value: 'de', label: 'Deutsch' }, { value: 'en', label: 'English' }],
    value: draft.value.language, onChange: (v) => { draft.set({ language: v }); tell(); },
  });
  draft.onReset(() => { display.value = draft.value.language; tell(); });
  tell();
  return section({ title: t('Language'), children: card(own, display, differs) });
}
