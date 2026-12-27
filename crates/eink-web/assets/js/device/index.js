// Bereich "Gerät": #geraet ist die Übersicht, #geraet/<abschnitt> zeigt einen Abschnitt (Schlüssel in NAMES).
// Alles wird einmal gebaut und nur umgeschaltet: Der Entwurf gilt für alle Abschnitte, ein Wechsel fragt nicht nach.
// Kommt die Seite über die Zentrale, fehlen die Abschnitte in HOME_ONLY; ihre Links führen zum Satz in der Übersicht.
import { can, remote } from '../core/basis.js';
import { h, fill } from '../core/dom.js';
import { api, ApiError, isAway } from '../core/api.js';
import { emptyState, load, notice, row, saveBar, section, skeleton } from '../core/ui.js';
import { bytes } from '../core/format.js';
import { clockHint } from '../core/seconds.js';
import { onStatus, setStatus } from '../core/status.js';
import { problems, statusBlock } from './status.js';
import { GROUPS, states } from './uebersicht.js';
import { draftValue, saveDraft, sleepSection, peopleSection, placeSection, wifiSection } from './general.js';
import { displaySection } from './display.js';
import { passwordSection, hassForm } from './access.js';
import { fontsBody } from '../fonts/fonts.js';
import { storageBody } from './storage.js';
import { energyBody } from './energy.js';
import { remoteBody } from './remote.js';
import { hotspotSection } from './hotspot.js';
import { offlineNote } from '../core/offline.js';
import { summaryOf, zentraleBody } from './zentrale.js';
import { framesSection, loadFrames } from './frames.js';
import { updateBody, backupBody, powerBody, resetBody } from './maintenance.js';

const HOME_ONLY = ['wlan', 'passwort', 'unterwegs', 'zentrale', 'homeassistant', 'sicherung', 'zuruecksetzen', 'display', 'rahmen', 'schriften'];

/** Fehlt ein Zusatz (nicht verwaltetes Gerät, ältere Version), bleibt nur sein Abschnitt weg. */
const optional = (path, signal) => api.get(path, { signal }).catch((error) => {
  if (error instanceof ApiError && ['session', 'offline', 'timeout', 'aborted'].includes(error.kind)) throw error;
  return null;
});

/** Name und Zeichen je Abschnitt, in der Übersicht und als Seitentitel. */
const NAMES = {
  ruhezeit: ['Ruhezeit und Aktualisieren', 'moon'], display: ['Display', 'monitor'], name: ['Name und Ort', 'map-pin'],
  wlan: ['WLAN', 'wifi'], zentrale: ['Von unterwegs nutzen', 'lock-open'], passwort: ['Passwort', 'key-round'], rahmen: ['Zweiter Rahmen', 'frame'], unterwegs: ['Über ein VPN verbinden', 'lock'],
  geburtstage: ['Geburtstage und Jahrestage', 'gift'], kalender: ['Kalender verbinden', 'calendar-days'], muell: ['Müllabfuhr verbinden', 'trash-2'], homeassistant: ['Home Assistant', 'house'], schriften: ['Eigene Schriften', 'type'],
  update: ['Updates', 'refresh-cw'], sicherung: ['Sicherung', 'save'], speicher: ['Speicher', 'folder'], energie: ['Energie', 'battery'], zustand: ['Zustand', 'info'], neustart: ['Neustart und Ausschalten', 'power'], zuruecksetzen: ['Zurücksetzen', 'undo-2'], lizenzen: ['Lizenzen', 'newspaper'],
};

