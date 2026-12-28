// Zugangskarte zum Ausdrucken: Wer das Passwort vergisst, kommt auf keine Seite mehr. Dann hilft nur Papier oder das Display.
import { t } from '../core/sprache.js';
import { h, fill } from '../core/dom.js';
import { checkField } from '../core/fields.js';
import { button, openDialog } from '../core/ui.js';
import { wifiText } from '../pages/baukasten/qr.js';
import { ADDRESS, qrImage } from './qr.js';

const steps = [
  t('Unplug the frame, plug it back in, wait 2 minutes.'),
  t('Do the same again. The display now shows “Forgot your password?”.'),
  t('And a third time. After about 2 minutes the display shows the Wi-Fi name, the password and a code.'),
];

/** config: { ssid, password }. secret: Passwort mit aufdrucken. */
function accessCard(config, secret) {
  const line = (name, value) => h('div', null, h('dt', null, name), h('dd', null, value));
  return h('div', { class: 'zugangskarte' },
    h('h3', null, t('How to reach the frame')),
    h('div', { class: 'zugangskarte__oben' },
      secret ? qrImage(wifiText(config), t('QR code for the Wi-Fi {ssid}', { ssid: config.ssid })) : qrImage(ADDRESS, t('QR code for the address {ADDRESS}', { ADDRESS })),
      h('p', null, secret ? t('Scan it with your phone camera to join the Wi-Fi. Then open the address in your browser.') : t('First connect your phone to the Wi-Fi, then scan this code. It opens the frame’s page.'))),
    h('dl', null, line(t('Wi-Fi'), config.ssid), line(t('Password'), secret ? config.password : h('span', { class: 'zugangskarte__linie', role: 'img', aria: { label: t('to fill in') } })), line(t('Address'), ADDRESS)),
    h('h4', null, t('Can’t see the Wi-Fi?')),
    h('p', null, t('Unplug the frame once and plug it back in. The Wi-Fi is then on for 30 minutes.')),
    h('h4', null, t('Forgot your password?')),
    h('ol', null, steps.map((s) => h('li', null, s))),
    h('p', null, t('Photos and pages stay. The code is for the sign-in page, in case you have forgotten the frame’s password too.')),
    h('h4', null, t('Display broken?')),
    h('p', null, t('Unplug the frame and put its memory card into a computer. On the drive “bootfs”, create an empty file named zuruecksetzen.txt. Put the card back and plug the frame in for 5 minutes. The access details are then on the card, in the file zugang.txt.')));
}

/** Vorschau und Druck. intro: Satz darüber. */
export function openAccessCard(config, { title = t('Access card'), intro = t('Keep it behind the frame or with your papers. No printer? Take a screenshot.') } = {}) {
  const place = h('div');
  const secret = checkField({ label: t('Print the Wi-Fi password too'), value: false, hint: t('Handy, but anyone who finds the card can join the frame’s Wi-Fi. To change anything, they still need the frame’s password.'), onChange: () => draw() });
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
  return openDialog({ title, body: (d) => h('div', { class: 'stapel' }, h('p', null, intro), secret, place, h('div', { class: 'knopfreihe' }, button({ label: t('Print'), kind: 'main', icon: 'qr-code', onClick: print }), button({ label: t('Close'), onClick: () => d.close() }))) });
}
