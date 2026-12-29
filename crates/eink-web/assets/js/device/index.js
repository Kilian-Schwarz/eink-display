// Bereich "Gerät": #geraet ist die Übersicht, #geraet/<abschnitt> zeigt einen Abschnitt (Schlüssel in NAMES).
// Alles wird einmal gebaut und nur umgeschaltet: Der Entwurf gilt für alle Abschnitte, ein Wechsel fragt nicht nach.
// Kommt die Seite über die Zentrale, fehlen die Abschnitte in HOME_ONLY; ihre Links führen zum Satz in der Übersicht.
import { t } from '../core/sprache.js';
import { can, remote } from '../core/basis.js';
import { h, fill } from '../core/dom.js';
import { api, ApiError, isAway } from '../core/api.js';
import { emptyState, load, notice, row, saveBar, section, skeleton } from '../core/ui.js';
import { bytes } from '../core/format.js';
import { clockHint } from '../core/seconds.js';
import { onStatus, setStatus } from '../core/status.js';
import { problems, statusBlock } from './status.js';
import { GROUPS, states } from './uebersicht.js';
import { draftValue, saveDraft, languageSection, sleepSection, peopleSection, placeSection, wifiSection } from './general.js';
import { displaySection } from './display.js';
import { passwordSection, hassForm } from './access.js';
import { fontsBody } from '../fonts/fonts.js';
import { storageBody } from './storage.js';
import { energyBody } from './energy.js';
import { remoteBody } from './remote.js';
import { hotspotSection } from './hotspot.js';
import { offlineNote } from '../core/offline.js';
import { rebase } from '../core/draft.js';
import { nearbyBox } from '../core/nearby.js';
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
  ruhezeit: [t('Quiet hours and refresh'), 'moon'], display: [t('Display|panel'), 'monitor'], name: [t('Name and place'), 'map-pin'], sprache: [t('Language'), 'pencil'],
  wlan: [t('Wi-Fi'), 'wifi'], zentrale: [t('Use away from home'), 'lock-open'], passwort: [t('Password'), 'key-round'], rahmen: [t('More frames'), 'frame'], unterwegs: [t('Connect through a VPN'), 'lock'],
  geburtstage: [t('Birthdays and anniversaries'), 'gift'], kalender: [t('Connect calendar'), 'calendar-days'], muell: [t('Connect trash collection'), 'trash-2'], homeassistant: [t('Home Assistant'), 'house'], schriften: [t('Your own fonts'), 'type'],
  update: [t('Updates'), 'refresh-cw'], sicherung: [t('Backup'), 'save'], speicher: [t('Storage'), 'folder'], energie: [t('Energy'), 'battery'], zustand: [t('Status'), 'info'], neustart: [t('Restart and turn off'), 'power'], zuruecksetzen: [t('Reset'), 'undo-2'], lizenzen: [t('Licenses'), 'newspaper'],
};

