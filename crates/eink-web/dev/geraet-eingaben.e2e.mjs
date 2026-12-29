// Browserprüfung der Geräteformulare: Eingaben gehen nie verloren. Braucht den Entwicklungsserver und Playwright.
// PLAYWRIGHT=<Pfad>/playwright/index.js WEBKIT=<pw_run.sh> PORT=4314 node dev/geraet-eingaben.e2e.mjs [webkit|chromium]
import assert from 'node:assert/strict';

const { default: pw } = await import(process.env.PLAYWRIGHT || 'playwright');
const BASE = `http://127.0.0.1:${process.env.PORT || 4173}`;
const engine = process.argv[2] || 'webkit';
const only = process.argv[3];
const browser = await pw[engine].launch(engine === 'webkit' && process.env.WEBKIT ? { executablePath: process.env.WEBKIT } : {});
const res = [];
const pause = (ms) => new Promise((r) => { setTimeout(r, ms); });

async function run(name, hash, fn) {
  if (only && !name.startsWith(only)) return;
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, locale: 'de-DE' });
  const page = await ctx.newPage();
  page.setDefaultTimeout(6000);
  try {
    await page.request.get(`${BASE}/dev/geraet?reset=1`);
    await page.request.post(`${BASE}/api/auth/login`, { data: { password: 'rahmen' } });
    await fn({ page, open: () => page.goto(`${BASE}/designer#${hash}`) });
    res.push(`ok   ${name}`);
  } catch (e) { res.push(`FAIL ${name}: ${e.message.split('\n')[0]}`); }
  await ctx.close();
}

await run('energy: saving the price keeps the typed measurement', 'geraet/energie', async ({ page, open }) => {
  await open();
  const own = page.getByLabel('Selbst gemessen, in Watt');
  await own.fill('1,4');
  await page.getByRole('textbox', { name: 'Strompreis', exact: true }).fill('31');
  await page.getByRole('button', { name: 'Strompreis speichern' }).click();
  await page.getByText('Strompreis gespeichert').waitFor();
  assert.equal(await own.inputValue(), '1,4');
});
await run('energy: nonsense as price is not reported as saved', 'geraet/energie', async ({ page, open }) => {
  await open();
  await page.getByRole('textbox', { name: 'Strompreis', exact: true }).fill('31x');
  await page.getByRole('textbox', { name: 'Strompreis', exact: true }).blur();
  await page.getByRole('button', { name: 'Strompreis speichern' }).click();
  await pause(800);
  assert.equal(await page.getByText('Strompreis gespeichert').count(), 0);
  assert.equal(await page.getByRole('textbox', { name: 'Strompreis', exact: true }).inputValue(), '31x');
});
await run('settings: an unfinished quiet time is not dropped silently', 'geraet/ruhezeit', async ({ page, open }) => {
  await open();
  const rest = page.getByRole('switch', { name: 'Nachts Ruhe geben' });
  if (!(await rest.isChecked())) { await rest.check(); await page.getByRole('button', { name: 'Speichern', exact: true }).click(); await page.getByText(/Gespeichert um/).waitFor(); }
  await page.locator('#device-ruhezeit').getByRole('textbox', { name: 'Bis', exact: true }).fill('');
  await page.getByRole('button', { name: 'Speichern', exact: true }).click();
  await page.getByText('Bitte gib zwei verschiedene Zeiten an').waitFor();
});
await run('settings: a rejected refresh time saves nothing halfway', 'geraet/name', async ({ page, open }) => {
  await open();
  const writes = [];
  page.on('request', (r) => { if (r.method() !== 'GET' && /api\/prefs|update_settings/.test(r.url())) writes.push(r.url()); });
  await page.getByLabel('Name des Rahmens').fill('Flur');
  await page.evaluate(() => { location.hash = '#geraet/ruhezeit'; });
  await page.getByRole('radio', { name: 'Zu festen Zeiten' }).check();
  await page.locator('.device-zeit input[type=time]').first().fill('');
  await page.getByRole('button', { name: 'Speichern', exact: true }).click();
  await page.getByText('Nicht gespeichert', { exact: true }).waitFor();
  assert.deepEqual(writes, []);
});

