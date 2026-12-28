// The switch names the other language in that language, so everyone can read it.
import { h } from './dom.js';
import { chooseLanguage, lang } from './sprache.js';

export function languageButton() {
  const [other, name] = lang === 'en' ? ['de', 'Deutsch'] : ['en', 'English'];
  return h('button', { class: 'knopf knopf--quiet knopf--klein', type: 'button', lang: other, on: { click: () => chooseLanguage(other) } }, name);
}
