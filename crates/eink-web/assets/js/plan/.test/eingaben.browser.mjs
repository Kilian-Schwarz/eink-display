// Eingaben in Plan und Diashow dürfen nicht verloren gehen. Läuft im Browser gegen den Entwicklungsserver:
//   node dev/server.mjs 4313 &
//   PLAYWRIGHT=/pfad/zu/node_modules/playwright node assets/js/plan/.test/eingaben.browser.mjs [webkit|chromium] [Name …]
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';

const pw = createRequire(import.meta.url)(process.env.PLAYWRIGHT || 'playwright');
const BASE = process.env.BASE || 'http://localhost:4313';
const [engine = 'chromium', ...only] = process.argv.slice(2);
const PHOTO = fileURLToPath(new URL('../../../../dev/bilder/foto-1.jpg', import.meta.url));
const wait = (ms) => new Promise((r) => { setTimeout(r, ms); });
const json = (body, status = 200) => ({ status, contentType: 'application/json', body: JSON.stringify(body) });

/** Eigener Plan je Test. opts: delay, trim, lose (so viele Antworten gehen nach dem Speichern verloren). */
async function planMock(page, opts = {}) {
  const state = { rev: 1, plan: (await (await fetch(`${BASE}/api/plan`)).json()).plan, puts: [], ...opts };
  state.plan.entries = state.plan.entries.filter((e) => ['e-advent', 'e-abend', 'e-nacht'].includes(e.id));
  await page.route(/\/api\/plan(\?.*)?$/, async (route) => {
    const req = route.request();
    if (req.method() === 'GET') return route.fulfill(json({ plan: state.plan, rev: String(state.rev), overlaps: [] }));
    const body = req.postDataJSON();
    await wait(state.delay || 0);
    if (state.fail > 0) { state.fail--; return route.fulfill(json({ code: 'server', message: 'kaputt' }, 500)); }
    if (body.rev !== String(state.rev)) return route.fulfill(json({ code: 'conflict', message: 'conflict' }, 409));
    state.puts.push(body.plan);
    state.plan = body.plan;
    if (state.trim) for (const x of [...state.plan.entries, ...state.plan.playlists]) x.name = x.name.trim();
    state.rev++;
    if (state.lose > 0) { state.lose--; return route.abort(); }
    return route.fulfill(json({ plan: state.plan, rev: String(state.rev), overlaps: [] }));
  });
  return state;
}

/** Fotos mit einem Hochladen, nach dem die neue Liste erst nach `slow` ms kommt. */
async function photoMock(page, { slow = 0, upload = 0, many = 0 } = {}) {
  const first = (await (await fetch(`${BASE}/api/photos?limit=500&page=1`)).json()).photos;
  const photos = [...first, ...Array.from({ length: many }, (_, i) => ({ ...first[0], filename: `viel-${i}.jpg`, albums: [] }))];
  const state = { albums: [], sent: false };
  await page.route(/\/api\/photos(\?.*)?$/, async (route) => {
    if (route.request().method() === 'POST') {
      await wait(upload);
      photos.push({ ...first[0], filename: 'neu.jpg', original_name: 'Neu.jpg', albums: [], hidden: false });
      state.sent = true;
      return route.fulfill(json({ filename: 'neu.jpg', warnings: [] }));
    }
    if (state.sent) await wait(slow);
    return route.fulfill(json({ photos, total: photos.length }));
  });
  await page.route(/\/api\/albums$/, (route) => {
    if (route.request().method() !== 'POST') return route.fallback();
    const album = { id: 'a-neu', ...route.request().postDataJSON() };
    state.albums.push(album);
    return route.fulfill(json(album));
  });
  return state;
}

const go = async (page, hash) => { await page.goto(`${BASE}/designer${hash}`); };
const button = (page, name) => page.getByRole('button', { name, exact: true });
const from = (page) => page.getByLabel('From', { exact: true });
const pickPage = (scope) => scope.getByRole('button', { name: /Wochenplan/ }).first().click();
/** Tippt nur, wenn das Feld gerade angenommen wird; ein gesperrtes Feld verliert nichts. */
const tryFill = (field, text) => field.fill(text, { timeout: 300 }).then(() => true, () => false);