const PEOPLE = [{ name: 'Anna', day: '03-01', kind: 'birthday' }, { name: 'Bert', day: '04-01', kind: 'birthday' }, { name: 'Cora', day: '05-01', kind: 'birthday' }];
async function people(page, open, delay) {
  let list = PEOPLE;
  await page.route('**/api/prefs', async (route) => {
    const patch = route.request().method() === 'PATCH' && route.request().postDataJSON();
    const prefs = await (await route.fetch({ method: 'GET', postData: undefined })).json();
    if (patch?.people) { await pause(delay.ms); list = patch.people; }
    else if (delay.on) await pause(delay.ms / 2);
    await route.fulfill({ json: { ...prefs, people: list } });
  });
  await open();
  await page.getByRole('button', { name: 'Liste öffnen' }).click();
  delay.on = true;
  return () => list.map((p) => p.name);
}
await run('people: two quick removals both stay removed', 'geraet/geburtstage', async ({ page, open }) => {
  const names = await people(page, open, { ms: 800 });
  await page.getByRole('button', { name: 'Anna entfernen' }).click();
  await page.getByRole('button', { name: 'Bert entfernen' }).click();
  await pause(3500);
  assert.deepEqual(names(), ['Cora']);
});
await run('people: a late answer keeps the next entry being typed', 'geraet/geburtstage', async ({ page, open }) => {
  const names = await people(page, open, { ms: 1500 });
  const add = async (name) => { await page.getByRole('button', { name: 'Hinzufügen' }).click(); await page.getByLabel('Name', { exact: true }).fill(name); };
  await add('Dora');
  await page.getByLabel('Tag', { exact: true }).selectOption('2');
  await page.getByLabel('Monat').selectOption('6');
  await page.locator('dialog').getByRole('button', { name: 'Speichern' }).click();
  await page.locator('dialog').getByRole('button', { name: 'Abbrechen' }).click();
  await add('Emil');
  await pause(3000);
  assert.ok(names().includes('Dora'));
  assert.equal(await page.getByLabel('Name', { exact: true }).inputValue({ timeout: 500 }), 'Emil');
});
await run('frames: the choice survives the next status query', 'geraet/rahmen', async ({ page, open }) => {
  let n = 0;
  await page.route('**/api/frames**', async (route) => {
    if (route.request().method() !== 'GET') return route.fulfill({ json: { found: [] } });
    n += 1;
    return route.fulfill({ json: { me: { id: 'a', name: 'Küche' }, peers: [], lost: [], pairing: { step: 'choose', id: 'b', name: 'Flur', all: true, mine: { pages: 2, photos: 3 }, theirs: { pages: 1, photos: n } } } });
  });
  await open();
  await page.getByRole('radio', { name: /Dieser Rahmen/ }).check();
  const first = n;
  await pause(17000);
  assert.ok(n > first, 'asked again');
  assert.equal(await page.getByRole('radio', { name: /Dieser Rahmen/ }).isChecked(), true);
});
await run('session: saving with an expired sign-in keeps the entry', 'geraet/name', async ({ page, open }) => {
  await open();
  let refused = 0;
  const neu = `Flur-${Date.now() % 100000}`;
  await page.route('**/api/prefs', (route) => (route.request().method() === 'PATCH' && !refused++ ? route.fulfill({ status: 401, json: { message: 'authentication required' } }) : route.continue()));
  await page.getByLabel('Name des Rahmens').fill(neu);
  await page.getByRole('button', { name: 'Speichern', exact: true }).click();
  await page.locator('dialog input[type=password]').fill('rahmen');
  await page.locator('dialog').getByRole('button', { name: 'Anmelden' }).click();
  await page.getByText(/Gespeichert um/).waitFor();
  assert.equal(await page.getByLabel('Name des Rahmens').inputValue(), neu);
});
await run('backup: restored values show at once, unsaved entries stay', 'geraet/name', async ({ page, open }) => {
  let restored = false;
  await page.route('**/api/device/restore', (route) => { restored = true; return route.fulfill({ json: { designs: 1, photos: 1, plan: true } }); });
  await page.route('**/api/prefs', async (route) => {
    if (route.request().method() !== 'GET') return route.continue();
    const prefs = await (await route.fetch()).json();
    return route.fulfill({ json: restored ? { ...prefs, holiday_state: 'BY', device_name: 'Sicherungsname' } : prefs });
  });
  await open();
  await page.getByLabel('Name des Rahmens').fill('Mein-neuer-Name');
  await page.evaluate(() => { location.hash = '#geraet/sicherung'; });
  await page.locator('#device-sicherung input[type=file]').setInputFiles({ name: 'x.tar', mimeType: 'application/x-tar', buffer: Buffer.alloc(10) });
  await page.getByRole('button', { name: 'Jetzigen Stand ersetzen' }).click();
  await pause(1500);
  await page.evaluate(() => { location.hash = '#geraet/name'; });
  assert.equal(await page.getByLabel('Bundesland').inputValue(), 'BY');
  assert.equal(await page.getByLabel('Name des Rahmens').inputValue(), 'Mein-neuer-Name');
});
await run('hotspot: a tap beside the dialog keeps what was typed', 'geraet/wlan', async ({ page, open }) => {
  await page.route('**/api/device/hotspot', (route) => route.fulfill({ json: { own: false, config: { ssid: 'Paper Pictures', password: 'abcd-efgh-jkmn', times: { kind: 'always' } }, trial_s: null, problem: null, home_known: true, home_failed: false } }));
  await open();
  await page.getByText('Ohne Internet nutzen').click();
  const start = page.getByRole('button', { name: 'Auf Hotspot umstellen' });
  await start.click();
  const dialog = page.locator('dialog');
  await dialog.locator('summary').click();
  const password = await dialog.getByLabel('WLAN-Passwort').inputValue();
  await dialog.getByLabel('Name des Hotspots').fill('Oma');
  await page.mouse.click(5, 5);
  await dialog.waitFor({ state: 'detached' });
  await start.click();
  await page.locator('dialog summary').click();
  assert.deepEqual([await page.getByLabel('Name des Hotspots').inputValue(), await page.locator('dialog').getByLabel('WLAN-Passwort').inputValue()], ['Oma', password]);
});
await run('vpn: a failed setup keeps what was entered', 'geraet', async ({ page, open }) => {
  await page.request.get(`${BASE}/dev/geraet?unterwegs=none`);
  let state = 'none';
  const base = { available: true, provider: null, managed: false, state: 'none', step: null, login_url: null, address: null, name: null, expires: null, answered: null, problem: null, password_set: true, here: false };
  await page.route('**/api/remote', (route) => route.fulfill({ json: state === 'failed' ? { ...base, problem: { code: 'bad_key', message: 'Der Schlüssel stimmt nicht.' } } : base }));
  await page.route('**/api/remote/connect', (route) => { state = 'failed'; return route.fulfill({ status: 202, json: {} }); });
  await open();
  await page.evaluate(() => { location.hash = '#geraet/unterwegs'; });
  const part = page.locator('#device-unterwegs');
  await part.getByRole('radio', { name: /Tailscale/ }).check();
  await part.getByRole('radio', { name: /Mit einem Schlüssel/ }).check();
  await part.getByLabel('Schlüssel', { exact: true }).fill('tskey-abc');
  await part.getByRole('button', { name: 'Tailscale einrichten' }).click();
  await part.getByText('Der Schlüssel stimmt nicht.').waitFor();
  assert.equal(await part.getByRole('radio', { name: /Tailscale/ }).isChecked(), true);
  assert.equal(await part.getByLabel('Schlüssel', { exact: true }).inputValue(), 'tskey-abc');
});
await run('home: a failed place save says so and keeps the search', '', async ({ page }) => {
  await page.route('**/api/prefs', async (route) => {
    if (route.request().method() !== 'GET') return route.abort();
    return route.fulfill({ json: { ...(await (await route.fetch()).json()), place: null } });
  });
  await page.route('**/location_search**', (route) => route.fulfill({ json: [{ label: 'Hannover, Niedersachsen', city: 'Hannover', lat: 52.3, lon: 9.7, country_code: 'de' }] }));
  await page.goto(`${BASE}/designer`);
  const card = page.locator('.wohnort');
  await card.getByLabel('Postleitzahl oder Ort').fill('Hannover');
  await card.getByRole('button', { name: 'Suchen' }).click();
  await card.getByRole('button', { name: /Hannover, Niedersachsen/ }).click();
  await card.getByText('Nicht gespeichert').waitFor();
  assert.equal(await card.getByLabel('Postleitzahl oder Ort').inputValue(), 'Hannover');
});
await run('reset: a failed request keeps the dialog and its ticks', 'geraet/zuruecksetzen', async ({ page, open }) => {
  await page.route('**/api/device/reset', (route) => route.abort());
  await open();
  await page.locator('#device-zuruecksetzen').getByRole('button', { name: 'Rahmen zurücksetzen' }).click();
  const dialog = page.locator('dialog');
  await dialog.getByLabel('Meine Fotos behalten').uncheck();
  await dialog.getByRole('checkbox').nth(1).check();
  await dialog.getByRole('button', { name: 'Jetzt zurücksetzen' }).click();
  await dialog.locator('.meldung').last().waitFor();
  assert.deepEqual([await dialog.getByRole('checkbox').nth(0).isChecked(), await dialog.getByRole('checkbox').nth(1).isChecked()], [false, true]);
});
await run('away: a typed server address survives closing and reopening', 'geraet/zentrale', async ({ page, open }) => {
  await page.request.get(`${BASE}/dev/geraet?zentrale=neu`);
  await open();
  const part = page.locator('#device-zentrale');
  await part.getByText('Anderen Server verwenden').click();
  await part.getByLabel('Adresse des Servers').fill('mein.server.example');
  await page.evaluate(() => { location.hash = '#geraet'; });
  await page.evaluate(() => { location.hash = '#geraet/zentrale'; });
  await pause(800);
  assert.equal(await part.getByLabel('Adresse des Servers').inputValue(), 'mein.server.example');
});
await run('notices: home shows them and a closed one stays closed', '', async ({ page }) => {
  await page.request.get(`${BASE}/dev/geraet?zentrale=neu`);
  await page.goto(`${BASE}/designer`);
  const tip = page.getByText('Den Rahmen auch unterwegs nutzen');
  await tip.waitFor();
  await page.locator('.meldung', { has: tip }).getByRole('button', { name: 'Schließen' }).click();
  await page.reload();
  await pause(1500);
  assert.equal(await tip.count(), 0);
});
await run('a smaller window is no keyboard: the menu comes back', 'geraet/name', async ({ page, open }) => {
  await open();
  await page.getByLabel('Name des Rahmens').focus();
  await page.setViewportSize({ width: 390, height: 600 });
  await page.locator('.haupt').waitFor({ state: 'hidden' });
  await page.evaluate(() => document.activeElement.blur());
  await page.locator('.haupt').waitFor({ state: 'visible', timeout: 3000 });
});
console.log(res.join('\n'));
await browser.close();
process.exitCode = res.some((r) => r.startsWith('FAIL')) ? 1 : 0;
