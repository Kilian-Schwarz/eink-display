// Selten: Updates, Sicherung, Neustart, Zurücksetzen.
import { can, remote } from '../core/basis.js';
import { h, fill } from '../core/dom.js';
import { api, reach } from '../core/api.js';
import { checkField, filePicker, switchField } from '../core/fields.js';
import { button, confirmDialog, notice, openDialog, spinner } from '../core/ui.js';
import { date, dayTime, plural } from '../core/format.js';

const pause = (ms, signal) => new Promise((resolve) => { const t = setTimeout(resolve, ms); signal.addEventListener('abort', () => { clearTimeout(t); resolve(); }, { once: true }); });

/** Vor Mitternacht zählt die Nacht zum nächsten Tag. */
const morning = (at) => date(new Date(Date.parse(at) + 12 * 3600000));

const STEPS = { downloading: 'Die neue Version wird heruntergeladen.', verifying: 'Die neue Version wird geprüft.', installing: 'Die neue Version wird eingerichtet.', restarting: 'Der Rahmen startet neu.' };

export function updateBody(update, draft, signal, done) {
  const box = h('div', { class: 'stapel', role: 'status' });
  const auto = switchField({ label: 'Nachts selbst aktualisieren', hint: 'Klappt ein Update nicht, kehrt der Rahmen zur alten Version zurück.', value: draft.value.auto_update, onChange: (v) => draft.set({ auto_update: v }) });
  draft.onReset(() => { auto.value = draft.value.auto_update; });

  const early = switchField({ label: 'Neue Versionen sofort nehmen', hint: 'Sonst wartet der Rahmen einige Tage, ob sie sich bewährt haben.', value: draft.value.update_channel === 'preview', onChange: (v) => draft.set({ update_channel: v ? 'preview' : 'stable' }) });
  draft.onReset(() => { early.value = draft.value.update_channel === 'preview'; });

  const follow = async (target) => {
    const until = Date.now() + 10 * 60000;
    for (;;) {
      await pause(3000, signal);
      if (signal.aborted) return;
      let now = null;
      try { now = await api.get('/api/device/update', { signal, timeout: 5000 }); } catch { /* während des Neustarts still */ }
      if (now?.state === 'failed') { show(now); return; }
      if (now?.current === target) { show(now); done(now); box.prepend(notice({ kind: 'success', title: 'Update fertig', text: `Der Rahmen läuft jetzt mit Version ${target}.` })); return; }
      if (Date.now() > until) { fill(box, notice({ kind: 'error', title: 'Das Update meldet sich nicht zurück', text: 'Warte noch ein paar Minuten und lade die Seite neu. Läuft noch die alte Version, ist alles wie vorher.' })); return; }
      fill(box, spinner(now ? STEPS[now.state] || 'Das Update läuft.' : 'Der Rahmen startet neu.'), h('p', { class: 'feld__hinweis' }, 'Lass den Stecker drin. Das dauert einige Minuten.'));
    }
  };
  const search = () => can('POST /api/device/update/check') && button({ label: 'Jetzt suchen', icon: 'refresh-cw', busy: 'Wird gesucht', onClick: async () => {
    const now = await api.post('/api/device/update/check', {}, { timeout: 90000, signal });
    show(now); done(now);
    if (!now.available) box.append(h('p', { class: 'feld__hinweis' }, 'Nichts Neues gefunden.'));
  } });
  function show(u) {
    if (!u.enabled) {
      fill(box, h('p', null, `Auf dem Rahmen läuft Version ${u.current}.`),
        h('p', { class: 'feld__hinweis' }, 'Diese Fassung kann noch keine Updates laden. Der Schalter gilt, sobald eine Fassung mit Updates aufgespielt ist.'));
      return;
    }
    const busy = u.state in STEPS;
    fill(box,
      busy && spinner(STEPS[u.state]),
      u.state === 'failed' && notice({ kind: 'error', title: 'Das Update hat nicht geklappt', text: `${u.error || ''} Der Rahmen läuft mit Version ${u.current} weiter.`.trim() }),
      ...(u.failed || []).map((v) => notice({ kind: 'info', text: `Version ${v} lief auf diesem Rahmen nicht und wurde zurückgenommen. Er wartet auf die nächste.` })),
      h('p', null, u.available ? `Version ${u.available} ist da. Du hast ${u.current}.` : `Du hast Version ${u.current}. Etwas Neueres ist nicht bekannt.`),
      u.available && u.next_try && h('p', null, `Sie wird in der Nacht zum ${morning(u.next_try)} eingespielt.`),
      h('p', { class: 'feld__hinweis' }, u.last_check ? `Zuletzt gesucht: ${dayTime(u.last_check)}` : 'Es wurde noch nicht gesucht.'),
      u.available && u.notes && h('p', { class: 'feld__hinweis' }, u.notes),
      !busy && h('div', { class: 'knopfreihe' }, u.available && can('POST /api/device/update/install') && button({ label: `Auf ${u.available} aktualisieren`, icon: 'download', onClick: () => { confirmDialog({
        title: `Auf Version ${u.available} aktualisieren?`, text: 'Das dauert einige Minuten. Der Rahmen startet dabei neu, das Bild bleibt solange stehen. Deine Fotos und Seiten bleiben.',
        confirm: 'Jetzt aktualisieren', busy: 'Wird gestartet',
        onConfirm: async () => { await api.post('/api/device/update/install'); fill(box, spinner('Das Update läuft.')); follow(u.available); },
      }); } }), search()),
      u.history?.length > 0 && h('div', null, h('h3', null, 'Bisherige Updates'), h('ul', null, u.history.map((x) => h('li', null, `${date(x.installed_at)}: Version ${x.version}`)))));
  }
  show(update);
  if (update.state in STEPS && update.available) follow(update.available);
  return remote ? [box] : [box, auto, early]; // ob und wann er selbst sucht, steht nur zu Hause zur Wahl
}

