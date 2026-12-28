// Abgestimmte Stile. Grundwerte sind für Schwarz-Weiß entworfen, color gilt nur auf Farbdisplays (properties.onColor).
import { t } from '../../core/sprache.js';
const RED = '#FF0000'; const YELLOW = '#FFFF00'; const GREEN = '#00FF00'; const BLUE = '#0000FF'; const BLACK = '#000000'; const WHITE = '#FFFFFF'; const GREY = '#AAAAAA';
/**
 * ground   Seitengrund, groundColor auf Farbe
 * plates   je Feld eine Fläche: null = keine, sonst { fill, ink, color, inkColor } der Reihe nach; Fotofelder nie
 * line     'linie' | 'doppelt' | 'strichel' | 'karte' | 'keine'
 * font, title, ink, accent (Farbe der Überschriften und Linien auf Farbdisplays)
 */
export const STYLES = {
  klar: { name: t('Clear|style'), about: t('White, thin lines'), ground: WHITE, ink: BLACK, line: 'linie', accent: BLUE, pad: 22, bold: true },
  plakat: { name: t('Poster|style'), about: t('Bold blocks'), ground: WHITE, ink: BLACK, line: 'keine', accent: RED, pad: 24, bold: true, font: 'Eink Rund', plates: [{ fill: BLACK, ink: WHITE, color: BLUE, inkColor: WHITE }, { fill: WHITE, ink: BLACK, color: YELLOW, inkColor: BLACK }, { fill: BLACK, ink: WHITE, color: RED, inkColor: WHITE }] },
  zeitung: { name: t('Newspaper|style'), about: t('Serifs, fine double lines'), ground: WHITE, ink: BLACK, line: 'doppelt', accent: RED, pad: 24, bold: true, font: 'Times New Roman' },
  nacht: { name: t('Night|style'), about: t('White on black'), ground: BLACK, ink: WHITE, line: 'linie', accent: YELLOW, pad: 22, bold: true },
  karten: { name: t('Cards|style'), about: t('Round cards on gray'), ground: GREY, groundColor: BLUE, ink: BLACK, line: 'karte', accent: BLUE, pad: 28, bold: true, font: 'Eink Rund' },
  persoenlich: { name: t('Handmade'), about: t('Handwriting and dashed lines'), ground: WHITE, ink: BLACK, line: 'strichel', accent: RED, pad: 24, bold: false, font: 'Eink Handschrift', title: 'Eink Schmuck', bigger: 1.14, photoFrame: true },
};
export const styleOf = (id) => STYLES[id] || STYLES.klar;
