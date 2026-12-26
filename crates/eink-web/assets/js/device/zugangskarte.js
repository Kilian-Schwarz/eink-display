// Zugangskarte zum Ausdrucken: Wer das Passwort vergisst, kommt auf keine Seite mehr. Dann hilft nur Papier oder das Display.
import { h, fill } from '../core/dom.js';
import { checkField } from '../core/fields.js';
import { button, openDialog } from '../core/ui.js';
import { wifiText } from '../pages/baukasten/qr.js';
import { ADDRESS, qrImage } from './qr.js';

const steps = [
  'Stecker ziehen, wieder einstecken, 2 Minuten warten.',
  'Noch einmal genauso. Das Display zeigt jetzt „Passwort vergessen?“.',
  'Ein drittes Mal. Nach etwa 2 Minuten stehen WLAN-Name, Passwort und ein Code auf dem Display.',
];

/** config: { ssid, password }. secret: Passwort mit aufdrucken. */
function accessCard(config, secret) {
  const line = (name, value) => h('div', null, h('dt', null, name), h('dd', null, value));
  return h('div', { class: 'zugangskarte' },
    h('h3', null, 'So kommst du an den Bilderrahmen'),
    h('div', { class: 'zugangskarte__oben' },
      secret ? qrImage(wifiText(config), `QR-Code für das WLAN ${config.ssid}`) : qrImage(ADDRESS, `QR-Code für die Adresse ${ADDRESS}`),
      h('p', null, secret ? 'Mit der Handykamera scannen, verbindet mit dem WLAN. Danach die Adresse im Browser öffnen.' : 'Erst das Handy mit dem WLAN verbinden, dann diesen Code scannen. Er öffnet die Seite des Rahmens.')),
    h('dl', null, line('WLAN', config.ssid), line('Passwort', secret ? config.password : h('span', { class: 'zugangskarte__linie', role: 'img', aria: { label: 'zum Eintragen' } })), line('Adresse', ADDRESS)),
    h('h4', null, 'WLAN nicht zu sehen?'),
    h('p', null, 'Stecker einmal ziehen und wieder einstecken. Dann ist es 30 Minuten lang an.'),
    h('h4', null, 'Passwort vergessen?'),
    h('ol', null, steps.map((s) => h('li', null, s))),
    h('p', null, 'Fotos und Seiten bleiben. Der Code ist für die Anmeldeseite, falls du auch das Passwort des Rahmens nicht mehr weißt.'),
    h('h4', null, 'Display kaputt?'),
    h('p', null, 'Rahmen ausstecken, Speicherkarte in einen Computer stecken. Im Laufwerk „bootfs“ eine leere Datei zuruecksetzen.txt anlegen. Karte zurück in den Rahmen, 5 Minuten einstecken. Danach steht der Zugang auf der Karte in der Datei zugang.txt.'));
}

/** Vorschau und Druck. intro: Satz darüber. */
export function openAccessCard(config, { title = 'Zugangskarte', intro = 'Leg sie hinter den Rahmen oder zu deinen Unterlagen. Ohne Drucker: Mach ein Bildschirmfoto.' } = {}) {
  const place = h('div');
  const secret = checkField({ label: 'WLAN-Passwort mit aufdrucken', value: false, hint: 'Praktisch, aber wer die Karte findet, kommt ins WLAN des Rahmens. Zum Ändern braucht er trotzdem das Passwort des Rahmens.', onChange: () => draw() });
  const draw = () => fill(place, accessCard(config, secret.value));
  draw();
  const print = () => {
    const sheet = h('div', { class: 'druckblatt' }, accessCard(config, secret.value));
    document.body.append(sheet);
    document.documentElement.classList.add('druckt-karte');
    const done = () => { sheet.remove(); document.documentElement.classList.remove('druckt-karte'); };
    addEventListener('afterprint', done, { once: true });
    window.print();
    // Manche Handys melden das Ende nicht. Das Blatt ist am Bildschirm unsichtbar.
    setTimeout(done, 120000);
  };
  return openDialog({ title, body: (d) => h('div', { class: 'stapel' }, h('p', null, intro), secret, place, h('div', { class: 'knopfreihe' }, button({ label: 'Drucken', kind: 'main', icon: 'qr-code', onClick: print }), button({ label: 'Schließen', onClick: () => d.close() }))) });
}
