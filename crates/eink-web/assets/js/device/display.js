// Display: erkanntes Modell, Nachfrage mit Testbild, Beanspruchung.
import { t } from '../core/sprache.js';
import { h, fill } from '../core/dom.js';
import { api } from '../core/api.js';
import { choiceField, switchField } from '../core/fields.js';
import { date } from '../core/format.js';
import { button, card, confirmDialog, notice, section, spinner } from '../core/ui.js';
import { PANELS, panelName, wearText } from './text.js';
import { joined } from './times.js';

const SOURCE = { detected: t('detected by the frame'), confirmed: t('confirmed by you'), fixed: t('set manually') };
const picture = (kind) => h('span', { class: `device-muster device-muster--${kind}`, aria: { hidden: 'true' } }, h('i'), h('i'), h('i'), h('i'));

/** draft: Entwurf für "Bild steht auf dem Kopf". changed(found) meldet den neuen Stand. */
export function displaySection({ draft, found, wear, changed, signal }) {
  const box = h('div', { class: 'stapel' });
  const wearBox = h('div', { class: 'stapel' });
  let timer;
  signal.addEventListener('abort', () => clearTimeout(timer));

  const set = (next) => { found = next; show(); changed(next); };
  const reload = async () => set(await api.get('/api/panel', { signal }));
  const choose = async (type) => {
    await api.post('/api/panel/choose', { display_type: type }, { timeout: 90000, signal });
    fill(box, card(
      h('h3', null, t('Do you see the test picture?')),
      h('p', null, t('A test picture should now appear on the frame. This takes {time}.', { time: PANELS[type].takes })),
      h('div', { class: 'knopfreihe' },
        button({ label: t('Yes, it looks right'), kind: 'main', busy: t('Saving'), onClick: async () => { await api.post('/api/panel/confirm', { ok: true }, { signal }); await reload(); } }),
        button({ label: t('No, nothing or wrong'), busy: t('One moment'), onClick: async () => { await api.post('/api/panel/confirm', { ok: false }, { signal }); set({ state: 'choose', reason: t('That was not the one. Choose the other one or check the cable.') }); } }))));
    box.querySelector('.knopf').focus();
  };
  const option = (type, main) => h('div', { class: 'device-wahl' }, picture(PANELS[type].kind), h('strong', null, PANELS[type].name), h('small', null, PANELS[type].kind === 'mono' ? t('Black and white only') : t('With red, yellow, green and blue')), testButton(type, main));
  const testButton = (type, main) => {
    const b = button({ label: t('Show test picture'), kind: main ? 'main' : 'plain', busy: t('Drawing test picture'), onClick: () => choose(type) });
    b.setAttribute('aria-label', t('Show test picture: {display}', { display: PANELS[type].name }));
    return b;
  };
  const redetect = (label) => button({ label, icon: 'refresh-cw', busy: t('Checking'), onClick: async () => { await api.post('/api/panel/detect', {}, { timeout: 90000, signal }); await reload(); } });

  function show() {
    clearTimeout(timer);
    if (!found) { fill(box); return; }
    switch (found.state) {
      case 'checking':
        fill(box, spinner(t('Detecting the display')));
        timer = setTimeout(() => reload().catch(() => {}), 3000);
        break;
      case 'ready':
        fill(box, card(h('p', null, h('strong', null, panelName(found.display_type)), h('br'), h('small', null, SOURCE[found.source] || '')), rotate, PANELS[found.display_type]?.kind === 'mono' && gray, h('div', { class: 'knopfreihe' }, redetect(t('Detect display again')))));
        break;
      case 'confirm':
        fill(box, card(h('h3', null, t('Is this your display?')), h('p', null, t('The frame is not quite sure. It shows a test picture, and you say whether it looks right.')), option(found.suggested, true),
          h('div', { class: 'knopfreihe' }, button({ label: t('No, I have a different one'), kind: 'quiet', onClick: () => set({ state: 'choose', reason: '' }) }))));
        break;
      case 'choose':
        fill(box, card(h('h3', null, t('Which display do you have?')), h('p', null, found.reason || t('The frame cannot detect it by itself.')), h('p', null, t('You can find the size on the box or the receipt. The frame then shows a test picture.')), h('div', { class: 'device-wahlen' }, Object.keys(PANELS).map((type) => option(type)))));
        break;
      case 'unsupported':
        fill(box, notice({ kind: 'error', title: t('This display is not supported'), text: t('Detected: {name}. Supported displays: {list}.', { name: found.name, list: joined(Object.values(PANELS).map((p) => p.name)) }), actions: redetect(t('Check again')) }));
        break;
      default:
        fill(box, notice({ kind: 'error', title: t('No display found'), text: t('Unplug the frame. Make sure the flat cable is firmly seated at both ends. Plug the frame back in and check again.'), actions: redetect(t('Check again')) }));
    }
  }

  const rotate = switchField({ label: t('Picture is upside down'), hint: t('Turns everything around if the frame hangs the other way up.'), value: draft.value.rotate180, onChange: (v) => draft.set({ rotate180: v }) });
  draft.onReset(() => { rotate.value = draft.value.rotate180; });

  const gray = choiceField({
    label: t('Shades'), hint: t('Four shades do not work on every display. If the picture looks blotchy or has no gray, choose “Black and white”.'),
    options: [{ value: 'auto', label: t('Automatic') }, { value: 'mono', label: t('Black and white') }, { value: 'gray4', label: t('With shades of gray') }],
    value: draft.value.panel_mode, onChange: (v) => draft.set({ panel_mode: v }),
  });
  draft.onReset(() => { gray.value = draft.value.panel_mode; });

  // „Display getauscht“ und der Rückweg; ohne Antwort des Rahmens fehlt beides.
  const swap = h('div', { class: 'stapel' });
  const showSwap = (l) => fill(swap,
    l.frueher.voll + l.frueher.grau + l.frueher.schnell + l.frueher.teil > 0 && h('p', { class: 'feld__hinweis' }, t('This includes what the display showed with an earlier memory card.')),
    l.rueckgaengig_bis && notice({ kind: 'info', title: t('The counter has started over'), text: t('Is the old display still connected after all? You can undo this until {date}.', { date: date(l.rueckgaengig_bis * 1000) }),
      actions: button({ label: t('Undo|verb'), small: true, busy: t('One moment'), onClick: () => told(api.delete('/api/leben/neu', { signal })) }) }),
    h('div', { class: 'knopfreihe' }, button({ label: t('Display replaced'), icon: 'refresh-cw', onClick: () => {
      confirmDialog({ title: t('Have you installed a new display?'), text: t('The counter then starts again at zero and the frame redraws the picture. A new memory card does not count as a new display.'),
        confirm: t('Yes, new display'), busy: t('One moment'), onConfirm: () => told(api.post('/api/leben/neu', {}, { signal })) });
    } })));
  const told = async (request) => {
    showSwap(await request);
    showWear((await api.get('/api/status', { signal })).wear);
  };
  const loadSwap = () => api.get('/api/leben', { signal }).then(showSwap, () => {});

  const showWear = (w) => {
    const worn = wearText(w);
    fill(wearBox, worn.level && notice(worn.level), card(
      h('div', null, h('h3', null, t('Wear')), h('p', { class: 'feld__hinweis' }, t('E-paper only wears when the picture changes. A still picture costs nothing.'))),
      h('dl', { class: 'device-zahlen' }, worn.rows.map(([k, v]) => h('div', null, h('dt', null, k), h('dd', null, v)))),
      worn.outlook && h('p', null, worn.outlook),
      swap));
  };
  show();
  showWear(wear);
  loadSwap();
  // Ohne Antwort zur Erkennung bleibt wenigstens die Drehung bedienbar.
  if (!found) fill(box, card(rotate));
  const el = section({ title: t('Display|panel'), children: h('div', { class: 'stapel' }, box, wearBox) });
  el.update = (status) => showWear(status.wear);
  return el;
}
