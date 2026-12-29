// Eingaben auf Seiten dürfen nicht verloren gehen und nichts darf doppelt entstehen. Läuft im Browser gegen den Entwicklungsserver:
//   node dev/server.mjs 4311 &
//   PLAYWRIGHT=/pfad/zu/node_modules/playwright node assets/js/pages/.test/eingaben.browser.mjs [webkit|chromium] [Name …]
// WEBKIT=/pfad/zu/pw_run.sh nimmt ein bestimmtes WebKit, BASE einen anderen Server.
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';

const pw = createRequire(import.meta.url)(process.env.PLAYWRIGHT || 'playwright');
const BASE = process.env.BASE || 'http://127.0.0.1:4311';
const [engine = 'chromium', ...only] = process.argv.slice(2);
const PHOTO = fileURLToPath(new URL('../../../../dev/bilder/foto-3.jpg', import.meta.url));
const wait = (ms) => new Promise((r) => { setTimeout(r, ms); });
const MINE = 'Mein Text';

const button = (scope, name) => scope.getByRole('button', { name, exact: true });
const go = async (page, hash, ready = '.bk') => { await page.goto(`${BASE}/designer${hash}`); await page.locator(ready).first().waitFor(); };
const first = (page) => page.locator('.bk-seite textarea').first();
const api = async (path) => (await fetch(`${BASE}${path}`)).json();
const textOf = (design, id = 'gruss') => design.elements.find((e) => e.id === id).properties.text;
const sent = (page, method, path) => page.sent.filter((x) => x.method === method && path.test(x.path));

/** Schreibende Anfragen dauern delay ms. lose: So viele Antworten gehen verloren, nachdem der Rahmen sie ausgeführt hat. */
async function network(page, path, { method = 'POST', delay = 0, lose = 0 } = {}) {
  await page.route(path, async (route) => {
    if (route.request().method() !== method) return route.fallback();
    await wait(delay);
    if (lose-- > 0) { await route.fetch(); return route.abort(); }
    return route.continue();
  });
}
async function newPage() {
  const elements = [{ id: 'gruss', type: 'text', x: 10, y: 10, width: 300, height: 80, zIndex: 1, visible: true, properties: { ask: 'Wort?', askRows: 2, slot: 'gruss', text: 'alt' } }];
  const answer = await fetch(`${BASE}/api/designs`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ name: 'Probe', canvas: { width: 800, height: 480, background: '#FFFFFF' }, elements }) });
  return (await answer.json()).id;
}
async function upload(page) {
  await button(page, 'Change').first().click();
  const dialog = page.locator('dialog[open]');
  await dialog.locator('input[type=file]').first().setInputFiles(PHOTO);
  await dialog.getByText('The photo is saved on the frame.').first().waitFor();
  await wait(400);
  await button(dialog, 'Apply').click();
  await dialog.waitFor({ state: 'detached' });
}
/** Was am Ende auf dem Display steht: die Seite aus „Jetzt anzeigen“. */
const onFrame = async (page) => textOf(await api(`/api/designs/${sent(page, 'POST', /show_now$/)[0].body.show.id}`));