export function backupBody({ managed, reload }) {
  const last = h('p', { class: 'feld__hinweis', role: 'status', hidden: true });
  const result = h('div', { class: 'stapel' });
  const download = button({ label: 'Sicherung herunterladen', icon: 'download', busy: 'Wird zusammengestellt', onClick: async () => {
    const blob = await api.blob('/api/device/backup', { timeout: 180000 });
    const a = h('a', { href: URL.createObjectURL(blob), download: `eink-display-${new Date().toISOString().slice(0, 10)}.tar` });
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 60000);
    last.hidden = false;
    last.textContent = `Heruntergeladen ${dayTime(new Date())}. Die Datei liegt bei deinen Downloads.`;
  } });
  const restore = async (file) => {
    fill(result);
    if (!/\.tar$/i.test(file.name)) { fill(result, notice({ kind: 'error', text: 'Das ist keine Sicherung. Wähle die Datei, die auf .tar endet.' })); return; }
    const ok = await confirmDialog({
      title: 'Sicherung einspielen?', danger: true,
      text: `Seiten, Fotos, Alben und Plan werden durch den Stand aus „${file.name}“ ersetzt. Den jetzigen Stand hebt der Rahmen auf.`,
      confirm: 'Jetzigen Stand ersetzen',
    });
    if (!ok) return;
    fill(result, spinner('Wird eingespielt. Lass die Seite offen.'));
    const data = new FormData();
    data.append('file', file);
    try {
      const r = await api.upload('/api/device/restore', data, { stall: 120000 });
      fill(result, notice({ kind: 'success', title: 'Eingespielt', text: `${plural(r.designs, 'Seite', 'Seiten')}, ${plural(r.photos, 'Foto', 'Fotos')}${r.plan ? ' und der Plan' : ''} sind wieder da.` }));
      reload();
    } catch (error) {
      fill(result, notice({ kind: 'error', title: 'Nicht eingespielt', text: error.uncertain ? error.message : 'Die Datei passt nicht oder ist beschädigt. Am Rahmen hat sich nichts geändert.' }));
    }
  };
  return [
    h('p', null, 'Enthält Seiten, Fotos, Alben und Plan. Nicht enthalten sind das Passwort und der WLAN-Zugang des Rahmens selbst.'),
    notice({ kind: 'warning', title: 'Gib die Sicherung nicht weiter', text: 'Hast du eine Seite mit WLAN-Code oder Kalender, stehen auch dein WLAN-Passwort und die Adresse des Kalenders in der Datei.' }),
    h('div', { class: 'knopfreihe' }, download), last,
    managed && filePicker({ label: 'Sicherung wählen und einspielen', accept: '.tar,application/x-tar', kind: 'plain', icon: 'upload', onFiles: ([f]) => restore(f) }),
    result,
  ];
}

