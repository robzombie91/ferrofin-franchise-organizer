// Every viewing mode of the franchise page, and that a choice is remembered.
const { chromium } = require('playwright');
const base = process.env.BASE || 'http://127.0.0.1:18096';
const saga = '131ec7b00b5556ba8cb437e716a2587e';
(async () => {
  const browser = await chromium.launch(); let failed = 0;
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 }, deviceScaleFactor: 2 })).newPage();
  page.on('response', (r) => { if (r.status() >= 400 && /\/web\//.test(r.url())) { failed++; console.log('  http', r.status(), r.request().method(), new URL(r.url()).pathname.slice(60)); } });
  page.on('pageerror', (e) => { failed++; console.log('  page error', e.message.slice(0, 200)); });
  await page.goto(base + '/web/index.html');
  await page.waitForSelector('#txtManualName, .btnManual');
  if (!(await page.isVisible('#txtManualName'))) { await page.click('.btnManual'); }
  await page.fill('#txtManualName', 'admin'); await page.fill('#txtManualPassword', 'synthetic-admin'); await page.press('#txtManualPassword', 'Enter');
  await page.waitForFunction(() => window.ApiClient?.getCurrentUserId?.()); await page.waitForTimeout(1500);
  await page.evaluate((id) => { location.hash = `#/franchise?id=${id}`; }, saga); await page.waitForTimeout(2500);
  const saved = () => page.evaluate(async (id) => window.ApiClient.ajax({ type: 'GET', dataType: 'json', url: window.ApiClient.getUrl('Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Preferences/' + id) }), saga);
  for (const [name, mode] of [['Shows', 'grouped'], ['Viewing Order', 'manual'], ['Release Order', 'chronological'], ['Seasons', 'flat']]) {
    await page.locator('#foApp').getByText(name, { exact: true }).first().click(); await page.waitForTimeout(2000);
    const text = await page.evaluate(() => document.getElementById('foApp').innerText);
    const ok = /Saga (Main|Next|Film)/.test(text) && (await saved()).Mode === mode; failed += !ok;
    console.log(ok ? 'ok  ' : 'FAIL', `${name}: shown and remembered`, ok ? '' : JSON.stringify(await saved()));
    if (process.env.SHOTS) { await page.screenshot({ path: `${process.env.SHOTS}/mode-${mode}.png` }); }
  }
  await browser.close(); console.log(failed ? 'FAILED' : 'all passed'); process.exit(failed ? 1 : 0);
})();