export async function mount(root, ctx) {
  ctx.setHeader({ title: 'Gerät' });
  await ctx.loadCss(import.meta.url, './device.css');
  let wanted = ctx.route.path[0] || '';
  let timer;

  let outside = false;
  let view = null; // schaltet um, sobald alles da ist

  const away = ({ title, text }) => {
    clearInterval(timer);
    view = null;
    fill(root, emptyState({ icon: 'frame', title, text }));
    scrollTo(0, 0);
  };

  const fetchAll = async (signal) => {
    // Erst wissen, woher wir kommen: Unterwegs wird Gesperrtes gar nicht gefragt.
    outside = await isAway();
    const [status, prefs, settings, wifi, panel, hass, update, frames, hotspot, auth] = await Promise.all([
      api.get('/api/status', { signal }),
      api.get('/api/prefs', { signal }),
      api.get('/settings', { signal }),
      // 409 not_managed: Geräteverwaltung gibt es hier nicht.
      !outside && api.get('/api/device/wifi', { signal }).catch((e) => { if (e.code === 'not_managed') return false; if (e.kind === 'server' || e.kind === 'rejected') return null; throw e; }),
      optional('/api/panel', signal),
      can('GET /api/hass/config') && optional('/api/hass/config', signal),
      optional('/api/device/update', signal),
      !outside && loadFrames(signal),
      !outside && optional('/api/device/hotspot', signal),
      !outside && optional('/api/auth/status', signal),
    ]);
    return { status, prefs, settings, wifi, panel, hass, update, frames, hotspot, passwordSet: auth?.password_set !== false };
  };

  await load(root, fetchAll, {
    signal: ctx.signal,
    placeholder: () => skeleton('zeilen', 8),
    render: ({ status, prefs, settings, wifi, panel, hass, update, frames, hotspot, passwordSet }) => {
      const offline = !!status.offline;
      const managed = outside ? update !== null : wifi !== false;
      let before = draftValue(prefs, settings);
      const draft = ctx.draft({
        key: 'geraet', scope: 'geraet', label: 'Einstellungen des Rahmens', value: before,
        save: async (value) => { before = await saveDraft(value, draft.saved); return before; },
      });
      setStatus(status);
      const state = statusBlock(panel);
      state.update(status);
      const ticking = clockHint({ signal: ctx.signal });
      ticking.update(status);

      // Zeile je Abschnitt: texts hält, was darunter steht.
      const parts = new Map();
      const small = {};
      const texts = {};
      const facts = { people: prefs.people || [], frames, update, passwordSet };
      const alerts = h('div', { class: 'stapel' });
      const say = (id, text) => { texts[id] = text; if (small[id]) small[id].textContent = text; };
      const paint = () => {
        for (const [id, text] of Object.entries(states({ ...facts, status, panel, saved: draft.saved }))) say(id, text);
        say('speicher', `${bytes(status.storage.free_mb * 1024 ** 2)} frei`);
        const list = problems(status, panel);
        fill(alerts, list.length ? list : notice({ kind: 'success', text: 'Der Rahmen läuft, alles in Ordnung.' }));
      };
      const part = (id, el, text) => {
        if (!el) return;
        el.id = `device-${id}`;
        el.classList.add('device-teil');
        el.hidden = true;
        if (text) texts[id] = text;
        parts.set(id, el);
      };
      /** Abschnitt, dessen Inhalt erst beim Öffnen fragt: Ein <details> meldet dem Inhalt, ob er zu sehen ist. */
      const fold = (id, text, children) => part(id, h('details', null, h('summary', { hidden: true }, NAMES[id][0]), h('div', { class: 'karte' }, h('h2', { class: 'nur-vorlesen' }, NAMES[id][0]), children)), text);
      const lazy = (id, text, body) => {
        const inner = body({ signal: ctx.signal, summary: (t) => say(id, t) });
        fold(id, text, inner);
        parts.get(id).addEventListener('toggle', (e) => { if (e.target === parts.get(id) && e.target.open) inner.start(); });
      };

      const display = can('POST /api/panel/choose') && displaySection({ draft, found: panel, wear: status.wear, signal: ctx.signal, changed: (found) => { panel = found; state.update(status, found); paint(); } });
      const off = onStatus((s) => { status = s; state.update(s, panel); ticking.update(s); if (display) display.update(s); paint(); });
      ctx.signal.addEventListener('abort', off);
      draft.onChange(paint);
      clearInterval(timer);
      // Zustand nur nachladen, während die Seite sichtbar ist.
      timer = setInterval(() => { if (!document.hidden) api.get('/api/status', { signal: ctx.signal }).then(setStatus, () => {}); }, 60000);
      // Was verbundene Rahmen teilen, steht direkt bei den Einstellungen.
      const shared = (el, text) => {
        const note = h('p', { class: 'abschnitt__text', hidden: true });
        el.querySelector('.abschnitt__kopf').after(note);
        return (all) => { note.hidden = !all; note.textContent = all ? text(all) : ''; };
      };
      const sleep = sleepSection(draft);
      const place = placeSection(draft, ctx.signal);
      const people = peopleSection(ctx.signal, facts.people, (list) => { facts.people = list; paint(); });
      const notes = [shared(people, (all) => `Die Liste gilt für ${all}.`), shared(sleep, (all) => `Gilt für ${all}.`), shared(place, (all) => `Ort, Bundesland und Zeitzone gelten für ${all}, der Name nur für diesen.`)];
      const others = frames && !offline && framesSection({
        first: frames, signal: ctx.signal,
        onPeers: (all, now) => { for (const note of notes) note(all); facts.frames = now; paint(); },
        // Beim Verbinden können Ruhezeit und Ort vom anderen Rahmen gekommen sein.
        onJoined: async () => {
          const [p, s] = await Promise.all([api.get('/api/prefs', { signal: ctx.signal }), api.get('/settings', { signal: ctx.signal })]).catch(() => []);
          if (p) draft.adopt(draftValue(p, s));
        },
      });

      part('zustand', section({ title: 'Zustand', children: state }), 'Adresse, Version und Laufzeit');
      part('ruhezeit', sleep);
      part('name', place);
      part('geburtstage', people);
      if (display) part('display', display);
      part('rahmen', others);
      if (can('POST /api/media/fonts/upload')) fold('schriften', 'Schriftdateien hochladen, ansehen und löschen', fontsBody(ctx.signal));
      fold('speicher', '', storageBody({ signal: ctx.signal }));
      fold('energie', 'Stromverbrauch, Verlauf und Kosten, geschätzt', energyBody({ signal: ctx.signal, hass: !!hass?.configured }));
      if (update) fold('update', '', offline ? offlineNote('Neue Versionen kann der Rahmen gerade nicht laden.') : updateBody(update, draft, ctx.signal, (now) => { facts.update = now; paint(); api.get('/api/status').then(setStatus, () => {}); }));
      if (managed && can('POST /api/device/restart')) fold('neustart', 'Wenn etwas hängt oder der Rahmen umzieht', powerBody({ away, signal: ctx.signal }));
      fold('lizenzen', 'Fremde Programmteile, Schriften und Symbole', [
        h('p', null, 'Der Quelltext ist einsehbar. Privat darfst du das Programm nutzen und anpassen, geschäftlich nur nach Absprache (PolyForm Noncommercial 1.0.0). Copyright 2026 Kilian Schwarz.'),
        h('p', null, 'Die 16 mitgelieferten Landschaftsbilder wurden eigens für diesen Rahmen gezeichnet.'),
        h('p', null, h('a', { href: remote ? '/static/portal/lizenzen.txt' : '/static/lizenzen.txt', target: '_blank', rel: 'noopener' }, 'Alle Lizenztexte ansehen'))]);
      if (!outside) {
        part('wlan', hotspot?.own ? hotspotSection({ state: hotspot, away, signal: ctx.signal })
          : h('div', { class: 'stapel' }, wifiSection(draft, { wifi: wifi || null, managed, away }), hotspot && hotspotSection({ state: hotspot, away, signal: ctx.signal })));
        part('passwort', passwordSection(!passwordSet && (() => { facts.passwordSet = true; paint(); })));
        if (offline) fold('unterwegs', 'Braucht Internet', offlineNote('Von unterwegs kommst du gerade nicht an den Rahmen.'));
        else {
          lazy('zentrale', 'Den Rahmen auch außer Haus ansehen und ändern', zentraleBody);
          // Wie es steht, sieht man schon in der Übersicht.
          api.get('/api/zentrale', { signal: ctx.signal }).then((s) => { if (!parts.get('zentrale').open) say('zentrale', summaryOf(s)); }, () => {});
          lazy('unterwegs', 'Für Fortgeschrittene, mit eigener App', remoteBody);
        }
        if (hass) fold('homeassistant', offline ? 'Braucht dein WLAN' : hass.configured ? 'Verbunden' : 'Werte aus deinem Smart Home zeigen', offline ? offlineNote('Home Assistant ist über den Hotspot nicht erreichbar.') : hassForm(hass, status.sources));
        fold('sicherung', 'Alles herunterladen oder wiederherstellen', backupBody({ managed, reload: () => api.get('/api/status').then(setStatus, () => {}) }));
        if (managed) fold('zuruecksetzen', 'Alles auf Anfang', resetBody({ away }));
      }
      paint();

      const connect = (kind) => async () => { const { connectDialog } = await import('../pages/verbinden.js'); connectDialog(kind); };
      const actions = { kalender: ['Termine aus Google, Apple oder Outlook', connect('kalender')], muell: ['Zeigt, welche Tonne morgen raus muss', connect('muell')] };
      const rows = {};
      const line = (id) => {
        const [title, icon] = NAMES[id];
        const [text, onClick] = actions[id] || [texts[id]];
        rows[id] = row({ title, icon, text, onClick, href: onClick ? undefined : ctx.link('geraet', id) });
        small[id] = rows[id].querySelector('small');
        return rows[id];
      };
      const atHome = outside && notice({ kind: 'info', title: 'Nur zu Hause', text: 'WLAN, Passwort, Display, eigene Schriften, zweiter Rahmen, Home Assistant, Sicherung, Ausschalten und Zurücksetzen änderst du in deinem WLAN. So sperrst du dich von hier nicht aus.' });
      if (atHome) atHome.tabIndex = -1;
      const all = h('div', { class: 'device-uebersicht' },
        h('div', { class: 'stapel device-oben' }, ticking, alerts, atHome),
        GROUPS.filter(([, ids]) => ids.some((id) => parts.has(id) || actions[id])).map(([title, ids]) => section({ title, children: h('div', { class: 'karte zeilenliste' }, ids.filter((id) => parts.has(id) || actions[id]).map(line)) })));
      const box = h('div', { class: 'device' }, all, [...parts.values()], saveBar(draft));

      let at = null; // gezeigter Abschnitt, '' ist die Übersicht
      let y = 0;
      view = (id) => {
        const el = parts.get(id);
        const from = at;
        if (from === '') y = scrollY;
        at = el ? id : '';
        all.hidden = !!el;
        box.classList.toggle('device--alle', !el);
        for (const p of parts.values()) { p.hidden = p !== el; if (p.matches('details')) p.open = p === el; }
        ctx.setHeader(el ? { title: NAMES[id][0], back: { label: 'Gerät', href: '#geraet' } } : { title: 'Gerät' });
        const blocked = !el && outside && HOME_ONLY.includes(id) && atHome;
        if (blocked) { atHome.classList.remove('device-teil--ziel'); void atHome.offsetWidth; atHome.classList.add('device-teil--ziel'); }
        if (from === null) return;
        if (el || blocked) { scrollTo(0, 0); (blocked || document.getElementById('titel')).focus({ preventScroll: true }); return; }
        // Zurück in der Übersicht geht es bei der Zeile weiter, aus der man kam.
        scrollTo(0, y);
        rows[from]?.focus({ preventScroll: true });
        rows[from]?.scrollIntoView({ block: 'nearest' });
      };
      view(wanted);
      return box;
    },
  });

  return {
    update(route) { wanted = route.path[0] || ''; if (!view) return false; view(wanted); return true; },
    unmount() { clearInterval(timer); },
  };
}
