// Seiten mit dem Passwort eines WLANs verlassen das Haus nicht.
import { button, emptyState } from '../core/ui.js';
import { backToList } from './back.js';

export const HOME_PAGE = 'Nur zu Hause bearbeitbar';
export function homeOnly(ctx, design) {
  ctx.setHeader({ title: design.name || 'Seite', back: backToList(ctx) });
  return emptyState({ icon: 'house', title: 'Diese Seite änderst du nur zu Hause', text: 'Auf ihr steht dein WLAN-Passwort. Darum bleibt ihr Inhalt in deinem WLAN. Zeigen kannst du sie auch von hier.', action: button({ label: 'Alle Seiten', kind: 'main', href: ctx.link('seiten') }) });
}
