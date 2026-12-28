// What build.rs does with the pages and dictionaries, for the development servers.
// ?sprache=xx shows the pseudo language: every translated sentence in brackets and longer. Text without brackets is not translated yet.
import { readFileSync, readdirSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';

export function table(dirs) {
  const all = {};
  for (const dir of dirs) for (const name of readdirSync(dir).filter((n) => n.endsWith('.json'))) Object.assign(all, JSON.parse(readFileSync(join(dir, name), 'utf8')));
  return all;
}
const plain = (key) => key.replace(/\|[^|]*$/, '');
const longer = (s) => `[${s}${'~'.repeat(Math.ceil(s.length * 0.3))}]`;
const pseudo = (words) => Object.fromEntries(Object.keys(words).map((k) => [k, k.includes(' || ') ? k.split(' || ').map(longer) : longer(plain(k))]));
export const script = (dirs, lang) => `globalThis.texteDe = ${JSON.stringify(lang === 'xx' ? pseudo(table(dirs)) : table(dirs))};\n`;

/** Same order as eink-tunnel/src/sprache.rs, in short. */
export function langOf(req) {
  const asked = new URL(req.url, 'http://x').searchParams.get('sprache');
  const kept = /(?:^|; *)eink_sprache=(de|en|xx)/.exec(req.headers.cookie || '')?.[1];
  const accept = (req.headers['accept-language'] || '').split(',').map((p) => p.trim().slice(0, 2)).filter((x) => /^[a-z]/.test(x));
  const lang = (/^(de|en|xx)$/.test(asked || '') && asked) || kept || (accept.length ? accept.find((x) => x === 'de' || x === 'en') || 'en' : 'de');
  return { lang, keep: asked || kept ? { 'Set-Cookie': `eink_sprache=${lang}; Path=/; Max-Age=31536000; SameSite=Lax` } : {} };
}
export async function page(path, { lang }, dirs = [join(path, '../texte/de')]) {
  const html = await readFile(path, 'utf8');
  const words = lang === 'en' ? {} : table(dirs);
  return html.replace(/\[\[(.+?)\]\]/g, (_, key) => (lang === 'en' ? plain(key) : lang === 'xx' ? longer(plain(key)) : words[key] ?? plain(key)))
    .replace('<html lang="en"', `<html lang="${lang === 'en' ? 'en' : 'de'}" data-display="de"`);
}