export function powerBody({ away, signal }) {
  const waitBack = async () => {
    await pause(5000, signal);
    for (let i = 0; i < 90 && !signal.aborted; i++) {
      try { await api.get('/health', { timeout: 4000, signal, session: false }); location.reload(); return; } catch { await pause(3000, signal); }
    }
  };
  return [h('div', { class: 'knopfreihe' },
    button({ label: 'Neu starten', icon: 'refresh-cw', onClick: () => { confirmDialog({
      title: 'Rahmen neu starten?', text: 'Er ist etwa zwei Minuten nicht erreichbar. Das Bild bleibt stehen.', confirm: 'Neu starten', busy: 'Einen Moment',
      onConfirm: async () => { await api.post('/api/device/restart'); away({ title: 'Der Rahmen startet neu', text: 'Diese Seite lädt von selbst wieder, sobald er da ist. Das dauert etwa zwei Minuten.' }); waitBack(); },
    }); } }),
    can('POST /api/device/power_off') && button({ label: 'Ausschalten', icon: 'power', onClick: () => { confirmDialog({
      title: 'Rahmen ausschalten?', text: reach.away ? 'Von unterwegs kannst du ihn nicht wieder einschalten. Dafür muss zu Hause jemand den Stecker ziehen und wieder einstecken.' : 'Zum Einschalten musst du den Stecker ziehen und wieder einstecken. Das Bild bleibt stehen.', confirm: 'Ausschalten', busy: 'Einen Moment',
      onConfirm: async () => { await api.post('/api/device/power_off'); away({ title: 'Der Rahmen schaltet sich aus', text: 'Warte eine Minute, dann kannst du den Stecker ziehen. Zum Einschalten steckst du ihn wieder ein.' }); },
    }); } }))];
}

export function resetBody({ away }) {
  const open = () => {
    const keep = checkField({ label: 'Meine Fotos behalten', value: true });
    const sure = checkField({ label: 'Ich habe verstanden, dass das nicht rückgängig geht.' });
    openDialog({
      title: 'Rahmen zurücksetzen?',
      body: h('div', { class: 'stapel' }, h('p', null, 'Seiten, Plan, WLAN-Zugang und Passwort werden gelöscht. Danach richtest du den Rahmen wie am ersten Tag ein. Tipp: Lade vorher eine Sicherung herunter.'), keep, sure),
      actions: (d) => [
        button({ label: 'Abbrechen', onClick: () => d.close() }),
        button({ label: 'Jetzt zurücksetzen', kind: 'danger', busy: 'Wird zurückgesetzt', onClick: async () => {
          if (!sure.value) { sure.setError('Bitte setze zuerst den Haken.'); sure.input.focus(); return; }
          await api.post('/api/device/reset', { confirm: 'ZURÜCKSETZEN', keep_photos: keep.value });
          d.close();
          away({ title: 'Der Rahmen wird zurückgesetzt', text: 'Schau auf das Display. Nach ein paar Minuten zeigt es wieder das eigene WLAN mit QR-Code für die Einrichtung.' });
        } }),
      ],
    });
  };
  return [h('p', null, keepText), h('div', { class: 'knopfreihe' }, button({ label: 'Rahmen zurücksetzen', icon: 'trash-2', kind: 'danger', onClick: open }))];
}
const keepText = 'Löscht Seiten, Plan, WLAN-Zugang und Passwort. Fotos kannst du behalten. Vorher kommt eine Rückfrage.';
