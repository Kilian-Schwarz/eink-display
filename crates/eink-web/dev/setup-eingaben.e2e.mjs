// Browserprüfung der Einrichtungsseite: Eingaben gehen nie verloren. Braucht den Entwicklungsserver und Playwright.
// PLAYWRIGHT=<Pfad>/playwright/index.js WEBKIT=<pw_run.sh> PORT=4314 node dev/setup-eingaben.e2e.mjs [webkit|chromium]
import assert from 'node:assert/strict';
const { default: pw } = await import(process.env.PLAYWRIGHT || 'playwright');
const URL_ = `http://127.0.0.1:${process.env.PORT || 4173}/setup`;
const only = process.argv[3];
const engine = process.argv[2] || 'webkit';
const browser = await pw[engine].launch(engine === 'webkit' && process.env.WEBKIT ? { executablePath: process.env.WEBKIT } : {});
const res = [];
async function run(name, fn) {
  if (only && !name.startsWith(only)) return;
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, locale: 'de-DE' });
  const page = await ctx.newPage();
  page.setDefaultTimeout(5000);
  const srv = { state: 'hotspot', problem: null, needs: true, finish: 'ok', log: [], down: false };
  await page.route('**/api/setup/**', async (route) => {
    const u = route.request().url();
    if (srv.down) return route.abort();
    if (u.endsWith('/state')) return route.fulfill({ json: { state: srv.state, problem: srv.problem, needs_password: srv.needs, networks: [{ ssid: 'Heimnetz', signal: 78, secured: true }, { ssid: 'Gast', signal: 30, secured: true }], reports: { service: 'u.example', on: true } } });
    if (u.endsWith('/finish')) {
      if (srv.finish === 'unsent') return route.abort();
      srv.log.push(route.request().postDataJSON()); srv.needs = false;
      return route.fulfill({ status: 202, json: {} });
    }
    return route.fulfill({ status: 202, json: {} });
  });
  await page.goto(URL_);
  const net = () => page.getByRole('button', { name: /Heimnetz/ }).click();
  const h1 = () => page.locator('h1').textContent();
  try { await fn({ page, srv, net, h1 }); res.push('ok   ' + name); } catch (e) { res.push('FAIL ' + name + ': ' + e.message.split('\n')[0]); }
  await ctx.close();
}
await run('back keeps wifi password', async ({ page, net }) => {
  await net(); await page.fill('#wlanpass', 'geheim-wlan-1');
  await page.getByRole('button', { name: 'Anderes WLAN' }).click(); await net();
  assert.equal(await page.inputValue('#wlanpass'), 'geheim-wlan-1');
});
await run('typed name survives "my wifi is missing"', async ({ page }) => {
  await page.getByRole('button', { name: 'Mein WLAN fehlt' }).click(); await page.getByRole('button', { name: 'Name selbst eingeben' }).click();
  await page.fill('#ssid', 'Verstecktes'); await page.fill('#wlanpass', 'geheim-wlan-1');
  await page.getByRole('button', { name: 'Zurück' }).click();
  await page.getByRole('button', { name: 'Mein WLAN fehlt' }).click(); await page.getByRole('button', { name: 'Name selbst eingeben' }).click();
  assert.deepEqual([await page.inputValue('#ssid'), await page.inputValue('#wlanpass')], ['Verstecktes', 'geheim-wlan-1']);
});
await run('reload keeps step, passwords and checkbox', async ({ page, net }) => {
  await net(); await page.fill('#wlanpass', 'geheim-wlan-1'); await page.getByRole('button', { name: 'Weiter' }).click();
  await page.fill('#zugang', 'rahmen-pass-1'); await page.uncheck('#melden');
  await page.reload(); await page.locator('#zugang').waitFor();
  assert.equal(await page.inputValue('#zugang'), 'rahmen-pass-1'); assert.equal(await page.isChecked('#melden'), false);
  await page.getByRole('button', { name: 'Zurück' }).click(); assert.equal(await page.inputValue('#wlanpass'), 'geheim-wlan-1');
});
await run('hotspot fields survive back and reload', async ({ page }) => {
  await page.getByRole('button', { name: 'Ohne WLAN nutzen' }).click();
  const sug = await page.inputValue('#hotpass'); await page.fill('#hotname', 'Oma');
  await page.getByRole('button', { name: 'Zurück' }).click(); await page.getByRole('button', { name: 'Ohne WLAN nutzen' }).click();
  assert.deepEqual([await page.inputValue('#hotname'), await page.inputValue('#hotpass')], ['Oma', sug]);
  await page.reload(); await page.locator('#hotname').waitFor();
  assert.deepEqual([await page.inputValue('#hotname'), await page.inputValue('#hotpass')], ['Oma', sug]);
});
const toSend = async ({ page, net }) => { await net(); await page.fill('#wlanpass', 'geheim-wlan-1'); await page.getByRole('button', { name: 'Weiter' }).click(); await page.fill('#zugang', 'rahmen-pass-1'); await page.getByRole('button', { name: 'Verbinden' }).click(); };
await run('request never arrived is not success', async (c) => {
  c.srv.finish = 'unsent'; await toSend(c);
  await c.page.getByText('nicht beim Rahmen angekommen').waitFor({ timeout: 14000 });
  assert.equal(await c.page.inputValue('#zugang'), 'rahmen-pass-1');
});
await run('request never arrived, wifi briefly gone', async (c) => {
  c.srv.finish = 'unsent'; await toSend(c); c.srv.down = true; await c.page.waitForTimeout(4000); c.srv.down = false;
  await c.page.getByText('nicht beim Rahmen angekommen').waitFor({ timeout: 8000 });
  assert.equal(await c.page.inputValue('#zugang'), 'rahmen-pass-1');
});
await run('phone slept, frame reports wrong password', async (c) => {
  await toSend(c); c.srv.problem = 'wrong_password';
  await c.page.getByText('Das WLAN-Passwort war falsch.').waitFor({ timeout: 8000 });
  await c.page.fill('#wlanpass', 'geheim-wlan-2'); await c.page.reload(); await c.page.locator('#wlanpass').waitFor();
  assert.equal(await c.page.inputValue('#wlanpass'), 'geheim-wlan-2');
});
await run('second try never arrived: the old problem is no answer', async (c) => {
  await toSend(c); c.srv.problem = 'wrong_password';
  await c.page.getByText('Das WLAN-Passwort war falsch.').waitFor({ timeout: 8000 });
  c.srv.finish = 'unsent'; await c.page.fill('#wlanpass', 'geheim-wlan-2'); await c.page.getByRole('button', { name: 'Verbinden' }).click();
  await c.page.getByText('nicht beim Rahmen angekommen').waitFor({ timeout: 14000 });
  assert.equal(await c.page.inputValue('#wlanpass'), 'geheim-wlan-2');
});
await run('passwords leave the storage after success', async (c) => {
  await toSend(c); await c.page.waitForTimeout(500);
  const s = await c.page.evaluate(() => JSON.stringify([sessionStorage, localStorage]));
  assert.ok(!s.includes('rahmen-pass-1'), s);
  c.srv.state = 'online'; await c.page.reload(); await c.page.getByText('schon im WLAN').waitFor();
  assert.ok(!(await c.page.evaluate(() => JSON.stringify([sessionStorage, localStorage]))).includes('geheim-wlan-1'));
});
await run('hotspot switch never arrived', async (c) => {
  await c.page.getByRole('button', { name: 'Ohne WLAN nutzen' }).click(); await c.page.fill('#hotname', 'Oma');
  await c.page.getByRole('button', { name: 'Weiter' }).click(); await c.page.fill('#zugang', 'rahmen-pass-1'); await c.page.getByRole('button', { name: 'Weiter' }).click();
  c.srv.finish = 'unsent'; await c.page.getByRole('button', { name: 'Jetzt umstellen' }).click();
  await c.page.getByText('nicht beim Rahmen angekommen').waitFor({ timeout: 14000 });
  assert.equal(await c.page.locator('dd').first().textContent(), 'Oma');
});
const stored = (page) => page.evaluate(() => JSON.stringify([{ ...sessionStorage }, { ...localStorage }]));
await run('passwords older than 30 minutes are gone', async (c) => {
  await c.page.clock.install();
  await c.page.reload();
  await c.net(); await c.page.fill('#wlanpass', 'geheim-wlan-1'); await c.page.getByRole('button', { name: 'Weiter' }).click(); await c.page.fill('#zugang', 'rahmen-pass-1');
  await c.page.clock.fastForward('31:00');
  assert.doesNotMatch(await stored(c.page), /geheim-wlan-1|rahmen-pass-1/);
});
await run('a setup taken up again after 31 minutes starts without passwords', async (c) => {
  await c.net(); await c.page.fill('#wlanpass', 'geheim-wlan-1');
  await c.page.goto(URL_.replace('/setup', '/dev/geraet')); // same tab, without the setup script
  await c.page.evaluate(() => { const s = JSON.parse(sessionStorage.einrichtung); s.secretAt -= 31 * 60000; sessionStorage.einrichtung = JSON.stringify(s); });
  c.srv.down = true; // even while the frame does not answer
  await c.page.goto(URL_);
  await c.page.waitForTimeout(300);
  assert.doesNotMatch(await stored(c.page), /geheim-wlan-1/);
});
await run('passwords never reach console or address', async (c) => {
  const seen = [];
  c.page.on('console', (m) => seen.push(m.text()));
  c.page.on('request', (r) => seen.push(r.url()));
  await toSend(c); await c.page.waitForTimeout(500);
  await c.page.reload(); await c.page.waitForTimeout(500);
  assert.doesNotMatch(seen.join('\n'), /geheim-wlan-1|rahmen-pass-1/);
});
console.log(res.join('\n'));
await browser.close();
process.exitCode = res.some((r) => r.startsWith('FAIL')) ? 1 : 0;
