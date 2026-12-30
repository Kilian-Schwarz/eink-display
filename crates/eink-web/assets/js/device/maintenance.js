// Selten: Updates, Sicherung, Neustart, Zurücksetzen.
import { can, remote } from '../core/basis.js';
import { h, fill } from '../core/dom.js';
import { api, reach } from '../core/api.js';
import { lang, t, tn } from '../core/sprache.js';
import { checkField, filePicker, switchField } from '../core/fields.js';
import { button, confirmDialog, disclosure, notice, openDialog, spinner } from '../core/ui.js';
import { date, dayTime } from '../core/format.js';
import { reportsValue } from '../core/meldefrage.js';

const pause = (ms, signal) => new Promise((resolve) => { const t = setTimeout(resolve, ms); signal.addEventListener('abort', () => { clearTimeout(t); resolve(); }, { once: true }); });

/** Vor Mitternacht zählt die Nacht zum nächsten Tag. */
const morning = (at) => date(new Date(Date.parse(at) + 12 * 3600000));

const STEPS = { downloading: t('Downloading the new version.'), verifying: t('Checking the new version.'), installing: t('Installing the new version.'), restarting: t('The frame is restarting.') };

export function updateBody(update, draft, signal, done) {
  const box = h('div', { class: 'stapel', role: 'status' });
  const auto = switchField({ label: t('Update automatically at night'), hint: t('If an update fails, the frame goes back to the old version.'), value: draft.value.auto_update, onChange: (v) => draft.set({ auto_update: v }) });
  draft.onReset(() => { auto.value = draft.value.auto_update; });

  const early = switchField({ label: t('Take new versions right away'), hint: t('Also installs preview versions, which may still have bugs. Save first, then “Check now” finds them. When off, the frame waits a few days.'), value: draft.value.update_channel === 'preview', onChange: (v) => draft.set({ update_channel: v ? 'preview' : 'stable' }) });
  draft.onReset(() => { early.value = draft.value.update_channel === 'preview'; });

  const reports = switchField({ label: t('Send diagnostics'), hint: t('Once a day to {service}: version, display type, Pi model, how many updates worked, and the place in the program if it crashes. Never photos, texts, names, place or Wi-Fi. On from the factory, you can switch it off here at any time.', { service: update.service }), value: draft.value.usage_reports !== false, onChange: (v) => draft.set({ usage_reports: reportsValue(draft.saved.usage_reports, v) }) });
  draft.onReset(() => { reports.value = draft.value.usage_reports !== false; });

  const follow = async (target) => {
    const until = Date.now() + 10 * 60000;
    for (;;) {
      await pause(3000, signal);
      if (signal.aborted) return;
      let now = null;
      try { now = await api.get('/api/device/update', { signal, timeout: 5000 }); } catch { /* während des Neustarts still */ }
      if (now?.state === 'failed') { show(now); return; }
      if (now?.current === target) { show(now); done(now); box.prepend(notice({ kind: 'success', title: t('Update done'), text: t('The frame now runs version {target}.', { target }) })); return; }
      if (Date.now() > until) { fill(box, notice({ kind: 'error', title: t('The update isn’t reporting back'), text: t('Wait a few more minutes and reload the page.') })); return; }
      fill(box, spinner(now ? STEPS[now.state] || t('The update is running.') : t('The frame is restarting.')), h('p', { class: 'feld__hinweis' }, t('Keep the plug in. This takes a few minutes.')));
    }
  };
  const search = () => can('POST /api/device/update/check') && button({ label: t('Check now'), icon: 'refresh-cw', busy: t('Searching'), onClick: async () => {
    const now = await api.post('/api/device/update/check', {}, { timeout: 90000, signal });
    show(now); done(now);
    if (!now.available) box.append(h('p', { class: 'feld__hinweis' }, t('Nothing new found.')));
  } });
  function show(u) {
    if (!u.enabled) {
      fill(box, h('p', null, t('The frame runs version {current}.', { current: u.current })),
        h('p', { class: 'feld__hinweis' }, t('This version doesn’t update itself. Whoever built the frame can install a newer one.')));
      return;
    }
    const busy = u.state in STEPS;
    fill(box,
      busy && spinner(STEPS[u.state]),
      u.state === 'failed' && notice({ kind: 'error', title: t('The update didn’t work'), text: `${u.error || ''} ${t('The frame keeps running version {current}.', { current: u.current })}`.trim() }),
      ...(u.failed || []).map((v) => notice({ kind: 'info', text: t('Version {v} did not run here and was rolled back.', { v }) })),
      h('p', null, u.available ? t('Version {available} is here. You have {current}.', { available: u.available, current: u.current }) : t('You have version {current}. Nothing newer is known.', { current: u.current })),
      u.available && u.next_try && h('p', null, t('It will be installed during the night before {next_try}.', { next_try: morning(u.next_try) })),
      h('p', { class: 'feld__hinweis' }, u.last_check ? t('Last checked: {last_check}', { last_check: dayTime(u.last_check) }) : t('Not checked yet.')),
      u.available && u.notes && h('p', { class: 'feld__hinweis zeilen' }, u.notes),
      !busy && h('div', { class: 'knopfreihe' }, u.available && can('POST /api/device/update/install') && button({ label: t('Update to {available}', { available: u.available }), icon: 'download', onClick: () => { confirmDialog({
        title: t('Update to version {available}?', { available: u.available }), text: t('This takes a few minutes. Your photos and pages stay.'),
        confirm: t('Update now'), busy: t('Starting'),
        onConfirm: async () => { await api.post('/api/device/update/install'); fill(box, spinner(t('The update is running.'))); follow(u.available); },
      }); } }), search()),
      u.history?.length > 0 && disclosure({ title: t('Past updates'), children: h('ul', null, u.history.map((x) => h('li', null, t('{installed_at}: version {version}', { installed_at: date(x.installed_at), version: x.version })))) }));
  }
  show(update);
  if (update.state in STEPS && update.available) follow(update.available);
  return remote ? [box] : [box, auto, early, update.enabled && reports]; // ob und wann er selbst sucht, steht nur zu Hause zur Wahl
}

