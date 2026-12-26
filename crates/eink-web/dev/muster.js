import { h } from '/static/js/core/dom.js';
import { api, ApiError } from '/static/js/core/api.js';
import { createDraft } from '/static/js/core/draft.js';
import { watchSession } from '/static/js/core/session.js';
import * as f from '/static/js/core/fields.js';
import * as ui from '/static/js/core/ui.js';
import { panelView, renderPage } from '/static/js/core/panel.js';
import { tileGrid } from '/static/js/core/tiles.js';

watchSession();
const main = document.getElementById('inhalt');
const add = (title, text, ...children) => main.append(ui.section({ title, text, children }));
const pair = (...c) => h('div', { class: 'muster-paar' }, c);

const cases = [['normal', 'Alles in Ordnung'], ['leer', 'Noch keine Inhalte'], ['langsam', 'Antwort nach 2,5 Sekunden'], ['fehler', 'Speichern schlägt fehl'], ['aus', 'Rahmen ohne Strom'], ['stumm', 'Rahmen antwortet nie'], ['abgemeldet', 'Sitzung abgelaufen'], ['display', 'Display, Kalender und Speicher gestört'], ['uhr', 'Uhrzeit unbekannt']];
add('Störfälle des Entwicklungsservers', 'Gilt sofort für alle offenen Fenster. Passwort der Beispieldaten: rahmen', ui.card(f.selectField({ label: 'Zustand', options: cases.map(([value, label]) => ({ value, label })), onChange: (v) => fetch(`/dev/fall?name=${v}`) })));

add('Knöpfe', null, ui.buttonRow(
  ui.button({ label: 'Fotos hinzufügen', icon: 'image-plus', kind: 'main', onClick: () => {} }),
  ui.button({ label: 'Bild anhalten', icon: 'pause', busy: 'Einen Moment', onClick: () => new Promise((r) => { setTimeout(r, 2000); }) }),
  ui.button({ label: 'Verwerfen', kind: 'quiet', onClick: () => {} }),
  ui.button({ label: 'Album löschen', icon: 'trash-2', kind: 'danger', onClick: () => {} }),
  ui.menu({ items: [{ label: 'Umbenennen', icon: 'pencil', onSelect: () => {} }, { label: 'Kopie anlegen', icon: 'copy', onSelect: () => {} }, { label: 'In den Papierkorb', icon: 'trash-2', danger: true, onSelect: () => {} }] }),
  ui.button({ label: 'Knopf, der scheitert', onClick: async () => { throw new ApiError('server', 'Der Rahmen konnte das nicht ausführen. Versuche es noch einmal.'); } })));

add('Meldungen', 'Fehler bleiben stehen, bis sie behoben sind. Nur Umkehrbares verschwindet von selbst.', h('div', { class: 'stapel' },
  ui.notice({ kind: 'info', text: 'Der Rahmen bereitet das Bild vor.' }),
  ui.notice({ kind: 'success', text: 'Ist jetzt auf dem Rahmen zu sehen.' }),
  ui.notice({ kind: 'warning', title: 'Der Speicher ist fast voll', text: 'Leere den Papierkorb, damit neue Fotos Platz haben.', actions: ui.button({ label: 'Zum Papierkorb', small: true, onClick: () => {} }) }),
  ui.problem(new ApiError('offline', 'Der Rahmen antwortet nicht. Prüfe, ob er Strom hat und dein Gerät im selben WLAN ist.'), { title: 'Fotos nicht geladen', retry: async () => {} }),
  ui.buttonRow(ui.button({ label: 'Foto wegräumen', icon: 'trash-2', onClick: () => ui.undoBar({ text: 'Foto in den Papierkorb gelegt', undo: async () => {} }) }))));

add('Dialoge', null, ui.buttonRow(
  ui.button({ label: 'Album anlegen', icon: 'folder-plus', onClick: () => {
    const name = f.textField({ label: 'Name des Albums' });
    ui.openDialog({ title: 'Neues Album', body: (d) => f.form({ fields: [name], submit: 'Album anlegen', busy: 'Wird angelegt', check: () => [!name.value.trim() && [name, 'Gib dem Album einen Namen.']], onSubmit: async () => { await api.post('/api/dev/speichern', { name: name.value }); d.close(name.value); } }) });
  } }),
  ui.button({ label: 'Papierkorb leeren', kind: 'danger', icon: 'trash-2', onClick: () => { ui.confirmDialog({ title: '3 Fotos endgültig löschen?', text: 'Sie lassen sich danach nicht zurückholen.', confirm: '3 Fotos löschen', danger: true, busy: 'Wird gelöscht', onConfirm: () => api.post('/api/dev/speichern', {}) }); } })));

