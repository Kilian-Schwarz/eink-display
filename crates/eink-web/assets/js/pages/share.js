// Eine Seite als Datei speichern und wieder einlesen.
import { api, url } from '../core/api.js';
import { fill, h } from '../core/dom.js';
import { filePicker, switchField } from '../core/fields.js';
import { listed } from '../core/format.js';
import { panelView, renderPage } from '../core/panel.js';
import { button, load, notice, openDialog, problem, skeleton, spinner } from '../core/ui.js';
import { once } from './entwurf.js';
import { t, tn } from '../core/sprache.js';

/** Sagt, was in die Datei kommt, und speichert sie. */
export async function saveAsFile({ id, name }, { signal } = {}) {
  let private_ = false;
  const area = h('div', { class: 'stapel' });
  const link = button({ label: t('Save file'), icon: 'download', kind: 'main', href: '#' });
  link.setAttribute('download', '');
  const dialog = openDialog({ title: t('Save “{name}” as a file', { name }), body: area, actions: (d) => [button({ label: t('Close'), onClick: () => d.close() }), link] });
  const draw = () => {
    link.href = `${url`/api/designs/${id}/file`}?private=${private_ ? 1 : 0}`;
    return load(area, (s) => api.get(`${url`/api/designs/${id}/file/info`}?private=${private_ ? 1 : 0}`, { signal: s }), {
      signal, placeholder: () => skeleton('zeilen', 3),
      render: (info) => {
        const content = [info.text ? t('the page with its layout and all the texts, names and events you entered') : t('the page with its layout'),
          info.photos > 0 && tn(info.photos, '{n} photo (without location and caption)', '{n} photos (without location and captions)'),
          info.fonts.length > 0 && (info.fonts.length === 1 ? t('the font {names}', { names: info.fonts[0] }) : t('the fonts {names}', { names: info.fonts.join(', ') })),
          private_ && info.private.length > 0 && listed(info.private)].filter(Boolean);
        const private_switch = info.private.length > 0 && switchField({ label: t('Include private details'), hint: t('This page contains {things}. Only turn this on if you keep the file to yourself.', { things: listed(info.private) }), value: private_, onChange: (v) => { private_ = v; draw(); } });
        return [h('p', null, h('strong', null, t('The file contains:'))), h('ul', { class: 'liste-punkte' }, content.map((x) => h('li', null, x))),
          h('p', null, info.private.length && !private_ ? t('Not included: {things}. Your Home Assistant access is never included.', { things: listed(info.private) }) : t('Your Home Assistant access and your password are never included.')),
          info.notes.map((text) => notice({ kind: 'info', text })), private_switch];
      },
    });
  };
  await draw();
  await dialog.result;
}

const GAPS = {
  calendar: t('your calendar'), hass: t('the connection to Home Assistant (under Settings)'), devices: t('the devices from Home Assistant'),
  place: t('your place (under Settings)'), feed: t('the address of the news site'), date: t('the date of the countdown'), url: t('the address for the value from the internet'), wifi: t('Wi-Fi name and password for the code'),
};
const send = (path, file, signal) => { const form = new FormData(); form.append('file', file, 'seite.rahmenseite'); return api.upload(path, form, { signal, stall: 180000 }); };