/** Knopf und die Zeile, die danach sagt, wo die Datei liegt. */
function backupButton() {
  const last = h('p', { class: 'feld__hinweis', role: 'status', hidden: true });
  const download = button({ label: t('Download backup'), icon: 'download', busy: t('Putting it together'), onClick: async () => {
    const blob = await api.blob('/api/device/backup', { timeout: 180000 });
    const a = h('a', { href: URL.createObjectURL(blob), download: `eink-display-${new Date().toISOString().slice(0, 10)}.tar` });
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 60000);
    last.hidden = false;
    last.textContent = t('Downloaded {dayTime}. The file is in your downloads.', { dayTime: dayTime(new Date()) });
  } });
  return [h('div', { class: 'knopfreihe' }, download), last];
}

export function backupBody({ managed, reload }) {
  const result = h('div', { class: 'stapel' });
  const restore = async (file) => {
    fill(result);
    if (!/\.tar$/i.test(file.name)) { fill(result, notice({ kind: 'error', text: t('This isn’t a backup. Choose the file that ends in .tar.') })); return; }
    const ok = await confirmDialog({
      title: t('Restore backup?'), danger: true,
      text: t('Pages, photos, albums and schedule will be replaced with what’s in “{name}”. The frame keeps the current state.', { name: file.name }),
      confirm: t('Replace current state'),
    });
    if (!ok) return;
    fill(result, spinner(t('Restoring. Keep this page open.')));
    const data = new FormData();
    data.append('file', file);
    try {
      const r = await api.upload('/api/device/restore', data, { stall: 120000 });
      fill(result, notice({ kind: 'success', title: t('Restored'), text: r.plan ? t('{pages}, {photos} and the schedule are back.', { pages: tn(r.designs, '{n} page', '{n} pages'), photos: tn(r.photos, '{n} photo', '{n} photos') })
        : t('{pages} and {photos} are back.', { pages: tn(r.designs, '{n} page', '{n} pages'), photos: tn(r.photos, '{n} photo', '{n} photos') }) }));
      reload();
    } catch (error) {
      fill(result, notice({ kind: 'error', title: t('Not restored'), text: error.uncertain ? error.message : t('The file doesn’t fit or is damaged. Nothing changed on the frame.') }));
    }
  };
  return [
    h('p', null, t('Saves pages, photos, albums and schedule in one file.')),
    backupButton(),
    notice({ kind: 'warning', title: t('Don’t share the backup'), text: t('It can contain your Wi-Fi password and your calendar’s address.') }),
    managed && filePicker({ label: t('Choose backup and restore'), accept: '.tar,application/x-tar', kind: 'plain', icon: 'upload', onFiles: ([f]) => restore(f) }),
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
    button({ label: t('Restart'), icon: 'refresh-cw', onClick: () => { confirmDialog({
      title: t('Restart the frame?'), text: t('It can’t be reached for about two minutes.'), confirm: t('Restart'), busy: t('One moment'),
      onConfirm: async () => { await api.post('/api/device/restart'); away({ title: t('The frame is restarting'), text: t('This page reloads on its own in about two minutes.') }); waitBack(); },
    }); } }),
    can('POST /api/device/power_off') && button({ label: t('Shut down'), icon: 'power', onClick: () => { confirmDialog({
      title: t('Shut down the frame?'), text: reach.away ? t('Only someone at home can switch it back on, by unplugging it and plugging it back in.') : t('To switch it on, unplug it and plug it back in.'), confirm: t('Shut down'), busy: t('One moment'),
      onConfirm: async () => { await api.post('/api/device/power_off'); away({ title: t('The frame is shutting down'), text: t('Wait a minute, then you can pull the plug.') }); },
    }); } }))];
}

export function resetBody({ away }) {
  const open = () => {
    const keep = checkField({ label: t('Keep my photos'), value: true });
    const sure = checkField({ label: t('I understand that this can’t be undone.') });
    openDialog({
      title: t('Reset the frame?'),
      body: h('div', { class: 'stapel' }, h('p', null, DELETES), backupButton(), keep, sure),
      actions: (d) => [
        button({ label: t('Cancel'), onClick: () => d.close() }),
        button({ label: t('Reset now'), kind: 'danger', busy: t('Resetting'), onClick: async () => {
          if (!sure.value) { sure.setError(t('Please tick the box first.')); sure.input.focus(); return; }
          await api.post('/api/device/reset', { confirm: lang === 'en' ? 'RESET' : 'ZURÜCKSETZEN', keep_photos: keep.value });
          d.close();
          away({ title: t('The frame is being reset'), text: t('In a few minutes the display shows a QR code for setup.') });
        } }),
      ],
    });
  };
  return [h('p', null, DELETES), h('div', { class: 'knopfreihe' }, button({ label: t('Reset frame'), icon: 'trash-2', kind: 'danger', onClick: open }))];
}
const DELETES = t('Pages, schedule, Wi-Fi and password will be deleted.');