async function newSequence(page) {
  await go(page, '#plan/abfolge/neu');
  await page.getByLabel('Name', { exact: true }).fill('Meine Folge');
  await button(page, 'Add').click();
  await pickPage(page.locator('dialog'));
  await page.locator('.plan-teil').waitFor();
}

const tests = {
  async 'Diashow: Start scheitert, danach Angetipptes kommt mit'(page) {
    const plan = await planMock(page, { fail: 1 });
    const photos = await photoMock(page);
    await go(page, '#fotos');
    await button(page, 'New slideshow').click();
    const dialog = page.locator('dialog');
    await dialog.locator('.kacheln li').first().waitFor();
    await dialog.getByRole('button', { name: /^Pick individual ones/ }).click();
    const boxes = dialog.locator('.photos-auswahl__bild input');
    await boxes.nth(0).check();
    await boxes.nth(1).check();
    await dialog.getByRole('button', { name: 'Start slideshow' }).click();
    await dialog.locator('.meldung--error').first().waitFor();
    const shownOwn = await boxes.count() > 0 && await boxes.nth(2).isVisible();
    if (shownOwn) await boxes.nth(2).check();
    await dialog.getByRole('button', { name: 'Start slideshow' }).click();
    await wait(1500);
    assert.equal(plan.puts.length, 1);
    const id = plan.plan.default.type === 'album' ? plan.plan.default.id : plan.plan.playlists.find((p) => p.id === plan.plan.default.id).items[0].id;
    const album = photos.albums.findLast((a) => a.id === id);
    assert.equal(album.photos.length, shownOwn ? 3 : 2, 'was angekreuzt ist, läuft auch');
  },
  async 'Neuer Eintrag: halbe Uhrzeit wird nicht gespeichert'(page) {
    const state = await planMock(page);
    await go(page, '#plan/neu?vorlage=woche');
    await pickPage(page);
    await button(page, 'Next').click();
    await page.getByLabel('Name', { exact: true }).fill('Mein Name');
    await button(page, 'Change when').click();
    await from(page).fill('');
    await page.goBack(); // zurück zu „Fertig“, ohne „Weiter“
    await wait(500);
    if (await button(page, 'Done').isVisible()) { await button(page, 'Done').click(); await wait(800); }
    assert.equal(state.puts.length, 0, JSON.stringify(state.puts.at(-1)?.entries.at(-1)?.when));
  },
  async 'Abfolge anlegen: Antwort geht verloren, zweiter Versuch legt nicht doppelt an'(page) {
    const state = await planMock(page, { lose: 1 });
    const before = state.plan.playlists.length;
    await newSequence(page);
    await button(page, 'Create sequence').click();
    await page.locator('.meldung--error').first().waitFor();
    await button(page, 'Create sequence').click();
    await wait(1500);
    assert.equal(state.plan.playlists.length - before, 1);
  },
  async 'Abfolge anlegen: während des Speicherns Getipptes geht nicht unter'(page) {
    const state = await planMock(page, { delay: 1200 });
    const before = state.plan.playlists.length;
    await newSequence(page);
    await button(page, 'Create sequence').click();
    await wait(200);
    const typed = await tryFill(page.getByLabel('Name', { exact: true }), 'Meine Folge 2');
    await wait(2000);
    const ask = button(page, 'Save and continue');
    if (await ask.isVisible()) { await ask.click(); await wait(2000); }
    assert.equal(state.plan.playlists.length - before, 1, 'genau eine neue Abfolge');
    if (typed) assert.equal(state.plan.playlists.at(-1).name, 'Meine Folge 2');
  },
  async 'Neuer Eintrag: Antwort geht verloren, zweiter Versuch legt nicht doppelt an'(page) {
    const state = await planMock(page, { lose: 1 });
    await go(page, '#plan/neu?vorlage=woche');
    await pickPage(page);
    await button(page, 'Next').click();
    await button(page, 'Done').click();
    await page.locator('.meldung--error').first().waitFor();
    await button(page, 'Done').click();
    await wait(1500);
    assert.equal(state.plan.entries.length, 4);
  },
  async 'Neuer Eintrag: während des Speicherns Getipptes geht nicht unter'(page) {
    const state = await planMock(page, { delay: 1200 });
    await go(page, '#plan/neu?vorlage=woche');
    await pickPage(page);
    await button(page, 'Next').click();
    await button(page, 'Done').click();
    await wait(200);
    const typed = await tryFill(page.getByLabel('Name', { exact: true }), 'Spaet getippt');
    await wait(2000);
    const ask = button(page, 'Save and continue');
    if (await ask.isVisible()) { await ask.click(); await wait(2000); }
    if (typed) assert.ok(state.plan.entries.some((e) => e.name === 'Spaet getippt'));
    assert.equal(state.plan.entries.length, 4);
  },
  async 'Neuer Eintrag: anderer Anlass und zurück behält Zeiten und Namen'(page) {
    await planMock(page);
    await go(page, '#plan/neu?vorlage=woche');
    await pickPage(page);
    await from(page).fill('07:15');
    await button(page, 'Next').click();
    await page.getByLabel('Name', { exact: true }).fill('Mein Name');
    await button(page, 'Change when').click();
    await button(page, 'Choose a different occasion').click();
    await page.getByRole('button', { name: /^Every week/ }).click();
    assert.equal(await from(page).inputValue(), '07:15');
    await button(page, 'Next').click();
    assert.equal(await page.getByLabel('Name', { exact: true }).inputValue(), 'Mein Name');
  },
  async 'Neuer Eintrag: „jedes Jahr“ an und aus behält das Jahr'(page) {
    await planMock(page);
    await go(page, '#plan/neu?vorlage=tage');
    await pickPage(page);
    await page.getByLabel('First day').fill('2029-03-01');
    await page.getByLabel('Last day').fill('2029-03-05');
    const repeat = page.getByRole('switch', { name: 'Repeat every year' });
    await repeat.click();
    await repeat.click();
    assert.equal(await page.getByLabel('First day').inputValue(), '2029-03-01');
    assert.equal(await page.getByLabel('Last day').inputValue(), '2029-03-05');
  },
  async 'Eintrag ändern: „Wann“ umschalten und zurück behält die Zeiten'(page) {
    await planMock(page);
    await go(page, '#plan/e-abend');
    await from(page).fill('17:30');
    await page.getByRole('radio', { name: 'Special days' }).check();
    await page.getByRole('radio', { name: 'Every week' }).check();
    assert.equal(await from(page).inputValue(), '17:30');
  },
  async 'Eintrag ändern: zweites Speichern nach Kürzung durch den Rahmen'(page) {
    const state = await planMock(page, { trim: true });
    await go(page, '#plan/e-abend');
    const name = page.getByLabel('Name', { exact: true });
    await name.fill('Abend ');
    await button(page, 'Save').click();
    await wait(600);
    await name.fill('Abend zwei');
    await button(page, 'Save').click();
    await wait(600);
    assert.equal(state.plan.entries.find((e) => e.id === 'e-abend').name, 'Abend zwei');
  },
  async 'Eintrag ändern: ohne Wochentag wird nicht als „jeden Tag“ gespeichert'(page) {
    const state = await planMock(page);
    await go(page, '#plan/e-abend');
    for (const day of ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday']) await page.getByRole('checkbox', { name: day }).evaluate((el) => el.click());
    await button(page, 'Save').click();
    await wait(600);
    assert.equal(state.puts.length, 0);
    await page.getByText('Choose at least one day.').first().waitFor({ timeout: 1000 });
  },
  async 'Mein Plan: Schalten und gleich Verschieben behält beides'(page) {
    const state = await planMock(page, { delay: 900 });
    await go(page, '#plan');
    await page.getByRole('switch', { name: 'Nachtbild turned on' }).click();
    await page.getByRole('button', { name: '“Fotos am Abend” move down' }).click();
    await wait(3500);
    assert.equal(state.plan.entries.find((e) => e.id === 'e-nacht').enabled, false, 'ausgeschaltet');
    assert.deepEqual(state.plan.entries.map((e) => e.id), ['e-advent', 'e-nacht', 'e-abend']);
  },
  async 'Verlauf: Rückgängig behält, was ein anderes Gerät inzwischen angelegt hat'(page) {
    const state = await planMock(page);
    const old = { ...state.plan, entries: state.plan.entries.slice(1) };
    await page.route(/\/api\/plan\/history\/[^/?]+$/, (route) => route.fulfill(json({ timestamp: '2026-12-20T18-20-00', plan: old })));
    await go(page, '#plan/verlauf/2026-12-20T18-20-00');
    await button(page, 'Restore this schedule').waitFor();
    state.plan = { ...state.plan, entries: [...state.plan.entries, { ...state.plan.entries[2], id: 'e-fremd', name: 'Vom anderen Gerät' }] };
    state.rev++;
    await button(page, 'Restore this schedule').click();
    await button(page, 'Undo').click();
    await wait(800);
    assert.ok(state.plan.entries.some((e) => e.id === 'e-fremd'));
  },
  async 'Diashow: Name behält den Fokus, während ein Foto hochlädt'(page) {
    await planMock(page);
    await photoMock(page, { upload: 800 });
    const dialog = await slideshow(page);
    await dialog.locator('input[type=file][multiple]').first().setInputFiles(PHOTO);
    const name = dialog.getByLabel('Name (optional)');
    await name.click();
    await name.pressSequentially('Ur');
    await wait(2500);
    assert.equal(await name.evaluate((el) => el === document.activeElement), true);
    assert.equal(await name.inputValue(), 'Ur');
  },
  async 'Diashow: Liste springt beim Nachladen nicht nach oben'(page) {
    await planMock(page);
    await photoMock(page, { upload: 500, many: 30 });
    const dialog = await slideshow(page);
    const list = dialog.locator('.diashow__fotos');
    await dialog.locator('input[type=file][multiple]').first().setInputFiles(PHOTO);
    const set = await list.evaluate((el) => { el.scrollTop = 60; return el.scrollTop; });
    assert.ok(set > 0, 'Liste lässt sich rollen');
    await wait(2000);
    assert.ok(await list.evaluate((el) => el.scrollTop) >= set);
    assert.ok(await list.locator('input').count() > 24, 'nach den ersten 24 kommen weitere');
  },
  async 'Diashow: gleich nach dem Hochladen übernehmen nimmt das neue Foto mit'(page) {
    await planMock(page);
    const state = await photoMock(page, { slow: 2500 });
    const dialog = await slideshow(page);
    await dialog.locator('input[type=file][multiple]').first().setInputFiles(PHOTO);
    await dialog.getByText('The photo is saved on the frame.').waitFor();
    await dialog.getByRole('button', { name: 'Use this' }).click();
    await wait(4000);
    assert.deepEqual(state.albums[0]?.photos, ['neu.jpg']);
  },
  async 'Diashow: Einstellungen der Erinnerungen bleiben beim Umwählen'(page) {
    await planMock(page);
    await photoMock(page);
    const dialog = await slideshow(page, false);
    await dialog.getByRole('button', { name: /^Memories/ }).click();
    const line = dialog.getByRole('switch', { name: 'Write text on the picture' });
    await line.click();
    await dialog.getByRole('button', { name: /^All photos/ }).click();
    await dialog.getByRole('button', { name: /^Memories/ }).click();
    assert.equal(await line.isChecked(), false);
  },
  async 'Start: Diashow bleibt offen, wenn das Einplanen scheitert'(page) {
    const state = await planMock(page, { fail: 1 });
    await photoMock(page);
    await go(page, '#start');
    await button(page, 'New slideshow').click();
    const dialog = page.locator('dialog');
    await dialog.getByRole('radio', { name: 'Every hour' }).check();
    await dialog.getByRole('button', { name: 'Start slideshow' }).click();
    await wait(1500);
    assert.equal(await dialog.getByRole('radio', { name: 'Every hour' }).isChecked(), true);
    await dialog.getByRole('button', { name: 'Start slideshow' }).click();
    await page.getByText(/Slideshow “All photos” is running/).waitFor();
    assert.equal(state.plan.playlists.filter((p) => p.every_minutes === 60 && p.items[0].id === 'alle').length, 1);
  },
  async 'Start: Ein Tipp geht nicht verloren, wenn die Seite dabei fertig lädt'(page) {
    let free;
    const gate = new Promise((r) => { free = r; });
    await page.route(/\/api\/status$/, async (route) => { await gate; await route.continue().catch(() => {}); });
    await go(page, '#start');
    const other = button(page, 'Show something else');
    await other.scrollIntoViewIfNeeded();
    await wait(1000);
    const box = await other.boundingBox();
    await page.mouse.move(box.x + 20, box.y + 6);
    await page.mouse.down();
    free();
    await wait(1200);
    await page.mouse.up();
    await page.locator('dialog[open]').waitFor();
    await page.locator('.schild__zeit').waitFor({ state: 'attached' }); // danach kommt das Zurückgehaltene
  },
  async 'Seiten: Diashow-Seite bleibt offen und entsteht nur einmal'(page) {
    await photoMock(page);
    const made = [];
    let lose = 1;
    await page.route(/\/api\/designs$/, async (route) => {
      const answer = await (await fetch(`${BASE}/api/designs`)).json();
      if (route.request().method() !== 'POST') return route.fulfill(json({ designs: [...answer.designs, ...made] }));
      const body = route.request().postDataJSON();
      made.push({ ...answer.designs[0], id: `d-${made.length}`, name: body.name, active: false });
      if (lose > 0) { lose--; return route.abort(); }
      return route.fulfill(json(made.at(-1)));
    });
    await go(page, '#seiten');
    await button(page, 'New slideshow').click();
    const dialog = page.locator('dialog');
    await dialog.getByRole('button', { name: 'Create page' }).click();
    await wait(1500);
    await dialog.getByRole('button', { name: 'Create page' }).click({ timeout: 2000 });
    await wait(1500);
    assert.equal(made.length, 1);
    assert.match(page.url(), /#seiten\/d-0/);
  },
  async 'Eintrag kopieren: Antwort geht verloren, zweiter Versuch kopiert nicht doppelt'(page) {
    const state = await planMock(page, { lose: 1 });
    await go(page, '#plan/e-abend');
    await button(page, 'Copy entry').click();
    await page.locator('.meldung--error').first().waitFor();
    await button(page, 'Copy entry').click();
    await wait(1500);
    assert.equal(state.plan.entries.length, 4);
  },
  async 'Abfolge kopieren: Antwort geht verloren, zweiter Versuch kopiert nicht doppelt'(page) {
    const state = await planMock(page, { lose: 1 });
    const before = state.plan.playlists.length;
    await go(page, '#plan/abfolge/p-abend');
    await button(page, 'Copy sequence').click();
    await page.locator('.meldung--error').first().waitFor();
    await button(page, 'Copy sequence').click();
    await wait(1500);
    assert.equal(state.plan.playlists.length - before, 1);
  },
  async 'Jetzt zeigen: geht nicht verloren, wenn „Mein Plan“ neu zeichnet'(page) {
    await planMock(page, { delay: 2500 });
    const sent = [];
    page.on('request', (r) => { if (r.method() === 'POST' && r.url().endsWith('/api/show_now')) sent.push(r.postDataJSON()); });
    await go(page, '#plan');
    await page.getByRole('switch', { name: 'Nachtbild turned on' }).click();
    await button(page, 'Show now until …').click();
    await pickPage(page.locator('dialog'));
    await wait(3000);
    await page.locator('dialog').getByRole('button', { name: 'Show now' }).click();
    await wait(1000);
    assert.equal(sent.length, 1, 'gesendet');
    assert.ok(await page.locator('.plan-jetzt .meldung').count() > 0, 'Stand ist zu sehen');
  },
  async 'Kalender: Jahr tippen lädt nicht mitten in der Eingabe neu'(page) {
    if (engine !== 'chromium') return 'nur Chromium (Tippen in Datumsfelder)';
    await planMock(page);
    await go(page, '#plan/kalender?tag=2026-12-29');
    const field = page.getByLabel('Pick a day');
    await field.focus();
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.type('2027', { delay: 150 });
    await wait(500);
    assert.equal(await page.getByLabel('Pick a day').inputValue(), '2027-12-29');
    await page.keyboard.press('Enter');
    await page.waitForURL(/tag=2027-12-29/);
  },
  async 'widerspruch-eintrag: zurückgeholter Entwurf überschreibt kein anderes Gerät'(page) {
    const state = await planMock(page);
    await clash(page, state, '#plan/e-abend', 'entries', { enabled: false });
    await button(page, 'Save').click();
    await page.getByText('Not saved', { exact: true }).waitFor();
    assert.deepEqual([foreign(state, 'entries', 'e-abend').name, state.puts.length], ['Fremder', 0]);
    // Verwerfen zeigt den Stand vom Rahmen, von dort aus geht Speichern wieder.
    await button(page, 'Discard').click();
    await page.getByLabel('Name', { exact: true }).fill('Danach');
    await button(page, 'Save').click();
    await page.getByText(/^Saved at/).waitFor();
    assert.deepEqual([foreign(state, 'entries', 'e-abend').name, foreign(state, 'entries', 'e-abend').enabled], ['Danach', false]);
  },
  async 'widerspruch-abfolge: zurückgeholter Entwurf überschreibt kein anderes Gerät'(page) {
    const state = await planMock(page);
    const { id } = state.plan.playlists[0];
    await clash(page, state, `#plan/abfolge/${id}`, 'playlists', { every_minutes: 7 });
    await button(page, 'Save').click();
    await page.getByText('Not saved', { exact: true }).waitFor();
    assert.deepEqual([foreign(state, 'playlists', id).name, state.puts.length], ['Fremder', 0]);
  },
  async 'widerspruch-foto: gesendet wird nur, was hier geändert wurde'(page) {
    const photo = (await (await fetch(`${BASE}/api/photos?limit=500&page=1`)).json()).photos[0];
    const sent = [];
    await page.route(/\/api\/photos(\/[^/]*|\?.*)?$/, (route) => {
      if (route.request().method() === 'PATCH') { sent.push(route.request().postDataJSON()); Object.assign(photo, sent.at(-1)); return route.fulfill(json(photo)); }
      return route.request().method() === 'GET' ? route.fulfill(json({ photos: [photo], total: 1 })) : route.fallback();
    });
    await go(page, `#fotos/bild/${encodeURIComponent(photo.filename)}`);
    const title = page.getByLabel(/^Title/);
    await title.fill('Meiner');
    await wait(500);
    Object.assign(photo, { title: 'Fremder', caption: 'Text vom anderen Gerät' });
    page.on('dialog', (d) => d.accept());
    await page.reload();
    await page.getByText('Your earlier changes are still here').waitFor();
    await button(page, 'Save').click();
    await page.getByText(/^Saved at/).waitFor();
    assert.deepEqual(sent, [{ title: 'Meiner' }]);
  },
};

/** Entwurf tippen, neu laden, inzwischen hat ein anderes Gerät denselben Namen und dazu `other` geändert. */
async function clash(page, state, hash, list, other) {
  await go(page, hash);
  const name = page.getByLabel('Name', { exact: true });
  await name.fill('Meiner');
  await wait(500);
  Object.assign(state.plan[list].find((x) => hash.endsWith(x.id)), { name: 'Fremder', ...other });
  state.rev++;
  page.on('dialog', (d) => d.accept());
  await page.reload();
  await page.getByText('Your earlier changes are still here').waitFor();
  assert.equal(await name.inputValue(), 'Meiner');
}
const foreign = (state, list, id) => state.plan[list].find((x) => x.id === id);

async function slideshow(page, own = true) {
  await go(page, '#plan/neu');
  await button(page, 'New slideshow').click();
  const dialog = page.locator('dialog');
  await dialog.locator('.kacheln li').first().waitFor();
  if (own) await dialog.getByRole('button', { name: /^Pick individual ones/ }).click();
  return dialog;
}

// PW_EXECUTABLE: vorhandener Browser, falls Playwright eine andere Fassung erwartet
const browser = await pw[engine].launch({ executablePath: process.env.PW_EXECUTABLE || undefined });
let failed = 0;
for (const [name, run] of Object.entries(tests)) {
  if (only.length && !only.some((o) => name.includes(o))) continue;
  const context = await browser.newContext(engine === 'webkit' ? { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, locale: 'en-US' } : { viewport: { width: 1200, height: 900 }, locale: 'en-US' });
  const page = await context.newPage();
  page.setDefaultTimeout(5000);
  try {
    const skipped = await run(page);
    console.log(skipped ? `-    ${name} (${skipped})` : `ok   ${name}`);
  } catch (error) {
    failed++;
    console.log(`FAIL ${name}\n     ${String(error.message).split('\n').slice(0, 3).join(' | ')}`);
  }
  await context.close();
}
await browser.close();
console.log(`${engine}: ${failed} fehlgeschlagen`);
process.exit(failed ? 1 : 0);
