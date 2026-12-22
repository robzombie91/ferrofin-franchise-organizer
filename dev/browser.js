// Opens the franchise page in the real web client as each user. SHOTS: folder for screenshots. Needs Playwright.
const { chromium } = require('playwright');
const base = process.env.BASE || 'http://127.0.0.1:18096';
const saga = process.argv[2];
const users = [['admin', 'synthetic-admin'], ['restricted', 'synthetic-user']];
(async () => {
  const browser = await chromium.launch();
  for (const [name, password] of users) {
    const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 }, deviceScaleFactor: 2 })).newPage();
    const calls = [], problems = [];
    page.on('response', (r) => { const m = /\/Plugins\/[^/]+\/web\/(.*)/.exec(r.url()); if (m) { calls.push(`${r.status()} ${m[1].replace(/[0-9a-f]{32}/g, (i) => i.slice(0, 4)).slice(0, 90)}`); } });
    page.on('response', (r) => { if (r.status() >= 400) { problems.push(`${r.status()} ${new URL(r.url()).pathname}`); } });
    page.on('console', (m) => { if (m.type() === 'error' || /FranchiseOrganizer/.test(m.text())) { problems.push(m.text().slice(0, 200)); } });
    page.on('pageerror', (e) => problems.push('page error: ' + e.message.slice(0, 200)));
    await page.goto(base + '/web/index.html');
    await page.waitForFunction(() => window.ApiClient, null, { timeout: 30000 });
    // Sign in through the form.
    await page.waitForSelector('#txtManualName, .manualLoginForm input, .btnManual', { timeout: 30000 });
    if (!(await page.isVisible('#txtManualName'))) { await page.click('.btnManual'); }
    await page.fill('#txtManualName', name);
    await page.fill('#txtManualPassword', password);
    await page.press('#txtManualPassword', 'Enter');
    await page.waitForFunction(() => window.ApiClient.getCurrentUserId && window.ApiClient.getCurrentUserId(), null, { timeout: 30000 });
    await page.waitForTimeout(2500);
    const start = Date.now();
    await page.evaluate((id) => { location.hash = `#/franchise?id=${id}&mode=manual`; }, saga);
    await page.waitForFunction(() => /Saga Main/.test(document.body.innerText), null, { timeout: 30000 }).catch(() => problems.push('the page never showed an episode'));
    const ms = Date.now() - start;
    await page.waitForTimeout(2500);
    if (process.env.SHOTS) { await page.screenshot({ path: `${process.env.SHOTS}/${name}.png` }); }
    console.log(`\n== ${name}: shown after ${ms} ms`);
    // Scroll to the end of the list with the mouse, then read every entry's name in page order.
    await page.getByRole('button', { name: 'Hide episodes' }).click();
    await page.mouse.move(640, 500);
    for (let i = 0; i < 80; i++) { await page.mouse.wheel(0, 1500); await page.waitForTimeout(80); }
    const text = await page.evaluate(() => document.body.innerText);
    const shown = text.split('\n').map((t) => /Saga (Main|Next) \d+x\d+|Saga Film \d/.exec(t)?.[0]).filter(Boolean);
    const expected = await page.evaluate(async (id) => {
      const get = (path) => window.ApiClient.ajax({ type: 'GET', url: window.ApiClient.getUrl(`Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Franchises/${id}/Views${path}`), dataType: 'json' });
      const view = (await get(''))[0].Id;
      return [...(await get(`/${view}/Timeline?limit=200`)).Items, ...(await get(`/${view}/Timeline?limit=200&startIndex=200`)).Items].map((e) => /^Saga (Film \d|\w+ \d+x\d+)/.exec(e.Item.Name)[0]);
    }, saga);
    // Before the list there is "next up".
    const list = shown.slice(-expected.length);
    console.log(`the page lists all ${expected.length} entries in the API's order:`, JSON.stringify(list) === JSON.stringify(expected), shown.length);
    console.log('hidden titles on the page:', shown.filter((t) => /Next|Film/.test(t)).length);
    // The franchise's card in a library listing.
    const library = (await page.evaluate(() => window.ApiClient.getUserViews())).Items.find((v) => v.Name === 'Shows');
    await page.evaluate((id) => { location.hash = `#/tv?topParentId=${id}&collectionType=tvshows`; }, library.Id);
    await page.waitForTimeout(3000);
    await page.locator('.btnNextPage:visible, button[title="Next"]:visible').first().click().catch(() => problems.push('no next page')); // "Saga" is on the second
    await page.waitForTimeout(3000);
    console.log('card links in Shows:', await page.evaluate(() => [...document.querySelectorAll('a[href*="franchise?id="]')].map((a) => a.innerText.trim() || a.getAttribute('aria-label')).filter(Boolean)));
    if (process.env.SHOTS) { const card = page.locator('a[href*="franchise?id="]').first(); if (await card.count()) { await card.scrollIntoViewIfNeeded(); } await page.screenshot({ path: `${process.env.SHOTS}/${name}-library.png` }); }
    // Play starts what is next.
    await page.evaluate((id) => { location.hash = `#/franchise?id=${id}&mode=manual`; }, saga);
    const playback = page.waitForRequest(/\/Items\/[0-9a-f]{32}\/PlaybackInfo/, { timeout: 15000 }).catch(() => null);
    await page.getByRole('button', { name: /^(play|resume)/i }).first().click().catch((e) => problems.push(e.message.slice(0, 200)));
    const asked = await playback;
    const title = asked && await page.evaluate(async (i) => (await window.ApiClient.getItem(window.ApiClient.getCurrentUserId(), i)).Name, /Items\/([0-9a-f]{32})/.exec(asked.url())[1]);
    console.log('Play asked the server for:', title);
    await page.evaluate((i) => window.ApiClient.markUnplayed(window.ApiClient.getCurrentUserId(), i, new Date()), /Items\/([0-9a-f]{32})/.exec(asked?.url())?.[1]).catch(() => {});
    console.log('calls:', [...new Set(calls)]);
    console.log('problems:', problems);
  }
  await browser.close();
})();