/** Datei aussuchen, ansehen, übernehmen. open(id) öffnet die neue Seite. */
export async function readFromFile({ signal, open, done }) {
  const area = h('div', { class: 'stapel' });
  const dialog = openDialog({ title: t('Open a page from a file'), body: area, wide: true });
  const urls = [];
  const clear = () => { for (const u of urls.splice(0)) URL.revokeObjectURL(u); };
  const pick = (error) => fill(area,
    h('p', null, t('Choose a file made with “Save as file”, from this or another frame. You will see what is in it before you add it.')),
    error && problem(error),
    filePicker({ label: t('Choose file'), icon: 'upload', accept: '.rahmenseite,.tar,application/x-tar', onFiles: ([file]) => preview(file) }));
  const preview = async (file) => {
    fill(area, spinner(t('Checking the file')));
    let private_ = false;
    let home = false;
    let info;
    try { info = await send('/api/page-file/check?private=0', file, signal); } catch (error) { pick(error); return; }
    clear();
    const view = panelView({ alt: t('Preview of the page “{name}”', { name: info.design.name }) });
    const photos = info.photos.map((p) => { const u = URL.createObjectURL(file.slice(p.offset, p.offset + p.size, p.png ? 'image/png' : 'image/jpeg')); urls.push(u); return { u, existing: p.existing }; });
    const fresh = photos.filter((p) => !p.existing).length;
    const fonts = info.fonts.filter((f) => !f.existing).length;
    const comes = [t('a new page. Your existing pages stay as they are.'),
      fresh > 0 && tn(fresh, '{n} new photo', '{n} new photos'),
      photos.length - fresh > 0 && tn(photos.length - fresh, '{n} photo is already here and will not be saved again', '{n} photos are already here and will not be saved again'),
      fonts > 0 && tn(fonts, '{n} new font', '{n} new fonts')].filter(Boolean);
    const pages = () => api.get('/api/designs', { signal }).then((a) => a.designs);
    const make = once(pages, pages().then((l) => l.map((x) => x.id), () => null));
    const take = button({ label: t('Add page'), kind: 'main', busy: t('Adding|page'), onClick: async () => {
      // Gibt es den Namen schon, hängt der Rahmen eine Zahl an. Was noch fehlt, weiß nur die verlorene Antwort.
      const made = await make(() => send(`/api/page-file/import?private=${private_ ? 1 : 0}&home=${private_ && home ? 1 : 0}`, file, signal), (x) => x.name.startsWith(info.design.name.trim().slice(0, 80)));
      done?.();
      finished(made);
    } });
    const homeSwitch = info.home.length > 0 && h('div', { class: 'stapel', hidden: true },
      notice({ kind: 'warning', title: t('The file contains addresses from a home network'), text: t('{addresses}. The frame would fetch these regularly in your home. They stay empty unless you agree.', { addresses: info.home.join(', ') }) }),
      switchField({ label: t('Fetch these addresses'), hint: t('Only turn this on if you know them.'), value: false, onChange: (v) => { home = v; } }));
    fill(area,
      h('h3', null, info.design.name), view,
      h('p', { class: 'feld__hinweis' }, fresh > 0 ? t('Photos this frame does not have yet are missing from the preview. You can see them below.') : t('This is how the page looks on this frame.')),
      photos.length > 0 && h('ul', { class: 'pages-dateifotos', aria: { label: t('Photos in the file') } }, photos.map((p) => h('li', null, h('img', { src: p.u, alt: p.existing ? t('Photo, already here') : t('New photo') }), h('small', null, p.existing ? t('already here') : t('new'))))),
      h('p', null, h('strong', null, t('This will be added:'))), h('ul', { class: 'liste-punkte' }, comes.map((x) => h('li', null, x))),
      info.private.length > 0 && switchField({ label: t('Use private details from the file'), hint: t('The file contains {things}. Only turn this on if the file is yours or you trust the person it came from.', { things: listed(info.private) }), value: false, onChange: (v) => { private_ = v; if (homeSwitch) homeSwitch.hidden = !v; } }), homeSwitch,
      h('div', { class: 'knopfreihe' }, take, button({ label: t('Another file'), onClick: () => { clear(); pick(); } })));
    try { await view.show(await renderPage({ inline: info.design }, { clientId: 'datei', signal })); } catch (error) { if (error.kind !== 'aborted' && error.status !== 409) view.replaceWith(notice({ kind: 'warning', text: t('The preview is not working right now. {message}', { message: error.message }) })); }
  };
  const finished = (made) => {
    clear();
    const gaps = (made.missing || []).map((g) => GAPS[g]).filter(Boolean);
    fill(area,
      notice({ kind: 'success', title: t('Added'), text: t('The page is called “{name}”.', { name: made.name }) }),
      gaps.length > 0 && notice({ kind: 'warning', title: t('To show everything, you still need:'), text: `${listed(gaps)}.` }),
      h('div', { class: 'knopfreihe' }, button({ label: gaps.length ? t('Open and complete page') : t('Open page'), kind: 'main', onClick: () => { dialog.close(); open(made.id); } }), button({ label: t('Done'), onClick: () => dialog.close() })));
  };
  pick();
  await dialog.result;
  clear();
}
