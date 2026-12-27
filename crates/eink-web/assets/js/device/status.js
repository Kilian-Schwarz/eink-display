// "Zustand": das Wichtigste zuerst, jedes Problem mit nächstem Schritt.
import { h, fill } from '../core/dom.js';
import { button, card, notice, row } from '../core/ui.js';
import { can } from '../core/basis.js';
import { dayTime } from '../core/format.js';
import { freeSpace, panelName, signal, sourceProblem, uptime } from './text.js';

export function problems(s, found) {
  const list = [];
  const jump = (label, part) => button({ label, small: true, href: `#geraet/${part}` });
  if (found && found.state !== 'ready' && found.state !== 'checking') {
    list.push(notice({ kind: 'warning', title: found.state === 'unsupported' ? 'Dieses Display wird nicht unterstützt' : found.state === 'no_hardware' ? 'Kein Display gefunden' : 'Das Display ist noch nicht eingerichtet', text: `Solange bleibt das alte Bild stehen.${can('POST /api/panel/choose') ? '' : ' Einrichten kannst du es nur zu Hause.'}`, actions: can('POST /api/panel/choose') && jump('Zum Display', 'display') }));
  } else if (s.panel.state === 'error') {
    list.push(notice({ kind: 'error', title: 'Das Display antwortet nicht', text: 'Schalte den Rahmen aus und prüfe, ob das flache Kabel zum Display fest sitzt. Er versucht es auch von selbst noch einmal.' }));
  }
  if (!s.clock.synced && s.offline) list.push(notice({ kind: 'warning', title: 'Der Rahmen kennt die Uhrzeit noch nicht', text: 'Dein Gerät schickt sie ihm gerade. Bleibt dieser Hinweis stehen, prüfe die Uhrzeit deines Geräts und lade die Seite neu.' }));
  else if (!s.clock.synced) list.push(notice({ kind: 'warning', title: 'Der Rahmen kennt die Uhrzeit noch nicht', text: 'Er holt sie aus dem Internet. Prüfe, ob dein Router Internet hat. Bis dahin bleibt das Bild stehen.' }));
  for (const src of s.sources.filter((x) => !s.offline && ( x.failing_since || x.error))) list.push(notice({ kind: 'warning', text: sourceProblem(src) }));
  if (s.storage.free_mb < 200) list.push(notice({ kind: 'warning', title: 'Der Speicher ist fast voll', text: `Noch ${freeSpace(s.storage.free_mb)} frei. Lösche Fotos und leere den Papierkorb.`, actions: button({ label: 'Zu den Fotos', small: true, href: '#fotos' }) }));
  if (['pace', 'near', 'reached'].includes(s.wear.forecast.level)) list.push(notice({ kind: 'warning', text: 'Das Display wird stark beansprucht.', actions: jump('Ansehen', 'display') }));
  for (const text of s.problems || []) list.push(notice({ kind: 'warning', text }));
  return list;
}

/** Läuft der Rahmen nicht auf Port 80, gehört der Port zur Adresse. Über Umwege (Fernzugriff) ist er unbekannt. */
const port = (net) => (location.port && (location.hostname === net.ip || location.hostname.endsWith('.local')) ? `:${location.port}` : '');

export function statusBlock(found) {
  const el = h('div', { class: 'stapel' });
  el.update = (s, panel = found) => {
    found = panel;
    const list = problems(s, found);
    const online = s.net.mode === 'online';
    const name = found?.state === 'ready' ? panelName(found.display_type) : null;
    fill(el,
      list.length ? list : notice({ kind: 'success', title: 'Alles in Ordnung', text: s.shown?.since ? `Zuletzt umgeschaltet: ${dayTime(s.shown.since)}.` : undefined }),
      card(h('div', { class: 'zeilenliste' },
        row({ icon: online || s.net.mode === 'unmanaged' ? 'wifi' : 'wifi-off', title: s.offline ? 'Eigener Hotspot, ohne Internet' : s.net.mode === 'unmanaged' ? `Name: ${s.net.name}` : online ? (s.net.ssid ? `WLAN „${s.net.ssid}“` : 'Im WLAN') : 'Nicht im WLAN', text: [signal(s.net.signal), s.net.ip && `Adresse ${s.net.ip}${port(s.net)}`].filter(Boolean).join(', ') || undefined }),
        name && row({ icon: 'monitor', title: 'Display', text: name }),
        row({ icon: 'folder', title: `${freeSpace(s.storage.free_mb)} Speicher frei` }),
        row({ icon: 'info', title: `Version ${s.version}`, text: `Läuft seit ${uptime(s.uptime_s)}` }))));
  };
  return el;
}
