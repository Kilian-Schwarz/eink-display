// Auswahl unter eink.local, wenn es zu Hause mehrere Rahmen gibt. Die Seite kommt schon unter dem eigenen Namen des Rahmens,
// der gerade antwortet, und verlinkt nur: Angemeldet ist man je Rahmen.
import { api } from './api.js';
import { h, fill } from './dom.js';
import { watchNearby, withOwn } from './nearby.js';
import { languageButton } from './sprachwahl.js';
import { watchKeyboard } from './tastatur.js';
import { row, spinner } from './ui.js';

const area = document.getElementById('auswahl');
/** Zu diesem Rahmen, wie ohne Auswahl. */
const enter = () => location.replace(`/${location.hash}`);

async function choose() {
  const { name } = await api.get('/api/auth/status', { session: false }).catch(() => ({}));
  const list = h('nav', { class: 'zeilenliste', aria: { labelledby: 'titel' } });
  // Meist kommt die Antwort sofort.
  const slow = setTimeout(() => fill(area, spinner()), 1000);
  let others = 0;
  await watchNearby((_, frames) => {
    others = frames.length;
    if (!others) return;
    clearTimeout(slow);
    fill(list, withOwn({ name, url: '/' }, frames).map((f) => row({ title: f.name, text: f.address, href: f.url })));
    if (!list.isConnected) { fill(area, list); area.after(languageButton()); }
  });
  // Doch nur einer da: nichts zu wählen.
  if (!others) enter();
}

// eink.local/#fotos: Der Teil nach # erreicht den Rahmen nicht, das Ziel steht aber fest.
if (location.hash) enter(); else { watchKeyboard(); choose(); }