const draft = createDraft({ key: 'muster', label: 'Musterformular', value: { name: 'Küche', note: '', rotate: false, order: 'shuffle', every: '180', age: 6, days: ['mo', 'tu', 'we'], time: { from: '22:00', to: '06:00' }, date: '2026-12-24', bright: 0 }, save: (v) => api.post('/api/dev/speichern', v) });
const bind = (key, make, options) => { const el = make({ ...options, value: draft.value[key], onChange: (v) => draft.set({ [key]: v }) }); draft.onReset(() => { el.value = draft.value[key]; }); return el; };
const wrong = f.textField({ label: 'Adresse des Kalenders', type: 'url', value: 'kalender', hint: 'Beginnt mit https:// oder webcal://' });
wrong.setError('Das ist keine vollständige Adresse. Kopiere sie noch einmal aus deinem Kalender.');
add('Felder, Entwurf und Speicherleiste', 'Etwas ändern, dann neu laden, zurückgehen oder den Störfall „Speichern schlägt fehl“ wählen.',
  pair(
    ui.card(bind('name', f.textField, { label: 'Name der Seite' }), bind('note', f.textArea, { label: 'Notiz', optional: true }), bind('order', f.choiceField, { label: 'Reihenfolge', options: [{ value: 'shuffle', label: 'Gemischt', icon: 'shuffle' }, { value: 'date', label: 'Nach Datum', icon: 'calendar-days' }] }), bind('every', f.selectField, { label: 'Neues Foto', options: [['60', 'jede Stunde'], ['180', 'alle 3 Stunden'], ['360', 'alle 6 Stunden'], ['720', 'zweimal am Tag'], ['1440', 'jeden Tag']].map(([value, label]) => ({ value, label })) }), bind('rotate', f.switchField, { label: 'Bild auf den Kopf stellen', hint: 'Falls der Rahmen andersherum hängt' }), wrong, f.passwordField({ label: 'Passwort' })),
    ui.card(bind('days', f.weekdayField, {}), bind('time', f.timeRangeField, {}), bind('date', f.dateField, { label: 'Ab wann' }), bind('age', f.numberField, { label: 'Alte Wetterdaten zeigen', unit: 'Stunden lang', min: 1, max: 48 }), bind('bright', f.sliderField, { label: 'Helligkeit', ends: ['Dunkler', 'Heller'], reset: 0, format: (v) => (v > 0 ? `+${v}` : String(v)) }), f.choiceField({ label: 'Wenn das Foto nicht passt', layout: 'liste', value: 'cover', options: [{ value: 'cover', label: 'Ausfüllen', text: 'Ränder fallen weg' }, { value: 'contain', label: 'Ganzes Bild', text: 'Mit weißem Rand' }] }), f.checkField({ label: 'Auch ausgeblendete Fotos' }))),
  ui.disclosure({ summary: 'Drehung, Pause zwischen Bildern, Testbild', children: f.switchField({ label: 'Testbild zeigen' }) }),
  ui.saveBar(draft));

const big = panelView({ alt: 'Beispielfoto auf dem Panel' });
const gray = panelView({ alt: 'Beispielfoto in vier Graustufen' });
const paint = (view, mode) => renderPage({ photo: { name: 'beispiel-1.jpg' } }, { mode }).then((r) => view.show(r)).catch((error) => { if (view.isConnected) view.after(ui.problem(error, { title: 'Keine Vorschau' })); });
paint(big);
paint(gray, 'gray4');
add('Panelbild', 'Ein Bildpunkt des Panels belegt immer ganze Bildpunkte des Bildschirms. Den Rest füllt das Passepartout.', h('div', { class: 'stapel' }, big, gray));

const grid = tileGrid({
  label: 'Fotos', tile: (p) => ({ id: p.filename, title: p.original_name, src: `/api/media/images/thumb/${p.filename}`, badges: p.hidden ? [{ label: 'Ausgeblendet', icon: 'eye-off' }] : [], muted: p.hidden }),
  onOpen: () => {}, actions: (ids) => [ui.button({ label: 'Ins Album', icon: 'folder-plus', onClick: () => {} }), ui.button({ label: 'Papierkorb', icon: 'trash-2', onClick: () => ui.undoBar({ text: `${ids.length} Fotos in den Papierkorb gelegt`, undo: async () => {} }) })],
});
const area = h('div');
add('Kacheln', null, area);
ui.load(area, (signal) => api.get('/api/photos', { signal }), { placeholder: () => ui.skeleton('kacheln', 8), empty: (d) => !d.photos.length && ui.emptyState({ icon: 'images', title: 'Noch keine Fotos', text: 'Hier erscheinen deine Fotos, sobald du welche hinzufügst.', action: ui.button({ label: 'Fotos hinzufügen', icon: 'image-plus', kind: 'main', onClick: () => {} }) }), render: (d) => { grid.update(d.photos); return grid; } });

const bar = ui.progress({ label: 'Fotos hochladen', onCancel: () => {} });
bar.set(12, 50, 'Ausflug 12.jpg');
const failed = ui.progress({ label: 'Ausflug 13.jpg' });
failed.set(0.4);
failed.fail('Nicht angekommen. Die anderen Fotos laufen weiter.');
add('Fortschritt, Laden, Leer', null, pair(ui.card(bar, failed), ui.card(ui.spinner('Netze werden gesucht'), ui.skeleton('zeilen', 3)), f.filePicker({ label: 'Fotos auswählen', kind: 'plain', hint: 'Oder hierher ziehen. JPEG, PNG oder HEIC.', multiple: true, onFiles: () => {} }), ui.emptyState({ icon: 'calendar-days', title: 'Noch nichts geplant', text: 'Lege fest, wann der Rahmen was zeigt.', action: ui.button({ label: 'Etwas planen', onClick: () => {} }) })));
add('Zeilen', null, ui.card(h('div', { class: 'zeilenliste' }, ui.row({ title: 'WLAN', text: 'Heimnetz, guter Empfang', icon: 'wifi', href: '#x' }), ui.row({ title: 'Ruhezeit', text: '23:00 bis 06:00 Uhr', icon: 'moon', onClick: () => {} }), ui.row({ title: 'Version', text: 'Aktuell', icon: 'info', end: h('span', null, '1.0') }))));
