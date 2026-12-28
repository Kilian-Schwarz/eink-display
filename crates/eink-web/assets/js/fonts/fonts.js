// Eigene Schriften: hochladen (mit Probe auf dem Display-Bild), Liste, löschen.
// Benutzt vom Editor ("Schriftart") und vom Bereich Gerät.
import { h, fill } from '../core/dom.js';
import { api, url } from '../core/api.js';
import { filePicker } from '../core/fields.js';
import { panelView, renderPage } from '../core/panel.js';
import { button, confirmDialog, load, notice, openDialog, problem as failure, row, spinner } from '../core/ui.js';
import { bytes, date } from '../core/format.js';
import { t } from '../core/sprache.js';

const MAX = 5 * 1024 * 1024;
const SAMPLE = t('The quick brown fox jumps over the lazy dog. ÄÖÜ äöü ß 0123456789');

export const fontName = (font) => font.original_name.replace(/\.(ttf|otf)$/i, '');

const gaps = (missing) => missing && notice({ kind: 'warning', title: t('This font is missing German characters'), text: t('Missing: {chars}. The frame simply leaves them out.', { chars: [...missing].join(' ') }) });

const problem = (file) => {
  if (!/\.(ttf|otf)$/i.test(file.name)) return t('Please choose a font file that ends in .ttf or .otf. Other types (for example .woff) do not work.');
  if (file.size > MAX) return t('The file is too large ({size}). A font can be 5 MB at most.', { size: bytes(file.size) });
  return null;
};

/** Zeigt den Text so, wie ihn das Display mit dieser Schrift zeichnet. */
function preview(filename, text, signal) {
  const view = panelView({ alt: t('Sample: {text}', { text }), zoom: false });
  const note = h('div', { role: 'status' }, spinner(t('Drawing sample')));
  const element = { id: 'probe', type: 'text', x: 40, y: 40, width: 720, height: 400, rotation: 0, zIndex: 1, locked: false, visible: true, properties: { content: text, fontFamily: filename, fontSize: 64, fit: 'shrink', textAlign: 'center', verticalAlign: 'middle' } };
  const draw = () => renderPage({ inline: { id: 'schriftprobe', name: 'Schriftprobe', version: 2, canvas: { width: 800, height: 480, background: '#FFFFFF' }, elements: [element] } }, { clientId: 'schriftprobe', signal })
    .then((r) => view.show(r))
    .then(() => fill(note), (e) => { if (e.kind !== 'aborted') fill(note, failure(e, { title: t('The sample is not working right now'), retry: draw })); });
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
    title: t('Upload your own font'),
    wide: true,
    body: (d) => {
      const out = h('div', { class: 'stapel', role: 'status' });
      const picker = filePicker({ label: t('Choose font file'), icon: 'upload', hint: t('TTF or OTF, 5 MB at most. Only upload fonts you are allowed to use.'), accept: '.ttf,.otf,font/ttf,font/otf', onFiles: async ([file]) => {
        const wrong = problem(file);
        if (wrong) { fill(out, notice({ kind: 'error', text: wrong })); return; }
        picker.hidden = true;
        fill(out, spinner(t('Uploading and checking')));
        const form = new FormData();
        form.append('file', file);
        try {
          const done = await api.upload('/api/media/fonts/upload', form, { signal });
          result = { filename: done.filename, original_name: file.name, used: false };
          fill(out,
            notice({ kind: 'success', text: t('“{result}” is on the frame.', { result: fontName(result) }) }),
            gaps(done.missing),
            preview(done.filename, text, signal),
            h('div', { class: 'knopfreihe' },
              use && button({ label: use, kind: 'main', onClick: () => { result.used = true; d.close(); } }),
              button({ label: use ? t('Just save') : t('Done'), kind: use ? 'plain' : 'main', onClick: () => d.close() })));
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

const usedText = (pages) => (pages.length ? t('Used on: {pages}', { pages: pages.map((p) => t('“{name}”', { name: p.name })).join(', ') }) : t('Not used on any page right now'));

/** Liste samt Hochladen und Löschen für den Bereich Gerät. */
export function fontsBody(signal) {
  const list = h('div', { class: 'stapel' });
  const reload = () => load(list, (s) => api.get('/api/media/fonts', { signal: s }), {
    signal,
    render: ({ fonts }) => (fonts.length ? h('div', { class: 'zeilenliste' }, fonts.map(entry)) : h('p', null, t('No fonts of your own yet. The built-in fonts are always there.'))),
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
      title: t('Delete “{font}”?', { font: fontName(font) }),
      text: pages.length
        ? t('{used}. The text there then appears in the default font, also in earlier versions of these pages.', { used: usedText(pages) })
        : t('No page uses this font. Earlier versions that still refer to it will then show the default font.'),
      confirm: t('Delete font'), busy: t('Deleting'), danger: true,
      onConfirm: () => api.delete(url`/api/media/fonts/${font.filename}`),
    });
    if (yes) await reload();
  };
  const entry = (font) => h('div', { class: 'device-schrift' },
    row({ icon: 'type', title: fontName(font), text: [usedText(font.used_by || []), t('{size}, uploaded on {uploaded_at}', { size: bytes(font.size), uploaded_at: date(font.uploaded_at) }), font.missing && t('Missing: {chars}', { chars: [...font.missing].join(' ') })].filter(Boolean).join(' · ') }),
    h('div', { class: 'knopfreihe' },
      button({ label: t('View sample'), icon: 'eye', small: true, onClick: () => show(font) }),
      button({ label: t('Delete'), icon: 'trash-2', small: true, onClick: () => remove(font) })));
  reload();
  return h('div', { class: 'stapel' }, list, h('div', { class: 'knopfreihe' }, button({ label: t('Upload font'), icon: 'upload', onClick: async () => { if (await uploadFont({ signal })) await reload(); } })));
}
