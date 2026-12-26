// "Neue Diashow" aus Start, Fotos und Seiten: anlegen, einplanen, sagen, was jetzt gilt.
import { api } from '../core/api.js';
import { randomId } from '../core/dom.js';
import { link, navigate } from '../core/router.js';
import * as way from '../core/way.js';
import { button, notice, undoBar } from '../core/ui.js';
import { albumShow, defaultShow, loadData, setDefault } from '../plan/store.js';
import { slideshowDialog } from './dialog.js';
import { everyText, freeName } from './rotation.js';

const USES = [
  { value: 'always', label: 'Ab jetzt', text: 'Immer, wenn dein Plan nichts anderes vorsieht' },
  { value: 'days', label: 'Nur an bestimmten Tagen', text: 'Die Tage suchst du gleich aus' },
];
/** Aus Start und Fotos. say(meldung) zeigt das Ergebnis an Ort und Stelle. */
export async function launchSlideshow({ album, say }) {
  const made = await slideshowDialog({ submit: (use) => (use === 'days' ? 'Weiter zu den Tagen' : 'Diashow starten'), uses: USES, value: album ? { album } : {}, title: 'Neue Diashow' });
  if (!made) return;
  const data = await loadData();
  const { show, playlist } = albumShow(data, made);
  if (made.use === 'days') {
    way.begin({ slot: 'neu', known: [], hash: '#plan/neu' });
    navigate(way.finish({ show, playlist }));
    return;
  }
  const before = defaultShow(data);
  await setDefault(data, show, playlist);
  say(notice({ kind: 'success', title: `Diashow „${made.name}“ läuft`, text: `${everyText(made.every)} ein neues Foto, immer wenn dein Plan nichts anderes vorsieht. Ändern kannst du sie im Plan unter „Sonst immer“.`, actions: button({ label: 'Zum Plan', small: true, href: '#plan' }) }));
  if (before) undoBar({ text: 'Diashow läuft', undo: async () => { await setDefault(data, before); say(null); } });
}
/** Aus den Seiten: eine eigene Seite, auf der das Foto wechselt. Datum, Wetter und Text lassen sich dazulegen. */
export async function slideshowPage({ folder } = {}) {
  const made = await slideshowDialog({ submit: 'Seite anlegen', title: 'Neue Diashow' });
  if (!made) return;
  const element = { id: `el-${randomId()}`, type: 'image', x: 0, y: 0, width: 800, height: 480, rotation: 0, zIndex: 1, locked: false, visible: true, properties: { image: made.first || '', resizeMode: 'cover', source: { kind: 'album', album: made.album, everyMinutes: made.every, order: made.order } } };
  const { designs } = await api.get('/api/designs');
  const name = made.name === 'Diashow' ? 'Diashow' : `Diashow ${made.name}`;
  const page = await api.post('/api/designs', { name: freeName(name, designs.map((d) => d.name)), canvas: { width: 800, height: 480, background: '#FFFFFF' }, elements: [element], folder });
  navigate(link('seiten', page.id));
}
