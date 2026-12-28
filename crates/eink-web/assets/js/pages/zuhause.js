// Seiten mit dem Passwort eines WLANs verlassen das Haus nicht.
import { button, emptyState } from '../core/ui.js';
import { backToList } from './back.js';
import { t } from '../core/sprache.js';

export const HOME_PAGE = t('Can only be edited at home');
export function homeOnly(ctx, design) {
  ctx.setHeader({ title: design.name || t('Page'), back: backToList(ctx) });
  return emptyState({ icon: 'house', title: t('You can only change this page at home'), text: t('It contains your Wi-Fi password, so its content stays in your home network. You can still show it from here.'), action: button({ label: t('All pages'), kind: 'main', href: ctx.link('seiten') }) });
}
