// Eigene Schriften: hochladen (mit Probe auf dem Display-Bild), Liste, löschen.
// Benutzt vom Editor ("Schriftart") und vom Bereich Gerät.
import { h, fill } from '../core/dom.js';
import { api, url } from '../core/api.js';
import { filePicker } from '../core/fields.js';
import { panelView, renderPage } from '../core/panel.js';
import { button, confirmDialog, load, notice, openDialog, problem as failure, row, spinner } from '../core/ui.js';
import { bytes, date } from '../core/format.js';

const MAX = 5 * 1024 * 1024;
const SAMPLE = 'Zwölf Boxkämpfer jagen Viktor quer über den großen Deich. ÄÖÜ äöü ß 0123456789';

export const fontName = (font) => font.original_name.replace(/\.(ttf|otf)$/i, '');

const gaps = (missing) => missing && notice({ kind: 'warning', title: 'Dieser Schrift fehlen deutsche Zeichen', text: `Es fehlen: ${[...missing].join(' ')}. Sie bleiben auf dem Rahmen einfach weg.` });

const problem = (file) => {
  if (!/\.(ttf|otf)$/i.test(file.name)) return 'Bitte wähle eine Schriftdatei, die auf .ttf oder .otf endet. Andere Arten (zum Beispiel .woff) gehen nicht.';
  if (file.size > MAX) return `Die Datei ist zu groß (${bytes(file.size)}). Eine Schrift darf höchstens 5 MB haben.`;
  return null;
};

/** Zeigt den Text so, wie ihn das Display mit dieser Schrift zeichnet. */
function preview(filename, text, signal) {
  const view = panelView({ alt: `Probe: ${text}`, zoom: false });
  const note = h('div', { role: 'status' }, spinner('Probe wird gezeichnet'));
  const element = { id: 'probe', type: 'text', x: 40, y: 40, width: 720, height: 400, rotation: 0, zIndex: 1, locked: false, visible: true, properties: { content: text, fontFamily: filename, fontSize: 64, fit: 'shrink', textAlign: 'center', verticalAlign: 'middle' } };
  const draw = () => renderPage({ inline: { id: 'schriftprobe', name: 'Schriftprobe', version: 2, canvas: { width: 800, height: 480, background: '#FFFFFF' }, elements: [element] } }, { clientId: 'schriftprobe', signal })
    .then((r) => view.show(r))
    .then(() => fill(note), (e) => { if (e.kind !== 'aborted') fill(note, failure(e, { title: 'Die Probe klappt gerade nicht', retry: draw })); });
  draw();
  return h('div', { class: 'stapel' }, note, view);
}

/**
 * Dialog zum Hochladen. sample: Text der Seite für die Probe. use: Beschriftung, wenn die
 * Schrift gleich eingesetzt werden kann. Liefert { filename, original_name, used } oder null.
 */
export function uploadFont({ sample, signal, use } = {}) {
  const text = (sample || '').trim().slice(0, 300) || SAMPLE;
  let result = null;
  const dialog = openDialog({
    title: 'Eigene Schrift hochladen',
    wide: true,
    body: (d) => {
      const out = h('div', { class: 'stapel', role: 'status' });
      const picker = filePicker({ label: 'Schriftdatei wählen', icon: 'upload', hint: 'TTF oder OTF, höchstens 5 MB. Lade nur Schriften hoch, die du benutzen darfst.', accept: '.ttf,.otf,font/ttf,font/otf', onFiles: async ([file]) => {
        const wrong = problem(file);
        if (wrong) { fill(out, notice({ kind: 'error', text: wrong })); return; }
        picker.hidden = true;
        fill(out, spinner('Wird hochgeladen und geprüft'));
        const form = new FormData();
        form.append('file', file);
        try {
          const done = await api.upload('/api/media/fonts/upload', form, { signal });
          result = { filename: done.filename, original_name: file.name, used: false };
          fill(out,
            notice({ kind: 'success', text: `„${fontName(result)}“ ist auf dem Rahmen.` }),
            gaps(done.missing),
            preview(done.filename, text, signal),
            h('div', { class: 'knopfreihe' },
              use && button({ label: use, kind: 'main', onClick: () => { result.used = true; d.close(); } }),
              button({ label: use ? 'Nur speichern' : 'Fertig', kind: use ? 'plain' : 'main', onClick: () => d.close() })));
        } catch (error) {
          picker.hidden = false;
          if (error.kind !== 'aborted') fill(out, notice({ kind: 'error', text: error.message }));
        }
      } });
      return h('div', { class: 'stapel' }, picker, out);
    },
  });
  return dialog.result.then(() => result);
}

const usedText = (pages) => (pages.length ? `Benutzt auf: ${pages.map((p) => `„${p.name}“`).join(', ')}` : 'Wird gerade auf keiner Seite benutzt');

/** Liste samt Hochladen und Löschen für den Bereich Gerät. */
export function fontsBody(signal) {
  const list = h('div', { class: 'stapel' });
  const reload = () => load(list, (s) => api.get('/api/media/fonts', { signal: s }), {
    signal,
    render: ({ fonts }) => (fonts.length ? h('div', { class: 'zeilenliste' }, fonts.map(entry)) : h('p', null, 'Noch keine eigene Schrift. Die eingebauten Schriften sind immer da.')),
  });
  const sampleOf = async (font) => {
    const page = font.used_by?.[0];
    if (!page) return SAMPLE;
    const design = await api.get(url`/api/designs/${page.id}`, { signal });
    const element = design.elements.find((e) => e.properties?.fontFamily === font.filename);
    return String(element?.properties.content ?? element?.properties.text ?? '').trim() || SAMPLE;
  };
  const show = async (font) => {
    const text = await sampleOf(font);
    openDialog({ title: fontName(font), wide: true, body: h('div', { class: 'stapel' }, gaps(font.missing), preview(font.filename, text.slice(0, 300), signal)) });
  };
  const remove = async (font) => {
    const pages = font.used_by || [];
    const yes = await confirmDialog({
      title: `„${fontName(font)}“ löschen?`,
      text: pages.length
        ? `${usedText(pages)}. Dort erscheint der Text danach in der Standardschrift. Frühere Fassungen dieser Seiten ebenso.`
        : 'Keine Seite benutzt diese Schrift. Frühere Fassungen, die sie noch nennen, zeigen dann die Standardschrift.',
      confirm: 'Schrift löschen', busy: 'Wird gelöscht', danger: true,
      onConfirm: () => api.delete(url`/api/media/fonts/${font.filename}`),
    });
    if (yes) await reload();
  };
  const entry = (font) => h('div', { class: 'device-schrift' },
    row({ icon: 'type', title: fontName(font), text: [usedText(font.used_by || []), `${bytes(font.size)}, hochgeladen am ${date(font.uploaded_at)}`, font.missing && `Es fehlen: ${[...font.missing].join(' ')}`].filter(Boolean).join(' · ') }),
    h('div', { class: 'knopfreihe' },
      button({ label: 'Probe ansehen', icon: 'eye', small: true, onClick: () => show(font) }),
      button({ label: 'Löschen', icon: 'trash-2', small: true, onClick: () => remove(font) })));
  reload();
  return h('div', { class: 'stapel' }, list, h('div', { class: 'knopfreihe' }, button({ label: 'Schrift hochladen', icon: 'upload', onClick: async () => { if (await uploadFont({ signal })) await reload(); } })));
}
