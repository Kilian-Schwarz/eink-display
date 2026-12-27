// Display: erkanntes Modell, Nachfrage mit Testbild, Beanspruchung.
import { h, fill } from '../core/dom.js';
import { api } from '../core/api.js';
import { choiceField, switchField } from '../core/fields.js';
import { date } from '../core/format.js';
import { button, card, confirmDialog, notice, section, spinner } from '../core/ui.js';
import { PANELS, panelName, wearText } from './text.js';

const SOURCE = { detected: 'vom Rahmen selbst erkannt', confirmed: 'von dir bestätigt', fixed: 'fest eingestellt' };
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
      h('h3', null, 'Siehst du das Testbild?'),
      h('p', null, `Auf dem Rahmen sollte jetzt ein Testbild erscheinen. Das dauert ${PANELS[type].takes}.`),
      h('div', { class: 'knopfreihe' },
        button({ label: 'Ja, ich sehe es richtig', kind: 'main', busy: 'Wird gespeichert', onClick: async () => { await api.post('/api/panel/confirm', { ok: true }, { signal }); await reload(); } }),
        button({ label: 'Nein, nichts oder falsch', busy: 'Einen Moment', onClick: async () => { await api.post('/api/panel/confirm', { ok: false }, { signal }); set({ state: 'choose', reason: 'Dieses war es nicht. Wähle das andere oder prüfe das Kabel.' }); } }))));
    box.querySelector('.knopf').focus();
  };
  const option = (type, main) => h('div', { class: 'device-wahl' }, picture(PANELS[type].kind), h('strong', null, PANELS[type].name), h('small', null, PANELS[type].kind === 'mono' ? 'Nur Schwarz und Weiß' : 'Mit Rot, Gelb, Grün und Blau'), testButton(type, main));
  const testButton = (type, main) => {
    const b = button({ label: 'Testbild zeigen', kind: main ? 'main' : 'plain', busy: 'Testbild wird gezeichnet', onClick: () => choose(type) });
    b.setAttribute('aria-label', `Testbild zeigen: ${PANELS[type].name}`);
    return b;
  };
  const redetect = (label) => button({ label, icon: 'refresh-cw', busy: 'Wird geprüft', onClick: async () => { await api.post('/api/panel/detect', {}, { timeout: 90000, signal }); await reload(); } });

  function show() {
    clearTimeout(timer);
    if (!found) { fill(box); return; }
    switch (found.state) {
      case 'checking':
        fill(box, spinner('Das Display wird gerade erkannt'));
        timer = setTimeout(() => reload().catch(() => {}), 3000);
        break;
      case 'ready':
        fill(box, card(h('p', null, h('strong', null, panelName(found.display_type)), h('br'), h('small', null, SOURCE[found.source] || '')), rotate, PANELS[found.display_type]?.kind === 'mono' && gray, h('div', { class: 'knopfreihe' }, redetect('Display neu erkennen'))));
        break;
      case 'confirm':
        fill(box, card(h('h3', null, 'Ist das dein Display?'), h('p', null, 'Der Rahmen ist sich nicht ganz sicher. Er zeigt ein Testbild, du sagst, ob es richtig aussieht.'), option(found.suggested, true),
          h('div', { class: 'knopfreihe' }, button({ label: 'Nein, ich habe ein anderes', kind: 'quiet', onClick: () => set({ state: 'choose', reason: '' }) }))));
        break;
      case 'choose':
        fill(box, card(h('h3', null, 'Welches Display hast du?'), h('p', null, found.reason || 'Der Rahmen kann es nicht selbst erkennen.'), h('p', null, 'Die Größe steht auf der Verpackung oder Rechnung. Der Rahmen zeigt danach ein Testbild.'), h('div', { class: 'device-wahlen' }, Object.keys(PANELS).map((t) => option(t)))));
        break;
      case 'unsupported':
        fill(box, notice({ kind: 'error', title: 'Dieses Display wird nicht unterstützt', text: `Erkannt: ${found.name}. Unterstützt werden ${Object.values(PANELS).map((p) => p.name).join(' und ')}.`, actions: redetect('Noch einmal prüfen') }));
        break;
      default:
        fill(box, notice({ kind: 'error', title: 'Kein Display gefunden', text: 'Ziehe den Stecker. Prüfe, ob das flache Kabel an beiden Enden fest sitzt. Stecke den Rahmen wieder ein und prüfe noch einmal.', actions: redetect('Noch einmal prüfen') }));
    }
  }

  const rotate = switchField({ label: 'Bild steht auf dem Kopf', hint: 'Dreht alles um, wenn der Rahmen andersherum hängt.', value: draft.value.rotate180, onChange: (v) => draft.set({ rotate180: v }) });
  draft.onReset(() => { rotate.value = draft.value.rotate180; });

  const gray = choiceField({
    label: 'Farbtöne', hint: 'Vier Töne gelingen nicht auf jedem Display. Bleibt das Bild fleckig oder ohne Grau, nimm „Schwarz-Weiß“.',
    options: [{ value: 'auto', label: 'Automatisch' }, { value: 'mono', label: 'Schwarz-Weiß' }, { value: 'gray4', label: 'Mit Grautönen' }],
    value: draft.value.panel_mode, onChange: (v) => draft.set({ panel_mode: v }),
  });
  draft.onReset(() => { gray.value = draft.value.panel_mode; });

  // „Display getauscht“ und der Rückweg; ohne Antwort des Rahmens fehlt beides.
  const swap = h('div', { class: 'stapel' });
  const showSwap = (l) => fill(swap,
    l.frueher.voll + l.frueher.grau + l.frueher.schnell + l.frueher.teil > 0 && h('p', { class: 'feld__hinweis' }, 'Mitgezählt ist, was dieses Display mit einer früheren Speicherkarte gezeigt hat.'),
    l.rueckgaengig_bis && notice({ kind: 'info', title: 'Der Zähler hat neu angefangen', text: `Hängt doch noch das alte Display am Rahmen? Bis ${date(l.rueckgaengig_bis * 1000)} kannst du das rückgängig machen.`,
      actions: button({ label: 'Rückgängig machen', small: true, busy: 'Einen Moment', onClick: () => told(api.delete('/api/leben/neu', { signal })) }) }),
    h('div', { class: 'knopfreihe' }, button({ label: 'Display getauscht', icon: 'refresh-cw', onClick: () => {
      confirmDialog({ title: 'Hast du ein neues Display eingebaut?', text: 'Der Zähler beginnt dann wieder bei null und der Rahmen zeichnet das Bild neu. Eine neue Speicherkarte zählt nicht als neues Display.',
        confirm: 'Ja, neues Display', busy: 'Einen Moment', onConfirm: () => told(api.post('/api/leben/neu', {}, { signal })) });
    } })));
  const told = async (request) => {
    showSwap(await request);
    showWear((await api.get('/api/status', { signal })).wear);
  };
  const loadSwap = () => api.get('/api/leben', { signal }).then(showSwap, () => {});

  const showWear = (w) => {
    const t = wearText(w);
    fill(wearBox, t.level && notice(t.level), card(
      h('div', null, h('h3', null, 'Beanspruchung'), h('p', { class: 'feld__hinweis' }, 'E-Paper nutzt sich nur ab, wenn das Bild wechselt. Ein stehendes Bild kostet nichts.')),
      h('dl', { class: 'device-zahlen' }, t.rows.map(([k, v]) => h('div', null, h('dt', null, k), h('dd', null, v)))),
      t.outlook && h('p', null, t.outlook),
      swap));
  };
  show();
  showWear(wear);
  loadSwap();
  // Ohne Antwort zur Erkennung bleibt wenigstens die Drehung bedienbar.
  if (!found) fill(box, card(rotate));
  const el = section({ title: 'Display', children: h('div', { class: 'stapel' }, box, wearBox) });
  el.update = (status) => showWear(status.wear);
  return el;
}
