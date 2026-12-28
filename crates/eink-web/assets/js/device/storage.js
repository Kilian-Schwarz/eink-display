// Speicher: was die Karte belegt und was Platz schafft. Gelöscht wird nur auf Wunsch.
import { can } from '../core/basis.js';
import { fill, h } from '../core/dom.js';
import { api } from '../core/api.js';
import { bytes, date } from '../core/format.js';
import { MONTHS } from '../core/pickups.js';
import { lang, t, tn } from '../core/sprache.js';
import { checkField } from '../core/fields.js';
import { button, load, notice, openDialog, skeleton } from '../core/ui.js';

const PARTS = [['photos', t('Photos')], ['trash', t('Trash')], ['versions', t('Earlier versions')], ['cache', t('Cache')], ['safety', t('Safety copies')], ['other', t('Pages, fonts, settings')]];
const LEVELS = {
  low: { kind: 'info', title: t('Space is slowly running down'), text: t('There is still enough. Below you can see what frees up space.') },
  tight: { kind: 'warning', title: t('Space is getting tight'), text: t('The frame now empties its cache by itself. It does not touch photos or earlier versions.') },
  full: { kind: 'error', title: t('The memory card is almost full'), text: t('You can only add photos again once there is space. You can still save pages and settings.') },
};
const EVENTS = { start: t('Started'), update: t('New version'), panel_full: t('Picture change'), panel_partial: t('Clock moved on'), photo_added: t('Photos added'), optimized: t('Photos made smaller'), storage_low: t('Space was tight'), panel_failed: t('Display did not respond'), line_lost: t('Connection to the server lost') };

const numbers = (rows) => h('dl', { class: 'device-zahlen' }, rows.map(([k, v]) => h('div', null, h('dt', null, k), h('dd', null, v))));

/** Ergebnis des Laufs in Zahlen: { small, saved, differs } */
export function tally(items) {
  const small = items.filter((i) => i.result === 'smaller');
  return { small: small.length, saved: small.reduce((n, i) => n + i.before - i.after, 0), differs: items.filter((i) => i.result === 'differs').length };
}

/** "12.2026", "December 2026" */
const monthOf = (period) => (lang === 'en' ? `${MONTHS[Number(period.slice(5)) - 1]} ${period.slice(0, 4)}` : `${period.slice(5)}.${period.slice(0, 4)}`);

/** Tagesprotokoll zu Zeilen, neueste zuerst. Fehler und Warnungen aller Programmteile zusammen. */
export function diaryRows({ periods }) {
  return Object.entries(periods).sort(([a], [b]) => (a < b ? 1 : -1)).map(([period, events]) => {
    const parts = Object.keys(EVENTS).filter((k) => events[k]).map((k) => (events[k].note ? `${EVENTS[k]} (${events[k].note})` : `${EVENTS[k]}: ${events[k].n}`));
    const count = (word) => Object.entries(events).filter(([k]) => k.startsWith(word)).reduce((n, [, e]) => n + e.n, 0);
    if (count('error_')) parts.push(tn(count('error_'), '{n} error', '{n} errors'));
    if (count('warn_')) parts.push(tn(count('warn_'), '{n} warning', '{n} warnings'));
    const label = period.length === 10 ? date(`${period}T12:00:00Z`) : period.length === 7 ? monthOf(period) : period;
    return [label, parts.join(', ')];
  }).filter(([, text]) => text);
}

