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
export function photoSource({ onFiles, signal, label = 'Fotos auswählen', hint, kind = 'main' }) {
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
        opener('Aus der Galerie', 'images', `knopf--${kind}`, { accept: accept(), multiple: true }),
        opener('Foto aufnehmen', 'camera', 'knopf--plain', { accept: 'image/*', capture: 'environment' })),
      h('p', { class: 'feld__hinweis' }, hint || 'Du kannst viele Fotos auf einmal auswählen.', isIOS() && ' Tippe im Menü auf „Fotomediathek“.'),
      h('div', null, opener('Aus Dateien', 'folder', 'knopf--quiet knopf--klein', { accept: ANY, multiple: true })), says);
    return el;
  }
  el.append(...opener(label, 'image-plus', `knopf--${kind}`, { accept: accept(), multiple: true }),
    h('p', { class: 'feld__hinweis' }, hint && `${hint} `, `Oder zieh Fotos hierher${isMac() ? ', auch aus der App „Fotos“,' : ''} oder füge sie mit ${isMac() ? 'Cmd+V' : 'Strg+V'} ein.`), says);
  if (isMac() && !tipClosed()) {
    const tip = h('div', { class: 'fotoquelle__tipp' }, icon('info', { size: 20 }), h('p', null, 'Deine Mediathek findest du auch im Auswahlfenster: links in der Seitenleiste unter „Medien“ auf „Fotos“ klicken.'),
      iconButton({ label: 'Hinweis ausblenden', icon: 'x', onClick: () => { tip.remove(); try { localStorage.setItem(TIP, '1'); } catch { /* kommt eben wieder */ } el.querySelector('button').focus(); } }));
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
    else missing('Von dort gibt der Browser das Foto nicht weiter. Kopiere es und füge es hier ein, oder nimm den Knopf.');
  });
  on('paste', (e) => {
    if (!mine()) return;
    const files = [...(e.clipboardData?.files || [])];
    const typing = e.target instanceof Element && e.target.closest('input:not([type=checkbox]):not([type=radio]), textarea, [contenteditable]');
    if (files.length) { e.preventDefault(); take(files); } else if (!typing) missing('In der Zwischenablage ist kein Foto. Kopiere erst ein Foto und füge es dann hier ein.');
  });
  return el;
}