const tests = {
  async 'Anlegen und zeigen: Foto und Text, in beiden Reihenfolgen'(page) {
    for (const photoFirst of [true, false]) {
      page.sent.length = 0;
      await go(page, '#start', 'main'); await go(page, '#seiten/neu/postkarte');
      if (photoFirst) await upload(page);
      await first(page).fill(MINE);
      if (!photoFirst) await upload(page);
      await button(page, 'Create and show').click();
      await page.waitForURL(/neu=gezeigt/);
      await wait(500);
      assert.equal(await onFrame(page), MINE);
      assert.equal(await first(page).inputValue(), MINE);
    }
  },
  async 'Fehler 1 ohne Neuladen: Text kommt erst nach dem Tippen auf „Anlegen und zeigen“ an'(page) {
    await network(page, '**/api/designs', { delay: 1200 });
    await go(page, '#seiten/neu/postkarte');
    await first(page).focus();
    await button(page, 'Create and show').click();
    await wait(300);
    await first(page).fill(MINE);
    await wait(2500);
    const ask = button(page, 'Save and continue');
    if (await ask.isVisible()) { await ask.click(); await wait(2500); }
    assert.equal(await onFrame(page), MINE, 'auf dem Display');
    assert.equal(await first(page).inputValue(), MINE, 'im Formular');
    assert.equal(sent(page, 'POST', /designs$/).length, 1, 'genau eine Seite');
  },
  async 'Fehler 1 mit Neuladen: Foto hochgeladen, Text getippt, die Seite lädt neu'(page) {
    await go(page, '#seiten/neu/postkarte');
    await upload(page);
    await first(page).fill(MINE);
    await wait(500);
    await page.reload();
    await first(page).waitFor();
    assert.equal(await first(page).inputValue(), MINE);
    await button(page, 'Start over').click();
    assert.notEqual(await first(page).inputValue(), MINE);
  },
  async 'Speichern und anzeigen: während des Speicherns Getipptes kommt mit aufs Display'(page) {
    const id = await newPage();
    await network(page, `**/api/designs/${id}`, { method: 'PUT', delay: 1000 });
    await go(page, `#seiten/${id}`);
    await first(page).fill('eins');
    await button(page, 'Save and show').click();
    await wait(200);
    await first(page).fill('eins zwei');
    await wait(3500);
    const order = page.sent.map((x) => (x.method === 'PUT' ? textOf(x.body) : 'zeigen'));
    assert.deepEqual(order, ['eins', 'eins zwei', 'zeigen']);
  },
  async 'Zwei Geräte: Widerspruch wird gefragt, auch wenn das andere erst nach dem Nachsehen speichert'(page) {
    const id = await newPage(); const path = `/api/designs/${id}`; const before = await api(path);
    const other = (change) => fetch(`${BASE}${path}`, { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(change) });
    let first409 = true;
    await page.route(`**${path}`, async (route) => {
      if (route.request().method() === 'PUT' && first409) { first409 = false; await other({ elements: before.elements.map((e) => ({ ...e, properties: { ...e.properties, text: 'vom anderen' } })) }); }
      return route.fallback();
    });
    await go(page, `#seiten/${id}`);
    await first(page).fill(MINE);
    await button(page, 'Save').click();
    await page.getByText('This page was changed somewhere else').waitFor();
    assert.equal(textOf(await api(path)), 'vom anderen');
    await button(page, 'Save my version').click();
    await wait(1000);
    assert.equal(textOf(await api(path)), MINE);
    assert.equal(await first(page).inputValue(), MINE);
  },
  async 'Zwei Geräte: Verschiedenes geändert, beides bleibt ohne Rückfrage'(page) {
    const id = await newPage(); const path = `/api/designs/${id}`;
    await go(page, `#seiten/${id}`);
    await first(page).fill(MINE);
    await fetch(`${BASE}${path}`, { method: 'PATCH', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ name: 'Umbenannt' }) });
    await button(page, 'Save').click();
    await wait(1500);
    const now = await api(path);
    assert.deepEqual([now.name, textOf(now)], ['Umbenannt', MINE]);
    assert.equal(await page.getByText('This page was changed somewhere else').count(), 0);
  },
  async 'Anlegen: Antwort geht verloren, zweiter Versuch legt nicht doppelt an'(page) {
    await network(page, '**/api/designs', { lose: 1 });
    await go(page, '#seiten/neu/postkarte');
    const before = (await api('/api/designs')).designs.length;
    await first(page).fill('A');
    await button(page, 'Create page').click();
    await page.locator('.meldung--error').first().waitFor();
    await first(page).fill('B');
    await button(page, 'Create page').click();
    await page.waitForURL(/neu=ja/);
    assert.equal((await api('/api/designs')).designs.length - before, 1);
    assert.equal(await first(page).inputValue(), 'B');
  },
  async 'Leere Seite: Antwort geht verloren, „Erneut versuchen“ legt nicht doppelt an'(page) {
    await network(page, '**/api/designs', { lose: 1 });
    const before = (await api('/api/designs')).designs.length;
    await go(page, '#seiten/neu/leer', '.meldung--error');
    await button(page.locator('main'), 'Try again').first().click();
    await page.locator('.pages-editor').waitFor();
    assert.equal((await api('/api/designs')).designs.length - before, 1);
  },
  async 'Als Vorlage speichern: Antwort geht verloren, zweiter Versuch legt nicht doppelt an'(page) {
    const id = await newPage();
    await network(page, '**/api/templates', { lose: 1 });
    const before = (await api('/api/templates')).length;
    await go(page, `#seiten/${id}`);
    await page.getByRole('button', { name: 'More actions' }).first().click();
    await page.getByRole('menuitem', { name: 'Save as template' }).click();
    const dialog = page.locator('dialog[open]');
    await dialog.getByLabel('Template name').fill('Meine Vorlage');
    await button(dialog, 'Save template').click();
    await dialog.locator('.meldung--error').first().waitFor();
    await button(dialog, 'Save template').click();
    await page.getByText('Template saved').waitFor();
    assert.equal((await api('/api/templates')).length - before, 1);
  },
  async 'Als Vorlage speichern: Tippen neben den Dialog wirft Eingaben nicht weg'(page) {
    const id = await newPage();
    await go(page, `#seiten/${id}`);
    await page.getByRole('button', { name: 'More actions' }).first().click();
    await page.getByRole('menuitem', { name: 'Save as template' }).click();
    const name = page.locator('dialog[open]').first().getByLabel('Template name');
    await name.fill('Lange überlegt');
    await page.mouse.click(5, 5);
    await wait(300);
    const keep = button(page, 'Keep editing');
    assert.ok(await keep.isVisible(), 'es wird gefragt');
    await keep.click();
    assert.equal(await name.inputValue(), 'Lange überlegt');
  },
  async 'Als Vorlage speichern: der getippte Name bleibt beim Wechsel der Zielvorlage'(page) {
    await fetch(`${BASE}/api/templates`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ name: 'Früher', elements: [], canvas: { width: 800, height: 480 } }) });
    const id = await newPage();
    await go(page, `#seiten/${id}`);
    await page.getByRole('button', { name: 'More actions' }).first().click();
    await page.getByRole('menuitem', { name: 'Save as template' }).click();
    const dialog = page.locator('dialog[open]');
    await dialog.getByLabel('Template name').fill('Neuer Name');
    await dialog.getByLabel('Save as').selectOption({ index: 1 });
    assert.equal(await dialog.getByLabel('Template name').inputValue(), 'Neuer Name');
  },
  async 'Aus einer Datei: Antwort geht verloren, zweiter Versuch legt nicht doppelt an'(page) {
    const list = await api('/api/designs'); let made = 0; const design = { id: '', version: 2, name: 'Aus Datei', canvas: { width: 800, height: 480, background: '#FFFFFF' }, elements: [] };
    const added = () => Array.from({ length: made }, (_, i) => ({ ...list.designs[0], id: `d-datei-${i}`, name: i ? `Aus Datei (${i + 1})` : 'Aus Datei', active: false }));
    await page.route('**/api/designs', (route) => (route.request().method() === 'GET' ? route.fulfill({ json: { designs: [...list.designs, ...added()] } }) : route.fallback()));
    await page.route('**/api/page-file/check**', (route) => route.fulfill({ json: { design, photos: [], fonts: [], home: [], private: [] } }));
    await page.route('**/api/page-file/import**', (route) => { made++; return made === 1 ? route.abort() : route.fulfill({ json: { id: 'd-datei-1', name: 'Aus Datei (2)', missing: [] } }); });
    await go(page, '#seiten/neu', '.bk-datei');
    await button(page, 'Import from a file').click();
    await page.locator('dialog[open] input[type=file]').setInputFiles(PHOTO);
    await button(page, 'Add page').click();
    await page.locator('dialog[open] .meldung--error').first().waitFor();
    await button(page, 'Add page').click();
    await page.getByText('The page is called “Aus Datei”.').waitFor();
    assert.equal(made, 1);
  },
  async 'Frühere Fassung: Die zuletzt angetippte wird gezeigt und zurückgeholt'(page) {
    const { designs } = await api('/api/designs'); const id = designs[0].id; const design = await api(`/api/designs/${id}`);
    const at = ['2026-12-28T10-00-00', '2026-12-27T10-00-00']; const back = [];
    await page.route(`**/api/designs/${id}/history**`, (route) => route.fulfill({ json: { items: at.map((timestamp) => ({ timestamp, description: 'x - 1 elements', size: 1 })), next: null, total: 2, damaged: 0 } }));
    await page.route(`**/api/designs/${id}/history/*`, async (route) => {
      const ts = route.request().url().split('/').at(-1); if (ts === at[0]) await wait(1200); // die ältere Anfrage antwortet zuletzt
      return route.fulfill({ json: { saved_at: ts.replace(/T(..)-(..)-(..)/, 'T$1:$2:$3Z'), design: { ...design, name: `Stand ${at.indexOf(ts)}` } } }).catch(() => {});
    });
    await page.route(`**/api/designs/${id}/history/*/restore`, (route) => { back.push(route.request().url().split('/').at(-2)); return route.fulfill({ json: design }); });
    await go(page, `#seiten/${id}/verlauf`, '.pages-fassung');
    await page.locator('.pages-fassung').nth(1).click();
    await page.getByText('Stand 1').waitFor();
    await wait(1500);
    assert.ok(await page.getByText('Stand 1').isVisible());
    await button(page, 'Restore this version').click();
    await page.waitForURL(/zurueck=/);
    assert.deepEqual(back, [at[1]]);
  },
  async 'Liste: Die Eingabetaste beendet eine Zeicheneingabe und legt keine Zeile an'(page) {
    if (engine !== 'chromium') return 'nur Chromium (laufende Zeicheneingabe)';
    await go(page, '#seiten/neu/unsere-pinnwand');
    const items = page.locator('.bk-liste .eingabe'); const n = await items.count();
    await items.first().fill(''); await items.first().focus();
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Input.imeSetComposition', { text: 'にほん', selectionStart: 3, selectionEnd: 3 });
    await cdp.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 });
    await wait(100);
    assert.equal(await items.count(), n, 'keine neue Zeile während der Eingabe');
    assert.equal(await items.first().inputValue(), 'にほん');
    await cdp.send('Input.insertText', { text: '日本' });
    await page.keyboard.press('Enter');
    assert.equal(await items.count(), n + 1, 'danach schon');
  },
};

let bad = 0;
const browser = await pw[engine].launch(engine === 'webkit' && process.env.WEBKIT ? { executablePath: process.env.WEBKIT } : {});
for (const [name, run] of Object.entries(tests)) {
  if (only.length && !only.some((x) => name.includes(x))) continue;
  const context = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, locale: 'en-US' });
  const page = await context.newPage(); page.setDefaultTimeout(7000); page.sent = [];
  page.on('request', (r) => { if (['POST', 'PUT'].includes(r.method()) && /\/api\/(designs|show_now)/.test(r.url())) page.sent.push({ method: r.method(), path: new URL(r.url()).pathname, body: r.postDataJSON() }); });
  try { const skipped = await run(page); console.log(skipped ? '-   ' : 'gut ', name, skipped || ''); } catch (error) { bad++; console.log('FEHL', name, '\n    ', String(error.message).split('\n').filter(Boolean).slice(0, 4).join(' | ')); }
  await context.close();
}
await browser.close();
console.log(bad ? `${bad} fehlgeschlagen` : 'alles gut');
process.exit(bad ? 1 : 0);
