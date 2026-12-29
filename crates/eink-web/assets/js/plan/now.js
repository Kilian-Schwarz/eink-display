// "Gerade": was läuft, anhalten, etwas anderes bis zu einem Zeitpunkt zeigen.
import { can } from '../core/basis.js';
import { h, fill, icon } from '../core/dom.js';
import { choiceField, dateField, timeField } from '../core/fields.js';
import { dayTime, wallNow } from '../core/format.js';
import { editTarget, isFollowing, nowText, pageTitle } from '../core/start.js';
import { onStatus, showNow, frame } from '../core/status.js';
import * as way from '../core/way.js';
import { button, notice, openDialog } from '../core/ui.js';
import { addDays, instant, showText } from './model.js';
import { pickDialog } from './pick.js';
import { t } from '../core/sprache.js';

/** "Bis wann?" -> { until: ISO | null } oder undefined bei Abbruch. */
function untilDialog(data, title, confirm) {
  const today = wallNow(data.zone);
  const later = new Date(Date.now() + 36e5);
  const kind = choiceField({
    label: t('Until when?'), layout: 'liste', value: 'next',
    options: [
      { value: 'next', label: t('Until the schedule next changes'), text: t('One day at most') },
      { value: 'hour', label: t('For one hour') },
      { value: 'night', label: t('Until midnight tonight') },
      { value: 'own', label: t('Until a certain time') },
    ],
    onChange: (v) => { own.hidden = v !== 'own'; },
  });
  const day = dateField({ label: t('Day'), value: today.date, min: today.date });
  const clock = timeField({ label: t('Time|plan'), value: wallNow(data.zone, later).time });
  const own = h('div', { class: 'feld-paar' }, day, clock);
  own.hidden = true;
  const until = () => {
    if (kind.value === 'hour') return later.toISOString();
    if (kind.value === 'night') return instant(addDays(today.date, 1), '00:00', data.zone);
    if (kind.value === 'own') return instant(day.value, clock.value, data.zone);
    return null;
  };
  return openDialog({
    title, body: h('div', { class: 'felder' }, kind, own),
    actions: (d) => [button({ label: t('Cancel'), onClick: () => d.close() }), button({ label: confirm, kind: 'main', onClick: () => {
      if (kind.value === 'own') {
        clock.setError(!day.value || !clock.value ? t('Please enter a day and a time.') : Date.parse(until()) <= Date.now() ? t('That time has already passed.') : null);
        if (!day.value || !clock.value || Date.parse(until()) <= Date.now()) return;
      }
      d.close({ until: until() });
    } })],
  }).result;
}

// Stand von "Jetzt zeigen" je Ansicht: überlebt das Neuzeichnen von "Mein Plan", eine neue Ansicht beginnt leer.
const progressOf = new WeakMap();

/** signal: diese Zeichnung; view: die ganze Ansicht. Ein begonnenes Senden hängt an der Ansicht. */
export function nowCard(data, signal, view = signal) {
  const text = h('div', { class: 'plan-jetzt__text' });
  const actions = h('div', { class: 'knopfreihe' });
  const progress = progressOf.get(view) || h('div');
  progressOf.set(view, progress);
  const el = h('section', { class: 'karte plan-jetzt', aria: { label: t('On the frame right now') } }, text, actions, progress);

  const run = (override) => showNow(override, (s) => fill(progress, notice({ kind: s.phase === 'error' ? 'error' : s.phase === 'done' ? 'success' : 'info', text: s.text })), { signal: view });
  const show = async () => {
    const picked = await pickDialog(data, { title: t('What should the frame show now?'), ask: false, now: true, back: { slot: 'jetzt', label: t('Show now until …') } });
    if (picked) await showUntil(picked);
  };
  const showUntil = async (picked) => {
    const when = await untilDialog(data, t('Show {what}', { what: showText(picked.show, data.catalog, data.plan.playlists) }), t('Show now|plan'));
    if (when) await run({ show: picked.show, until: when.until });
  };
  const pause = async () => {
    const when = await untilDialog(data, t('Hold this picture'), t('Hold picture'));
    if (when) await run({ show: { hold: true }, until: when.until });
  };
  const draw = (status) => {
    if (!status) { fill(text, h('h2', null, t('No word from the frame right now'))); fill(actions); return; }
    const { shown, override, next } = status;
    const now = shown && nowText(status, data.catalog.designs, data.plan);
    fill(text,
      h('h2', null, override ? icon(override.show?.hold ? 'pause' : 'clock', { size: 20 }) : null, shown ? t('Now: {page}', { page: now.page }) : t('No picture yet')),
      shown && h('p', null, override?.show?.hold ? (override.until ? t('On hold until {until}. This picture stays.', { until: dayTime(override.until) }) : t('On hold. This picture stays.')) : now.reason),
      next && !override && h('p', { class: 'plan-leise' }, t('Next change: {at}, {page}', { at: dayTime(next.at), page: pageTitle(next.page, data.catalog.designs, next.label) })));
    const edit = shown && !isFollowing(status) && editTarget(shown.page, data.catalog.designs);
    fill(actions, can('POST /api/show_now') && [
      override && button({ label: t('Back to schedule|plan'), icon: 'play', onClick: () => run(null) }),
      edit && button(edit),
      button({ label: t('Show now until …'), icon: 'clock', onClick: show }),
      !override && shown && button({ label: t('Hold'), icon: 'pause', onClick: pause })]);
  };
  signal.addEventListener('abort', onStatus(draw), { once: true });
  draw(frame.status);
  const made = way.take('jetzt');
  if (made) showUntil(made);
  return el;
}
