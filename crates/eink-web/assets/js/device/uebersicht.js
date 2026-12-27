// Übersicht unter „Gerät“: eine Zeile je Abschnitt mit dem, was gerade gilt. Reine Funktionen.
import { peopleText } from '../core/people.js';
import { panelName, signal } from './text.js';

/** Reihenfolge und Gruppen. Was es an diesem Rahmen nicht gibt, fehlt einfach. */
export const GROUPS = [
  ['Bild und Zeiten', ['ruhezeit', 'display', 'name']],
  ['Verbindung und Zugang', ['wlan', 'zentrale', 'passwort', 'rahmen', 'unterwegs']],
  ['Inhalte', ['geburtstage', 'kalender', 'muell', 'homeassistant', 'schriften']],
  ['Wartung', ['update', 'sicherung', 'speicher', 'energie', 'zustand', 'neustart', 'zuruecksetzen', 'lizenzen']],
];

const BUSY = ['downloading', 'verifying', 'installing', 'restarting'];
export function updateText(u, auto, offline) {
  if (offline) return `Version ${u.current}`;
  if (BUSY.includes(u.state)) return 'Wird gerade eingespielt';
  if (u.state === 'failed') return `Hat nicht geklappt, Version ${u.current} läuft weiter`;
  if (u.available) return `Version ${u.available} ist verfügbar`;
  return `Version ${u.current}, Neues ${auto ? 'kommt nachts von selbst' : 'spielst du selbst ein'}`;
}
export function wifiText({ offline, net }) {
  if (offline) return 'Eigener Hotspot, ohne Internet';
  if (net.mode === 'unmanaged') return 'Verbunden';
  if (net.mode !== 'online') return 'Nicht verbunden';
  return [net.ssid ? `Verbunden mit „${net.ssid}“` : 'Verbunden', signal(net.signal)].filter(Boolean).join(', ');
}
export function framesText(f) {
  if (f?.pairing) return 'Das Verbinden ist noch nicht fertig';
  if (!f?.peers) return 'Gerade nicht zu erfahren';
  return f.peers.length ? `Verbunden mit ${f.peers.map((p) => `„${p.card.name}“`).join(' und ')}` : 'Noch keiner verbunden';
}
/** Zeilen, die sich aus gespeicherten Werten (saved) und dem Zustand ergeben. */
export function states({ status, saved, panel, update, frames, people, passwordSet }) {
  const found = panel && panel.state !== 'ready' ? (panel.state === 'checking' ? 'Wird geprüft' : 'Noch nicht eingerichtet') : panel ? panelName(panel.display_type) : 'Art und Beanspruchung';
  return {
    ruhezeit: saved.sleep ? `Nachts Ruhe von ${saved.sleep.from} bis ${saved.sleep.to} Uhr` : 'Ohne Nachtruhe',
    display: status.panel.state === 'error' ? 'Antwortet nicht' : found,
    name: `${saved.device_name}, ${saved.place ? saved.place.name : 'noch kein Ort gewählt'}`,
    wlan: wifiText(status),
    passwort: passwordSet ? 'Festgelegt' : 'Noch keins festgelegt',
    rahmen: framesText(frames),
    geburtstage: peopleText(people),
    ...(update && { update: updateText(update, saved.auto_update, status.offline) }),
  };
}
