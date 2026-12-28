// "Zustand": das Wichtigste zuerst, jedes Problem mit nächstem Schritt.
import { t } from '../core/sprache.js';
import { h, fill } from '../core/dom.js';
import { button, card, notice, row } from '../core/ui.js';
import { can } from '../core/basis.js';
import { dayTime } from '../core/format.js';
import { freeSpace, panelName, signal, sourceProblem, uptime } from './text.js';

export function problems(s, found) {
  const list = [];
  const jump = (label, part) => button({ label, small: true, href: `#geraet/${part}` });
  if (found && found.state !== 'ready' && found.state !== 'checking') {
    list.push(notice({ kind: 'warning', title: found.state === 'unsupported' ? t('This display is not supported') : found.state === 'no_hardware' ? t('No display found') : t('The display is not set up yet'), text: can('POST /api/panel/choose') ? t('Until then the old picture stays.') : t('Until then the old picture stays. You can only set it up at home.'), actions: can('POST /api/panel/choose') && jump(t('Go to display'), 'display') }));
  } else if (s.panel.state === 'error') {
    list.push(notice({ kind: 'error', title: t('The display is not responding'), text: t('Turn the frame off and check that the flat cable to the display is firmly seated. The frame also tries again by itself.') }));
  }
  if (!s.clock.synced && s.offline) list.push(notice({ kind: 'warning', title: t('The frame does not know the time yet'), text: t('Your device is sending it right now. If this message stays, check the time on your device and reload the page.') }));
  else if (!s.clock.synced) list.push(notice({ kind: 'warning', title: t('The frame does not know the time yet'), text: t('It gets the time from the internet. Check whether your router is online. Until then the picture stays as it is.') }));
  for (const src of s.sources.filter((x) => !s.offline && ( x.failing_since || x.error))) list.push(notice({ kind: 'warning', text: sourceProblem(src) }));
  if (s.storage.free_mb < 200) list.push(notice({ kind: 'warning', title: t('Storage is almost full'), text: t('Only {free_mb} left. Delete photos and empty the trash.', { free_mb: freeSpace(s.storage.free_mb) }), actions: button({ label: t('Go to photos'), small: true, href: '#fotos' }) }));
  if (['pace', 'near', 'reached'].includes(s.wear.forecast.level)) list.push(notice({ kind: 'warning', text: t('The display is under heavy use.'), actions: jump(t('View|verb'), 'display') }));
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
      list.length ? list : notice({ kind: 'success', title: t('All is well'), text: s.shown?.since ? t('Last picture change: {since}.', { since: dayTime(s.shown.since) }) : undefined }),
      card(h('div', { class: 'zeilenliste' },
        row({ icon: online || s.net.mode === 'unmanaged' ? 'wifi' : 'wifi-off', title: s.offline ? t('Own hotspot, without internet') : s.net.mode === 'unmanaged' ? t('Name: {name}', { name: s.net.name }) : online ? (s.net.ssid ? t('Wi-Fi “{ssid}”', { ssid: s.net.ssid }) : t('On Wi-Fi')) : t('Not on Wi-Fi'), text: [signal(s.net.signal), s.net.ip && (signal(s.net.signal) ? t('address {ip}{net}', { ip: s.net.ip, net: port(s.net) }) : t('Address {ip}{net}', { ip: s.net.ip, net: port(s.net) }))].filter(Boolean).join(', ') || undefined }),
        name && row({ icon: 'monitor', title: t('Display|panel'), text: name }),
        row({ icon: 'folder', title: t('{free_mb} of storage free', { free_mb: freeSpace(s.storage.free_mb) }) }),
        row({ icon: 'info', title: t('Version {version}', { version: s.version }), text: t('Running for {uptime_s}', { uptime_s: uptime(s.uptime_s) }) }))));
  };
  return el;
}
