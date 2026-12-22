// The administration page in the real web client. SHOTS: folder for screenshots.
const { chromium } = require('playwright');
const base = process.env.BASE || 'http://127.0.0.1:18096';
(async () => {
  const browser = await chromium.launch();
  const page = await (await browser.newContext({ viewport: { width: 1500, height: 1000 }, deviceScaleFactor: 2 })).newPage();
  page.on('response', (r) => { if (r.status() >= 400 && !/Images\//.test(r.url())) { console.log('  http', r.status(), r.request().method(), new URL(r.url()).pathname.slice(0, 130)); } });
  page.on('pageerror', (e) => console.log('  page error', e.message.slice(0, 300)));
  page.on('console', (m) => { if (m.type() === 'error' && !/Failed to load/.test(m.text())) { console.log('  console', m.text().slice(0, 300)); } });
  await page.goto(base + '/web/index.html');
  await page.waitForSelector('#txtManualName, .btnManual');
  if (!(await page.isVisible('#txtManualName'))) { await page.click('.btnManual'); }
  await page.fill('#txtManualName', 'admin'); await page.fill('#txtManualPassword', 'synthetic-admin'); await page.press('#txtManualPassword', 'Enter');
  await page.waitForFunction(() => window.ApiClient?.getCurrentUserId?.()); await page.waitForTimeout(1500);
  await page.evaluate(() => { location.hash = '#/configurationpage?name=Franchise%20Organizer'; });
  await page.waitForTimeout(4000);
  const shot = async (name) => { if (process.env.SHOTS) { await page.screenshot({ path: `${process.env.SHOTS}/adm-${name}.png` }); } };
  let failed = 0;
  const step = async (name, run) => {
    try { const r = await run(); console.log('ok  ', name, r ?? ''); } catch (e) { failed++; console.log('FAIL', name, e.message.split('\n').slice(0, 3).join(' | ')); await shot('fail-' + failed); }
  };
  page.setDefaultTimeout(8000);
  const admin = page.locator('#foAdmin');
  const button = (name, where = admin) => where.getByRole('button', { name, exact: typeof name === 'string' }).first();
  const sheet = page.locator('.foAdmSheet').last();
  const plugin = (path) => page.evaluate(async (p) => window.ApiClient.ajax({ type: 'GET', dataType: 'json', url: window.ApiClient.getUrl('Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/' + p) }), path);
  const mine = async () => (await plugin('Admin/Franchises/Summaries')).find((f) => f.Name.startsWith('Browser test'));
  const full = async () => plugin('Admin/Franchises/' + (await mine()).Id);
  const tab = async (name) => { await admin.getByRole('tab', { name: new RegExp('^' + name) }).click(); await page.waitForTimeout(700); };

  if (process.argv[2] === 'connect') { // run with the plugin's key taken away
    await step('the page offers to connect', async () => { await admin.getByRole('heading', { name: /Connect Franchise Organizer/ }).waitFor(); await shot('connect'); });
    await step('connect makes a key and opens the page', async () => { await admin.locator('input[type=url]').fill(base); await button('Connect').click(); await button('New franchise').waitFor(); });
    await browser.close(); process.exit(failed ? 1 : 0);
  }
  await step('create a franchise', async () => {
    await button('New franchise').click();
    await sheet.locator('#foNewName').fill('Browser test');
    for (const term of ['Saga Next', 'Saga Film 1']) {
      await sheet.locator('#foNewSearch').fill(term); await sheet.getByRole('button', { name: 'Add ' + term, exact: true }).click();
    }
    await button(/^Create with/, sheet).click();
    await page.waitForFunction(() => /Created .Browser test/.test(document.querySelector('#foAdmin').innerText));
    const f = await full(); if (f.Sources.length !== 2 || !f.CollectionId) { throw new Error(JSON.stringify(f).slice(0, 200)); }
  });
  for (const name of ['Content', 'Viewing orders', 'Appearance', 'Maintenance']) { await step('tab ' + name, async () => { await tab(name); await shot('tab-' + name.split(' ')[0]); }); }
  await step('reorder in the order editor, and save', async () => {
    await tab('Viewing orders');
    await admin.getByRole('button', { name: /down/i }).first().click(); await page.waitForTimeout(1200);
    await shot('draft'); await button(/^Save/).click(); await page.waitForTimeout(1800);
    const types = (await full()).Views[0].Nodes.map((n) => n.type).join();
    if (types !== 'item,series') { throw new Error(types); }
  });
  await step('date diagnostics', async () => { await button('Date diagnostics').click(); await admin.getByText('Saga Next 1x01').first().waitFor(); await shot('dates'); });
  await step('community templates say why there are none', async () => {
    const r = await page.evaluate(async () => { try { return JSON.stringify(await window.ApiClient.ajax({ type: 'GET', dataType: 'json', url: window.ApiClient.getUrl('Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Admin/Templates/Community') })).slice(0, 90); } catch (e) { return e.status + ' ' + await e.text(); } });
    return r;
  });
  await step('description and hidden originals', async () => {
    await tab('General');
    await admin.locator('textarea').first().fill('Written in the browser');
    await admin.getByRole('switch', { name: /Hide the original/ }).click();
    await button(/^Save/).click(); await page.waitForTimeout(1200);
    const p = await plugin(`Admin/Franchises/${(await mine()).Id}/Presentation`);
    if (p.Description !== 'Written in the browser' || !p.HideOriginals) { throw new Error(JSON.stringify(p)); }
  });
  await step('upload a poster that is too large for one request', async () => {
    await tab('Appearance');
    // Noise does not compress: about 5 MB as PNG.
    const png = Buffer.from(await page.evaluate(async () => {
      const c = Object.assign(document.createElement('canvas'), { width: 1100, height: 1500 }), x = c.getContext('2d'), d = x.createImageData(1100, 1500);
      for (let i = 0; i < d.data.length; i++) { d.data[i] = i % 4 === 3 ? 255 : (i * 7919 % 251) ^ (Math.random() * 60); }
      x.putImageData(d, 0, 0); const b = await new Promise((r) => { c.toBlob(r, 'image/png'); });
      return [...new Uint8Array(await b.arrayBuffer())];
    }));
    await admin.getByRole('radio', { name: 'Custom image' }).first().check(); await page.waitForTimeout(400);
    await admin.locator('input[type=file][data-slot=poster]').setInputFiles({ name: 'big.png', mimeType: 'image/png', buffer: png });
    await page.waitForTimeout(3500); await shot('upload');
    await button(/^Save/).click(); await page.waitForTimeout(2000);
    const p = await plugin(`Admin/Franchises/${(await mine()).Id}/Presentation`);
    if (p.PosterMode !== 'custom' || !p.PosterCustom.Available) { throw new Error(JSON.stringify(p)); }
    return `${Math.round(png.length / 1024)} KB became ${Math.round(p.PosterCustom.Bytes / 1024)} KB`;
  });
  await step('plugin settings', async () => { await button('Plugin settings').click(); await admin.getByRole('heading', { name: 'New franchise defaults' }).waitFor(); await shot('settings'); await button('Sync all now').click(); await admin.getByText('Every franchise was synced.').first().waitFor(); await button('Franchises').click(); });
  await step('delete it with its collection', async () => {
    const { Id, CollectionId } = await full();
    await admin.getByRole('button', { name: /Browser test/ }).or(admin.getByRole('option', { name: /Browser test/ })).first().click(); await page.waitForTimeout(600);
    await tab('Maintenance'); await shot('maintenance');
    await admin.getByRole('button', { name: /^Delete/ }).first().click();
    const typed = sheet.locator('input'); if (await typed.count()) { await typed.fill('Browser test'); }
    await sheet.getByRole('button', { name: /Delete/ }).last().click(); await page.waitForTimeout(2000);
    if (await mine()) { throw new Error('it is still there ' + Id); }
    const left = await page.evaluate((i) => window.ApiClient.getItem(window.ApiClient.getCurrentUserId(), i).then(() => true, () => false), CollectionId);
    if (left) { throw new Error('its collection is still there'); }
  });
  console.log(failed ? 'FAILED ' + failed : 'all passed');
  await browser.close();
})();
