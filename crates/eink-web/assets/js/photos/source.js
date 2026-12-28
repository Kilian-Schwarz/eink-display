// Fotos vom Gerät holen: Galerie, Kamera, Dateien, Ziehen und Einfügen. Der eine Weg für Fotos, Alben, Diashow und Seiten.
//
// Eine Webseite darf die Mediathek nicht selbst durchblättern, sie kann nur die Auswahl des Systems öffnen. Welche, entscheidet `accept`:
// - Android (Chromium, ui/base/SelectFileDialog.java): Die Fotoauswahl kommt nur, wenn JEDER Eintrag mit "image/" beginnt. Endungen
//   wie ".heic" übersetzt Android selbst; kennt es eine nicht, öffnet sich stattdessen die Dateiliste. Darum dort genau "image/*".
// - iPhone, iPad (WebKit, WKFileUploadPanel.mm): Jede Bildart führt zum Menü "Fotomediathek, Foto aufnehmen, Datei auswählen".
//   Ohne "image/*" in der Liste kommen HEIC-Fotos als JPEG an.
// - `capture` öffnet auf beiden gleich die Kamera; eine Art, die kein Bild ist, überall die Dateiliste.
import { h, icon } from '../core/dom.js';
import { iconButton, notice } from '../core/ui.js';
import { isIOS } from './prepare.js';
import { t } from '../core/sprache.js';

const ANY = 'application/octet-stream';
const TIP = 'eink:fotos-tipp-zu';
export const isAndroid = () => /Android/.test(navigator.userAgent);
const isMac = () => /Mac/.test(navigator.platform) && !isIOS();
/** Telefon oder Tablet: Dort gibt es eine Galerie und eine Kamera, aber kein Ziehen. */
export const isHandheld = () => isIOS() || isAndroid() || matchMedia('(pointer: coarse)').matches;
export const accept = () => (isIOS() ? 'image/jpeg,image/png' : isHandheld() ? 'image/*' : 'image/*,.heic,.heif');

const tipClosed = () => { try { return !!localStorage.getItem(TIP); } catch { return false; } };

/**
 * photoSource({ onFiles, signal, label, hint, kind }): Knöpfe zum Hinzufügen. onFiles(Datei[]) läuft je Auswahl.
 * label gilt am Computer; am Handy heißen die Knöpfe nach der Quelle. signal beendet Ziehen und Einfügen.
 */
export function photoSource({ onFiles, signal, label = t('Choose photos'), hint, kind = 'main' }) {
  const says = h('div', { role: 'status' });
  const take = (files) => { says.replaceChildren(); if (files.length) onFiles(files); };
  const opener = (text, symbol, look, attrs) => {
    const input = h('input', { type: 'file', hidden: true, ...attrs, on: { change: () => { const files = [...input.files]; input.value = ''; take(files); } } });
    return [h('button', { class: `knopf ${look}`, type: 'button', on: { click: () => input.click() } }, icon(symbol, { size: 20 }), text), input];
  };
  const handheld = isHandheld();
  const el = h('div', { class: 'ablegen fotoquelle' });
  if (handheld) {
    el.append(
      h('div', { class: 'fotoquelle__knoepfe' },
        opener(t('From gallery'), 'images', `knopf--${kind}`, { accept: accept(), multiple: true }),
        opener(t('Take a photo'), 'camera', 'knopf--plain', { accept: 'image/*', capture: 'environment' })),
      h('p', { class: 'feld__hinweis' }, hint || t('You can select many photos at once.'), isIOS() && t(' Tap “Photo Library” in the menu.')),
      h('div', null, opener(t('From files'), 'folder', 'knopf--quiet knopf--klein', { accept: ANY, multiple: true })), says);
    return el;
  }
  el.append(...opener(label, 'image-plus', `knopf--${kind}`, { accept: accept(), multiple: true }),
    h('p', { class: 'feld__hinweis' }, hint && `${hint} `, isMac() ? t('Or drag photos here, even from the Photos app, or paste them with Cmd+V.') : t('Or drag photos here or paste them with Ctrl+V.')), says);
  if (isMac() && !tipClosed()) {
    const tip = h('div', { class: 'fotoquelle__tipp' }, icon('info', { size: 20 }), h('p', null, t('You’ll also find your library in the file window: click “Photos” under “Media” in the sidebar.')),
      iconButton({ label: t('Hide tip'), icon: 'x', onClick: () => { tip.remove(); try { localStorage.setItem(TIP, '1'); } catch { /* kommt eben wieder */ } el.querySelector('button').focus(); } }));
    el.append(tip);
  }

  // Ziehen und Einfügen gelten für die ganze Seite: Daneben losgelassen, würde der Browser das Foto sonst statt der Seite öffnen.
  const mine = () => { if (!el.isConnected) return false; const top = [...document.querySelectorAll('dialog[open]')].pop(); return !top || top.contains(el); };
  const missing = (text) => says.replaceChildren(notice({ kind: 'warning', text }));
  let inside = false;
  let depth = 0;
  const mark = (on) => { if (!on) depth = 0; el.classList.toggle('ablegen--ziel', on); };
  const outer = (e) => !inside && mine() && [...(e.dataTransfer?.types || [])].some((t) => t === 'Files' || t === 'text/uri-list');
  const on = (name, run) => document.addEventListener(name, run, { signal });
  on('dragstart', () => { inside = true; });
  on('dragend', () => { inside = false; });
  on('dragenter', (e) => { if (outer(e)) { e.preventDefault(); depth++; mark(true); } });
  on('dragover', (e) => { if (outer(e)) { e.preventDefault(); e.dataTransfer.dropEffect = 'copy'; } });
  on('dragleave', (e) => { if (outer(e) && --depth <= 0) mark(false); });
  on('drop', (e) => {
    if (!outer(e)) return;
    e.preventDefault();
    mark(false);
    const files = [...e.dataTransfer.files];
    if (files.length) take(files);
    else missing(t('The browser can’t get the photo from there. Copy it and paste it here, or use the button.'));
  });
  on('paste', (e) => {
    if (!mine()) return;
    const files = [...(e.clipboardData?.files || [])];
    const typing = e.target instanceof Element && e.target.closest('input:not([type=checkbox]):not([type=radio]), textarea, [contenteditable]');
    if (files.length) { e.preventDefault(); take(files); } else if (!typing) missing(t('There’s no photo on the clipboard. Copy a photo first, then paste it here.'));
  });
  return el;
}
