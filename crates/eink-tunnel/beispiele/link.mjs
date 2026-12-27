// Rechnet beispiele/link.json mit WebCrypto nach, wie es das Portal tut.
// Aufruf: node beispiele/link.mjs
import { readFileSync } from 'node:fs';
const { subtle } = globalThis.crypto;
const utf8 = (s) => new TextEncoder().encode(s);
const hex = (b) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, '0')).join('');

export async function ableiten(geheimnis, zweck) {
  const key = await subtle.importKey('raw', geheimnis, 'HKDF', false, ['deriveBits']);
  return new Uint8Array(await subtle.deriveBits({ name: 'HKDF', hash: 'SHA-256', salt: new Uint8Array(), info: utf8(zweck) }, key, 256));
}

export async function belegen(vertrauen, inhalt) {
  const key = await subtle.importKey('raw', vertrauen, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return { inhalt, beweis: hex(await subtle.sign('HMAC', key, utf8('eink browser v1\0' + inhalt))) };
}

const soll = JSON.parse(readFileSync(new URL('./link.json', import.meta.url)));
const geheimnis = Buffer.from(soll.adresse.split('#1.')[1], 'base64url');
const karte = await ableiten(geheimnis, 'eink server v1');
const vertrauen = await ableiten(geheimnis, 'eink rahmen v1\0ab');
const ist = {
  adresse: soll.adresse, karte: hex(karte), pruefsumme: hex(await subtle.digest('SHA-256', karte)),
  vertrauen: hex(vertrauen), beweis: (await belegen(vertrauen, '{}')).beweis,
};
for (const k in ist) if (ist[k] !== soll[k]) { console.error('falsch:', k, ist[k], soll[k]); process.exitCode = 1; }
if (!process.exitCode) console.log('gleich');
