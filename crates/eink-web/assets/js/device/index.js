// Bereich "Gerät": Häufiges offen, Seltenes eingeklappt.
// #geraet/<abschnitt> springt markiert hin: zustand, ruhezeit, name, wlan, display, rahmen, passwort,
// unterwegs, zentrale, homeassistant, schriften, speicher, energie, update, sicherung, neustart, zuruecksetzen.
// Kommt die Seite über die Zentrale, fehlen die Abschnitte in HOME_ONLY; ihre Links führen zum Satz #geraet/zuhause.
import { h, fill, reducedMotion } from '../core/dom.js';
import { api, ApiError, isAway } from '../core/api.js';
import { disclosure, emptyState, load, notice, saveBar, section, skeleton } from '../core/ui.js';
import { bytes } from '../core/format.js';
import { clockHint } from '../core/seconds.js';
import { onStatus, setStatus } from '../core/status.js';
import { statusBlock } from './status.js';
import { draftValue, saveDraft, sleepSection, peopleSection, placeSection, wifiSection } from './general.js';
import { displaySection } from './display.js';
import { passwordSection, hassForm } from './access.js';
import { fontsBody } from '../fonts/fonts.js';
import { storageBody } from './storage.js';
import { energyBody } from './energy.js';
import { remoteBody } from './remote.js';
import { hotspotSection } from './hotspot.js';
import { offlineNote } from '../core/offline.js';
import { zentraleBody } from './zentrale.js';
import { framesSection, loadFrames } from './frames.js';
import { updateBody, backupBody, powerBody, resetBody } from './maintenance.js';

const HOME_ONLY = ['wlan', 'passwort', 'unterwegs', 'zentrale', 'homeassistant', 'sicherung', 'zuruecksetzen'];

/** Fehlt ein Zusatz (nicht verwaltetes Gerät, ältere Version), bleibt nur sein Abschnitt weg. */
const optional = (path, signal) => api.get(path, { signal }).catch((error) => {
  if (error instanceof ApiError && ['session', 'offline', 'timeout', 'aborted'].includes(error.kind)) throw error;
  return null;
});

const part = (id, el) => { el.id = `device-${id}`; el.classList.add('device-teil'); if (!el.matches('details')) el.tabIndex = -1; return el; }; // tabindex=-1 an <details> nähme den ganzen Aufklapper aus der Tab-Reihenfolge
const rare = (id, title, summary, children) => part(id, disclosure({ title, summary, children }));

/** Aufklapper, dessen Inhalt erst beim Öffnen fragt. body({ signal, summary }) liefert ein Element mit start(). */
function lazySection(signal, id, title, summary, body) {
  const inner = body({ signal, summary: (text) => { el.querySelector('summary small').textContent = text; } });
  const el = rare(id, title, summary, inner);
  el.addEventListener('toggle', () => { if (el.open) inner.start(); });
  return el;
}

