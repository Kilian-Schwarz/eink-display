// Übersicht unter „Gerät“: eine Zeile je Abschnitt mit dem, was gerade gilt. Reine Funktionen.
import { lang, t } from '../core/sprache.js';
import { peopleText } from '../core/people.js';
import { panelName, signal } from './text.js';
import { joined } from './times.js';

/** Reihenfolge und Gruppen. Was es an diesem Rahmen nicht gibt, fehlt einfach. */
export const GROUPS = [
  [t('Picture and times'), ['ruhezeit', 'display', 'name', 'sprache']],
  [t('Connection and access'), ['wlan', 'zentrale', 'passwort', 'rahmen']],
  [t('Content|group'), ['geburtstage', 'kalender', 'muell', 'homeassistant', 'schriften']],
  [t('Maintenance'), ['update', 'sicherung', 'speicher', 'energie', 'zustand', 'neustart', 'zuruecksetzen', 'lizenzen']],
  [t('Advanced'), ['unterwegs']],
];

const BUSY = ['downloading', 'verifying', 'installing', 'restarting'];
export function updateText(u, auto, offline) {
  if (offline) return t('Version {current}', { current: u.current });
  if (BUSY.includes(u.state)) return t('Installing now');
  if (u.state === 'failed') return t('Did not work, version {current} keeps running', { current: u.current });
  if (u.available) return t('Version {available} is available', { available: u.available });
  return auto ? t('Version {current}, new versions install at night', { current: u.current }) : t('Version {current}, you install new versions yourself', { current: u.current });
}
export function wifiText({ offline, net }) {
  if (offline) return t('Own hotspot, without internet');
  if (net.mode === 'unmanaged') return t('Connected');
  if (net.mode !== 'online') return t('Not connected');
  return [net.ssid ? t('Connected to “{ssid}”', { ssid: net.ssid }) : t('Connected'), signal(net.signal)].filter(Boolean).join(', ');
}
export function framesText(f) {
  if (f?.pairing) return t('Connecting is not finished yet');
  if (!f?.peers) return t('Not available right now');
  const leader = f.peers.find((p) => p.mode === 'follow' && !p.paused);
  if (leader) return t('Follows {name}', { name: leader.card.name });
  return f.peers.length ? t('Connected to {names}', { names: joined(f.peers.map((p) => t('“{name}”', { name: p.card.name }))) }) : t('None connected yet');
}
const LANGUAGES = { de: 'Deutsch', en: 'English' };
const languageText = (display) => (!display || display === lang ? LANGUAGES[lang] : t('Here {here}, on the display {there}', { here: LANGUAGES[lang], there: LANGUAGES[display] }));
/** Zeilen, die sich aus gespeicherten Werten (saved) und dem Zustand ergeben. */
export function states({ status, saved, panel, update, frames, people, passwordSet }) {
  const found = panel && panel.state !== 'ready' ? (panel.state === 'checking' ? t('Checking') : t('Not set up yet')) : panel ? panelName(panel.display_type) : t('Type and wear');
  return {
    ruhezeit: saved.sleep ? t('Rests at night from {from} to {to}', { from: saved.sleep.from, to: saved.sleep.to }) : t('No night rest'),
    display: status.panel.state === 'error' ? t('Not responding') : found,
    name: `${saved.device_name}, ${saved.place ? saved.place.name : t('no place chosen yet')}`,
    sprache: languageText(saved.language),
    wlan: wifiText(status),
    passwort: passwordSet ? t('Set|password') : t('Not set yet'),
    rahmen: framesText(frames),
    geburtstage: peopleText(people),
    ...(update && { update: updateText(update, saved.auto_update, status.offline) }),
  };
}
