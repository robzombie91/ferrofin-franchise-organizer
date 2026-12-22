// The franchise page covers Jellyfin's page, whatever a skin says about the elements it is made of. SKIN: a skin's CSS file to load as well.
const { chromium } = require('playwright');
const fs = require('fs');
const base = process.env.BASE || 'http://127.0.0.1:18096';
const rules = {
  'no rule': '', 'position': '.itemsContainer{position:relative}', 'position, important': '.itemsContainer{position:relative!important}',
  'by element': 'div[is="emby-itemscontainer"]{position:static!important}', 'transform': '.itemsContainer{transform:translateY(90px)!important}',
  'size': '.itemsContainer{height:300px!important;width:50%!important;margin:80px!important}', 'flex': '.itemsContainer{display:flex!important}',
};
(async () => {
  const skin = process.env.SKIN ? fs.readFileSync(process.env.SKIN, 'utf8').replace(/@import[^;]*;/g, '') : '';
  const browser = await chromium.launch(); let failed = 0;
  const context = await browser.newContext({ viewport: { width: 3072, height: 847 } });
  const first = await context.newPage();
  await first.goto(base + '/web/index.html');
  await first.waitForSelector('#txtManualName, .btnManual');
  if (!(await first.isVisible('#txtManualName'))) { await first.click('.btnManual'); }
  await first.fill('#txtManualName', 'admin'); await first.fill('#txtManualPassword', 'synthetic-admin'); await first.press('#txtManualPassword', 'Enter');
  await first.waitForFunction(() => window.ApiClient?.getCurrentUserId?.()); await first.waitForTimeout(1500);
  const box = await first.evaluate(async () => (await window.ApiClient.ajax({ type: 'GET', dataType: 'json', url: window.ApiClient.getUrl('Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Franchises') })).Items.find((f) => f.Name === 'Saga').CollectionId);
  await Promise.all(Object.entries(rules).map(async ([name, rule]) => {
    const page = await context.newPage();
    await page.goto(base + '/web/index.html#/home');
    await page.waitForFunction(() => window.ApiClient?.getCurrentUserId?.()); await page.waitForTimeout(1500);
    for (const css of [skin, rule]) { await page.evaluate((t) => { document.body.append(Object.assign(document.createElement('style'), { textContent: t })); }, css); }
    await page.evaluate((id) => { location.hash = '#/details?id=' + id; }, box); await page.waitForTimeout(3000);
    await page.mouse.move(1500, 700); await page.mouse.wheel(0, 500); await page.waitForTimeout(400);
    const r = await page.evaluate(() => {
      const e = document.querySelector('#foApp'), b = e.getBoundingClientRect();
      return { top: Math.round(b.top), left: b.left, right: b.right, bottom: b.bottom, header: Math.ceil(document.querySelector('.MuiAppBar-root').getBoundingClientRect().bottom), scrolls: e.scrollTop > 0 };
    });
    const ok = r.top === r.header && r.left === 0 && r.right === 3072 && r.bottom === 847 && r.scrolls; failed += !ok;
    console.log(ok ? 'ok  ' : 'FAIL', name, ok ? '' : JSON.stringify(r));
  }));
  await browser.close(); console.log(failed ? 'FAILED' : 'all passed'); process.exit(failed ? 1 : 0);
})();