export function storageBody({ signal }) {
  const area = h('div');
  let timer;
  signal.addEventListener('abort', () => clearTimeout(timer));
  const reload = () => load(area, (s) => api.get('/api/device/storage', { signal: s }), { signal, placeholder: () => skeleton('zeilen', 5), render });
  const act = (label, busy, run) => button({ label, busy, small: true, onClick: async () => { await run(); await reload(); } });

  function photos(state) {
    if (!state) return null;
    const box = h('div', { class: 'stapel', role: 'status' });
    const start = async (body) => { await api.post('/api/device/storage/optimize', body); await reload(); };
    const sum = tally(state.items);
    if (state.running) {
      const at = { n: state.items.length, total: state.total };
      fill(box, h('p', null, state.apply ? t('Making photos smaller: {n} of {total}. You can leave this page.', at) : t('Checking photos: {n} of {total}. You can leave this page.', at)),
        act(t('Stop'), t('Stopping'), () => api.delete('/api/device/storage/optimize')));
      clearTimeout(timer);
      timer = setTimeout(async () => {
        let now;
        try { now = (await api.get('/api/device/storage', { signal })).optimize; } catch { now = state; }
        if (signal.aborted) return;
        if (now?.running) box.replaceWith(photos(now)); else reload();
      }, 5000);
      return box;
    }
    const again = button({ label: state.done ? t('Check again') : t('Check photos'), small: true, busy: t('One moment'), onClick: () => start({ apply: false }) });
    if (!state.done) { fill(box, h('p', null, t('Older photos are often stored larger than the display can show. The check does not change anything yet.')), again); return box; }
    if (state.apply) { fill(box, h('p', null, sum.small ? tn(sum.small, 'Done: {n} photo now takes up {size} less.', 'Done: {n} photos now take up {size} less in total.', { size: bytes(sum.saved) }) : t('Done: All photos were already small enough.')), again); return box; }
    fill(box, h('p', null, sum.small ? tn(sum.small, '{n} photo can become {size} smaller without a visible change on the display.', '{n} photos can become {size} smaller in total without a visible change on the display.', { size: bytes(sum.saved) }) : t('There is nothing to make smaller.')),
      sum.differs > 0 && h('p', { class: 'feld__hinweis' }, tn(sum.differs, '{n} photo stays as it is. Smaller, it would look different on the display.', '{n} photos stay as they are. Smaller, they would look different on the display.')),
      sum.small > 0 && h('details', null, h('summary', null, t('Which photos?')), h('ul', null, state.items.filter((i) => i.result === 'smaller').map((i) => h('li', null, t('{name}: {before} becomes {after}', { name: i.name, before: bytes(i.before), after: bytes(i.after) }))))),
      h('div', { class: 'knopfreihe' }, sum.small > 0 && button({ label: t('Make photos smaller'), kind: 'main', onClick: () => confirmSmaller(start) }), again));
    return box;
  }

  function render(s) {
    const share = Math.min(100, Math.max(1, Math.round(((s.total - s.free) / s.total) * 100)));
    const tips = [
      s.trash.files > 0 && h('div', { class: 'device-tipp' }, h('p', null, t('The trash holds {bytes}.', { bytes: bytes(s.trash.bytes) })), button({ label: t('View trash'), href: '#fotos/papierkorb', small: true })),
      s.safety.bytes > 1e6 && can('POST /api/device/storage/clear') && h('div', { class: 'device-tipp' }, h('p', null, t('After restoring a backup, the frame keeps what was there before.')), act(t('Delete previous state'), t('Deleting'), () => api.post('/api/device/storage/clear', { what: 'before_restore' }))),
      s.cache.bytes > 5e6 && can('POST /api/device/storage/clear') && h('div', { class: 'device-tipp' }, h('p', null, t('The cache ({bytes}) rebuilds itself. Pages then load more slowly once.', { bytes: bytes(s.cache.bytes) })), act(t('Empty cache'), t('Emptying'), () => api.post('/api/device/storage/clear', { what: 'cache' }))),
    ];
    const log = h('div');
    const more = can('GET /api/device/diary') && button({ label: t('Show daily log'), small: true, busy: t('One moment'), onClick: async () => { const rows = diaryRows(await api.get('/api/device/diary', { signal })); fill(log, rows.length ? h('ul', { class: 'device-protokoll' }, rows.map(([when, what]) => h('li', null, h('strong', null, when), h('span', null, what)))) : h('p', null, t('No entries yet.'))); more.hidden = true; } });
    return h('div', { class: 'stapel' },
      LEVELS[s.level] && notice(LEVELS[s.level]),
      h('p', null, t('{free} of {total} free.', { free: bytes(s.free), total: bytes(s.total) })),
      h('progress', { class: 'device-balken', max: 100, value: share, aria: { label: t('Storage used') } }),
      numbers(PARTS.map(([key, label]) => [label, s[key].files ? bytes(s[key].bytes) : t('empty')])),
      h('p', { class: 'feld__hinweis' }, t('The operating system uses the rest. The frame never deletes photos or earlier versions by itself.')),
      tips, can('POST /api/device/storage/optimize') && [s.optimize && h('h3', null, t('Store photos smaller')), photos(s.optimize)], more && h('h3', null, t('Daily log')), more, log);
  }
  reload();
  return area;
}

function confirmSmaller(start) {
  const sure = checkField({ label: t('I have downloaded a current backup.') });
  openDialog({
    title: t('Make photos smaller?'),
    body: h('div', { class: 'stapel' }, h('p', null, t('The files are replaced with smaller ones. They look the same on the display, but the large originals are gone afterwards.')), sure),
    actions: (d) => [
      button({ label: t('Cancel'), onClick: () => d.close() }),
      button({ label: t('Make smaller'), kind: 'main', busy: t('One moment'), onClick: async () => {
        if (!sure.value) { sure.setError(t('Download the backup first, then check the box.')); sure.input.focus(); return; }
        await start({ apply: true, backed_up: true });
        d.close();
      } }),
    ],
  });
}
