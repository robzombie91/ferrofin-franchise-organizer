// In the real web client: the originals of "Saga" are hidden in every library, its card is there, and its collection opens as the franchise page.
const { chromium } = require('playwright');
const base = process.env.BASE || 'http://127.0.0.1:18096';
let failed = 0;
const check = (name, ok, detail) => { failed += !ok; console.log(ok ? 'ok  ' : 'FAIL', name, ok ? '' : detail); };
async function user(browser, [name, password, libraries]) {
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 }, deviceScaleFactor: 2 })).newPage();
  await page.goto(base + '/web/index.html');
  await page.waitForSelector('#txtManualName, .btnManual', { timeout: 30000 });
  if (!(await page.isVisible('#txtManualName'))) { await page.click('.btnManual'); }
  await page.fill('#txtManualName', name);
  await page.fill('#txtManualPassword', password);
  await page.press('#txtManualPassword', 'Enter');
  await page.waitForFunction(() => window.ApiClient?.getCurrentUserId?.(), null, { timeout: 30000 });
  await page.waitForTimeout(1500);
  const views = (await page.evaluate(() => window.ApiClient.getUserViews())).Items;
  for (const [library, route, pageOf, originals] of libraries) {
    await page.evaluate(([r, id]) => { location.hash = `#/${r}?topParentId=${id}`; }, [route, views.find((v) => v.Name === library).Id]);
    await page.waitForTimeout(2500);
    for (let i = 1; i < pageOf; i++) { await page.locator('.btnNextPage:visible, button[title="Next"]:visible').first().click(); await page.waitForTimeout(2500); }
    const cards = await page.evaluate(() => [...document.querySelectorAll('.card')].filter((c) => /^Saga/.test(c.querySelector('.cardText')?.innerText.trim() || c.textContent.trim()))
      .map((c) => ({ text: (c.querySelector('.cardText')?.textContent || '').trim(), franchise: !!c.dataset.foFranchise, shown: c.offsetParent !== null })));
    const hidden = cards.filter((c) => !c.franchise && !c.shown).length, shown = cards.filter((c) => c.shown);
    check(`${name}, ${library}: one card, ${originals} original(s) hidden`, hidden === originals && shown.length === 1 && shown[0].franchise, cards);
    if (process.env.SHOTS) { await page.locator('[data-fo-franchise]').last().scrollIntoViewIfNeeded(); await page.screenshot({ path: `${process.env.SHOTS}/hide-${name}-${route}.png` }); }
  }
  // From the plugin: the server does not list the collection for the restricted user, but lets them open it.
  const box = await page.evaluate(async () => (await window.ApiClient.ajax({ type: 'GET', url: window.ApiClient.getUrl('Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Franchises'), dataType: 'json' })).Items.find((f) => f.Name === 'Saga').CollectionId);
  await page.evaluate((id) => { location.hash = `#/details?id=${id}`; }, box);
  check(`${name}: the collection opens as the franchise page`, await page.getByRole('button', { name: 'Hide episodes' }).waitFor({ timeout: 10000 }).then(() => true, () => false));
  if (process.env.SHOTS) { await page.screenshot({ path: `${process.env.SHOTS}/collection-${name}.png` }); }
}
(async () => {
  const browser = await chromium.launch();
  await Promise.all([
    user(browser, ['admin', 'synthetic-admin', [['Shows', 'tv', 2, 1], ['More Shows', 'tv', 1, 1], ['Movies', 'movies', 2, 4]]]),
    user(browser, ['restricted', 'synthetic-user', [['Shows', 'tv', 2, 1]]]),
  ]);
  await browser.close();
  process.exit(failed ? 1 : 0);
})();
