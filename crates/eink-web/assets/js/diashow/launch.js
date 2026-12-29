// "Neue Diashow" aus Start, Fotos und Seiten: anlegen, einplanen, sagen, was jetzt gilt.
import { api } from '../core/api.js';
import { randomId } from '../core/dom.js';
import { link, navigate } from '../core/router.js';
import * as way from '../core/way.js';
import { button, notice, undoBar } from '../core/ui.js';
import { albumShow, defaultShow, loadData, setDefault } from '../plan/store.js';
import { slideshowDialog } from './dialog.js';
import { everyText, freeName } from './rotation.js';
import { t } from '../core/sprache.js';

const USES = [
  { value: 'always', label: t('From now on'), text: t('Whenever your schedule has nothing else planned') },
  { value: 'days', label: t('Only on certain days'), text: t('You pick the days next') },
];
/** Aus Start und Fotos. say(meldung) zeigt das Ergebnis an Ort und Stelle. */
export async function launchSlideshow({ album, say }) {
  let data; let show; let playlist; let before;
  // Gespeichert wird bei offenem Dialog: Scheitert es, ist die Auswahl noch da.
  const apply = async (made) => {
    data = await loadData();
    ({ show, playlist } = albumShow(data, made));
    if (made.use === 'days') return;
    // Kam beim ersten Versuch nur die Antwort nicht an, ist "vorher" trotzdem der Stand davor.
    before = before === undefined ? defaultShow(data) : before;
    await setDefault(data, show, playlist);
  };
  const made = await slideshowDialog({ submit: (use) => (use === 'days' ? t('Next: days') : t('Start slideshow')), uses: USES, value: album ? { album } : {}, title: t('New slideshow'), apply });
  if (!made) return;
  if (made.use === 'days') {
    way.begin({ slot: 'neu', known: [], hash: '#plan/neu' });
    navigate(way.finish({ show, playlist }));
    return;
  }
  say(notice({ kind: 'success', title: t('Slideshow “{name}” is running', { name: made.name }), text: t('{every} a new photo, whenever your schedule has nothing else planned. You can change it in the schedule under “The rest of the time”.', { every: everyText(made.every) }), actions: button({ label: t('Go to schedule'), small: true, href: '#plan' }) }));
  if (before) undoBar({ text: t('Slideshow is running'), undo: async () => { await setDefault(data, before); say(null); } });
}
/** Aus den Seiten: eine eigene Seite, auf der das Foto wechselt. Datum, Wetter und Text lassen sich dazulegen. */
export async function slideshowPage({ folder } = {}) {
  let page; let tried;
  const apply = async (made) => {
    const element = { id: `el-${randomId()}`, type: 'image', x: 0, y: 0, width: 800, height: 480, rotation: 0, zIndex: 1, locked: false, visible: true, properties: { image: made.first || '', resizeMode: 'cover', source: { kind: 'album', album: made.album, everyMinutes: made.every, order: made.order } } };
    const { designs } = await api.get('/api/designs');
    const base = made.name === 'Diashow' ? t('Slideshow') : t('Slideshow {name}', { name: made.name });
    const choice = JSON.stringify([made.album, made.every, made.order]);
    // Kam beim ersten Versuch nur die Antwort nicht an, gibt es die Seite schon.
    page = tried?.choice === choice && designs.find((d) => d.name === tried.name && !tried.known.has(d.id));
    if (page) return;
    tried = { choice, name: freeName(base, designs.map((d) => d.name)), known: new Set(designs.map((d) => d.id)) };
    page = await api.post('/api/designs', { name: tried.name, canvas: { width: 800, height: 480, background: '#FFFFFF' }, elements: [element], folder });
  };
  const made = await slideshowDialog({ submit: t('Create page'), title: t('New slideshow'), apply });
  if (made) navigate(link('seiten', page.id));
}