export async function mount(root, ctx) {
  ctx.setHeader({ title: 'Gerät' });
  await ctx.loadCss(import.meta.url, './device.css');
  let wanted = ctx.route.path[0];
  let timer;

  let outside = false;

  const jump = () => {
    if (outside && HOME_ONLY.includes(wanted)) wanted = 'zuhause';
    const el = wanted && root.querySelector(`#device-${CSS.escape(wanted)}`);
    if (!el) return;
    if (el.matches('details')) el.open = true;
    el.scrollIntoView({ block: 'start', behavior: reducedMotion() ? 'auto' : 'smooth' });
    (el.querySelector(':scope > summary') || el).focus({ preventScroll: true });
    el.classList.remove('device-teil--ziel');
    void el.offsetWidth;
    el.classList.add('device-teil--ziel');
  };

  const away = ({ title, text }) => {
    clearInterval(timer);
    fill(root, emptyState({ icon: 'frame', title, text }));
    scrollTo(0, 0);
  };

  const fetchAll = async (signal) => {
    // Erst wissen, woher wir kommen: Unterwegs wird Gesperrtes gar nicht gefragt.
    outside = await isAway();
    const [status, prefs, settings, wifi, panel, hass, update, frames, hotspot] = await Promise.all([
      api.get('/api/status', { signal }),
      api.get('/api/prefs', { signal }),
      api.get('/settings', { signal }),
      // 409 not_managed: Geräteverwaltung gibt es hier nicht.
      !outside && api.get('/api/device/wifi', { signal }).catch((e) => { if (e.code === 'not_managed') return false; if (e.kind === 'server' || e.kind === 'rejected') return null; throw e; }),
      optional('/api/panel', signal),
      optional('/api/hass/config', signal),
      optional('/api/device/update', signal),
      loadFrames(signal),
      !outside && optional('/api/device/hotspot', signal),
    ]);
    return { status, prefs, settings, wifi, panel, hass, update, frames, hotspot };
  };

  await load(root, fetchAll, {
    signal: ctx.signal,
    placeholder: () => skeleton('zeilen', 8),
    render: ({ status, prefs, settings, wifi, panel, hass, update, frames, hotspot }) => {
      const offline = !!status.offline;
      const managed = outside ? update !== null : wifi !== false;
      let before = draftValue(prefs, settings);
      const draft = ctx.draft({
        key: 'geraet', label: 'Einstellungen des Rahmens', value: before,
        save: async (value) => { before = await saveDraft(value, draft.saved); return before; },
      });
      setStatus(status);
      const state = statusBlock(panel);
      state.update(status);
      const ticking = clockHint({ signal: ctx.signal });
      ticking.update(status);
      const display = displaySection({ draft, found: panel, wear: status.wear, signal: ctx.signal, changed: (found) => { panel = found; state.update(status, found); } });
      const off = onStatus((s) => { status = s; state.update(s, panel); ticking.update(s); display.update(s); });
      ctx.signal.addEventListener('abort', off);
      clearInterval(timer);
      // Zustand nur nachladen, während die Seite sichtbar ist.
      timer = setInterval(() => { if (!document.hidden) api.get('/api/status', { signal: ctx.signal }).then(setStatus, () => {}); }, 60000);
      setTimeout(jump, 0);
      // Was verbundene Rahmen teilen, steht direkt bei den Einstellungen.
      const shared = (el, text) => {
        const note = h('p', { class: 'abschnitt__text', hidden: true });
        el.querySelector('.abschnitt__kopf').after(note);
        return (all) => { note.hidden = !all; note.textContent = all ? text(all) : ''; };
      };
      const sleep = sleepSection(draft);
      const place = placeSection(draft, ctx.signal);
      const people = peopleSection(ctx.signal);
      const notes = [shared(people, (all) => `Die Liste gilt für ${all}.`), shared(sleep, (all) => `Gilt für ${all}.`), shared(place, (all) => `Ort, Bundesland und Zeitzone gelten für ${all}, der Name nur für diesen.`)];
      const others = frames && !offline && framesSection({
        first: frames, signal: ctx.signal,
        onPeers: (all) => { for (const note of notes) note(all); },
        // Beim Verbinden können Ruhezeit und Ort vom anderen Rahmen gekommen sein.
        onJoined: async () => {
          const [p, s] = await Promise.all([api.get('/api/prefs', { signal: ctx.signal }), api.get('/settings', { signal: ctx.signal })]).catch(() => []);
          if (p) draft.adopt(draftValue(p, s));
        },
      });
      return h('div', { class: 'device' },
        part('zustand', section({ title: 'Zustand', children: h('div', { class: 'stapel' }, ticking, state) })),
        part('ruhezeit', sleep),
        part('name', place),
        part('geburtstage', people),
        !outside && (hotspot?.own
          ? part('wlan', hotspotSection({ state: hotspot, away, signal: ctx.signal }))
          : part('wlan', h('div', { class: 'stapel' }, wifiSection(draft, { wifi: wifi || null, managed, away }), hotspot && hotspotSection({ state: hotspot, away, signal: ctx.signal })))),
        part('display', display),
        others && part('rahmen', others),
        !outside && part('passwort', passwordSection()),
        outside && part('zuhause', notice({ kind: 'info', text: 'Geht nur zu Hause: WLAN wechseln, Passwort ändern, Rahmen verbinden oder trennen, Home Assistant ändern, Sicherung, Zurücksetzen und Zugang von unterwegs einrichten.' })),
        h('h2', { class: 'device-selten' }, 'Seltener gebraucht'),
        !outside && (offline ? rare('unterwegs', 'Über ein VPN verbinden', 'Braucht Internet', offlineNote('Von unterwegs kommst du gerade nicht an den Rahmen.')) : lazySection(ctx.signal, 'unterwegs', 'Über ein VPN verbinden', 'Für Fortgeschrittene, mit eigener App', remoteBody)),
        !outside && !offline && lazySection(ctx.signal, 'zentrale', 'Von unterwegs nutzen', 'Den Rahmen auch außer Haus ansehen und ändern', zentraleBody),
        !outside && hass && offline && rare('homeassistant', 'Home Assistant', 'Braucht dein WLAN', offlineNote('Home Assistant ist über den Hotspot nicht erreichbar.')),
        !outside && hass && !offline && rare('homeassistant', 'Home Assistant', hass.configured ? 'Verbunden' : 'Werte aus deinem Smart Home auf dem Rahmen zeigen', hassForm(hass, status.sources)),
        update && offline && rare('update', 'Updates', `Version ${update.current}`, offlineNote('Neue Versionen kann der Rahmen gerade nicht laden.')),
        update && !offline && rare('update', 'Updates', update.available ? `Version ${update.available} ist verfügbar` : `Version ${update.current}`, updateBody(update, draft, ctx.signal, (now) => {
          root.querySelector('#device-update summary small').textContent = `Version ${now.current}`;
          api.get('/api/status').then(setStatus, () => {});
        })),
        rare('schriften', 'Eigene Schriften', 'Schriftdateien hochladen, ansehen und löschen', fontsBody(ctx.signal)),
        rare('speicher', 'Speicher', `${bytes(status.storage.free_mb * 1024 ** 2)} frei`, storageBody({ signal: ctx.signal })),
        rare('energie', 'Energie', 'Stromverbrauch, Verlauf und Kosten, geschätzt', energyBody({ signal: ctx.signal, hass: !!hass?.configured })),
        !outside && rare('sicherung', 'Sicherung', 'Alles herunterladen oder wiederherstellen', backupBody({ managed, reload: () => api.get('/api/status').then(setStatus, () => {}) })),
        managed && rare('neustart', 'Neustart und Ausschalten', 'Wenn etwas hängt oder der Rahmen umzieht', powerBody({ away, signal: ctx.signal })),
        !outside && managed && rare('zuruecksetzen', 'Zurücksetzen', 'Alles auf Anfang', resetBody({ away })),
        rare('lizenzen', 'Lizenzen', 'Fremde Programmteile, Schriften und Symbole in diesem Rahmen', [
          h('p', null, 'Der Quelltext ist einsehbar. Privat darfst du das Programm nutzen und anpassen, geschäftlich nur nach Absprache (PolyForm Noncommercial 1.0.0). Copyright 2026 Kilian Schwarz.'),
          h('p', null, h('a', { href: '/static/lizenzen.txt', target: '_blank', rel: 'noopener' }, 'Alle Lizenztexte ansehen'))]),
        saveBar(draft));
    },
  });

  return {
    update(route) { wanted = route.path[0]; jump(); return true; },
    unmount() { clearInterval(timer); },
  };
}