export async function mount(root, ctx) {
  ctx.setHeader({ title: t('Settings') });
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
      can('GET /api/frames') && loadFrames(signal),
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
        key: 'geraet', scope: 'geraet', label: t('Frame settings'), value: before,
        save: async (value) => {
          const spoke = draft.saved.language;
          before = await saveDraft(value, draft.saved);
          // New texts on pages follow the display: every module has to learn the new language.
          if (before.language !== spoke) setTimeout(() => location.reload(), 600);
          return before;
        },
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
        say('speicher', t('{size} free', { size: bytes(status.storage.free_mb * 1024 ** 2) }));
        const list = problems(status, panel);
        fill(alerts, list.length ? list : notice({ kind: 'success', text: t('The frame is running and all is well.') }));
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
        const inner = body({ signal: ctx.signal, summary: (text) => say(id, text) });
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
      /** Der Rahmen hat neue Werte (Sicherung, verbundener Rahmen). Ungespeichertes bleibt obenauf. */
      const refreshDraft = async () => {
        const [p, s] = await Promise.all([api.get('/api/prefs', { signal: ctx.signal }), api.get('/settings', { signal: ctx.signal })]).catch(() => []);
        if (!p || draft.saving) return;
        facts.people = p.people || [];
        const next = draftValue(p, s);
        if (!draft.adopt(next)) {
          const base = draft.saved;
          const mine = draft.discard();
          draft.adopt(next);
          draft.restore(rebase(base, mine, next));
        }
        paint();
      };
      const sleep = sleepSection(draft);
      const place = placeSection(draft, ctx.signal);
      const people = peopleSection(ctx.signal, facts.people, (list) => { facts.people = list; paint(); });
      const notes = [shared(people, (all) => t('This list applies to {all}.', { all })), shared(sleep, (all) => t('Applies to {all}.', { all })), shared(place, (all) => t('Place, state and time zone apply to {all}, the name only to this one.', { all }))];
      const others = frames && !offline && framesSection({
        first: frames, signal: ctx.signal,
        onPeers: (all, now) => { for (const note of notes) note(all); facts.frames = now; paint(); },
        // Beim Verbinden können Ruhezeit und Ort vom anderen Rahmen gekommen sein.
        onJoined: refreshDraft,
      });

      part('zustand', section({ title: t('Status'), children: state }), t('Address, version and running time'));
      part('ruhezeit', sleep);
      part('name', place);
      part('sprache', languageSection(draft));
      part('geburtstage', people);
      if (display) part('display', display);
      part('rahmen', others);
      if (can('POST /api/media/fonts/upload')) fold('schriften', t('Upload, view and delete font files'), fontsBody(ctx.signal));
      fold('speicher', '', storageBody({ signal: ctx.signal }));
      fold('energie', t('Power use, history and cost, estimated'), energyBody({ signal: ctx.signal, hass: !!hass?.configured }));
      if (update) fold('update', '', offline ? offlineNote(t('The frame cannot download new versions right now.')) : updateBody(update, draft, ctx.signal, (now) => { facts.update = now; paint(); api.get('/api/status').then(setStatus, () => {}); }));
      if (managed && can('POST /api/device/restart')) fold('neustart', t('If something is stuck or the frame is moving'), powerBody({ away, signal: ctx.signal }));
      fold('lizenzen', t('Third-party software, fonts and icons'), [
        h('p', null, t('The source code is open to view. You may use and adapt the software privately, for business only by agreement (PolyForm Noncommercial 1.0.0). Copyright 2026 Kilian Schwarz.')),
        h('p', null, t('The 16 included landscape pictures were drawn specially for this frame.')),
        h('p', null, h('a', { class: 'einzelziel', href: remote ? '/static/portal/lizenzen.txt' : '/static/lizenzen.txt', target: '_blank', rel: 'noopener' }, t('View all license texts')))]);
      if (!outside) {
        part('wlan', hotspot?.own ? hotspotSection({ state: hotspot, away, signal: ctx.signal })
          : h('div', { class: 'stapel' }, wifiSection(draft, { wifi: wifi || null, managed, away }), hotspot && hotspotSection({ state: hotspot, away, signal: ctx.signal })));
        part('passwort', passwordSection(!passwordSet && (() => { facts.passwordSet = true; paint(); })));
        if (offline) fold('unterwegs', t('Needs internet'), offlineNote(t('You cannot reach the frame away from home right now.')));
        else {
          lazy('zentrale', t('View and change the frame when you are out'), zentraleBody);
          // Wie es steht, sieht man schon in der Übersicht.
          api.get('/api/zentrale', { signal: ctx.signal }).then((s) => { if (!parts.get('zentrale').open) say('zentrale', summaryOf(s)); }, () => {});
          lazy('unterwegs', t('For advanced users, with a separate app'), remoteBody);
        }
        if (hass) fold('homeassistant', offline ? t('Needs your Wi-Fi') : hass.configured ? t('Connected') : t('Show values from your smart home'), offline ? offlineNote(t('Home Assistant cannot be reached through the hotspot.')) : hassForm(hass, status.sources));
        fold('sicherung', t('Download or restore everything'), backupBody({ managed, reload: () => { refreshDraft(); api.get('/api/status').then(setStatus, () => {}); } }));
        if (managed) fold('zuruecksetzen', t('Start over from scratch'), resetBody({ away }));
      }
      paint();

      const connect = (kind) => async () => { const { connectDialog } = await import('../pages/verbinden.js'); connectDialog(kind); };
      const actions = { kalender: [t('Events from Google, Apple or Outlook'), connect('kalender')], muell: [t('Shows which bin goes out tomorrow'), connect('muell')] };
      const rows = {};
      const line = (id) => {
        const [title, icon] = NAMES[id];
        const [text, onClick] = actions[id] || [texts[id]];
        rows[id] = row({ title, icon, text, onClick, href: onClick ? undefined : ctx.link('geraet', id) });
        small[id] = rows[id].querySelector('small');
        return rows[id];
      };
      const atHome = outside && notice({ kind: 'info', title: t('Only at home'), text: t('Wi-Fi, password, backup and a few other settings can only be changed at home.') });
      if (atHome) atHome.tabIndex = -1;
      const all = h('div', { class: 'device-uebersicht' },
        h('div', { class: 'stapel device-oben' }, ticking, alerts, atHome),
        GROUPS.filter(([, ids]) => ids.some((id) => parts.has(id) || actions[id])).map(([title, ids]) => section({ title, children: h('div', { class: 'karte zeilenliste' }, ids.filter((id) => parts.has(id) || actions[id]).map(line)) })),
        // Ganz unten: Die Liste kommt später und schiebt so nichts weg.
        !outside && !offline && nearbyBox({ here: status.net?.name, signal: ctx.signal }));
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
        ctx.setHeader(el ? { title: NAMES[id][0], back: { label: t('Settings'), href: '#geraet' } } : { title: t('Settings') });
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
