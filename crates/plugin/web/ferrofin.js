// What Ferrofin needs besides the Jellyfin plugin's own files: the connection to the server's API, and requests of at most 1 MB.
import { h } from './dom.js';
import { btn, api, explain, ADMIN } from './adminkit.js';

const PLUGIN = 'd89ae449-6231-413b-b41c-3b68a8d851ca';
const HEALTH = `Plugins/${PLUGIN}/web/Health`;
export const MAX_IMAGE = 700 * 1024;
const MAX_REQUEST = 1000 * 1000;
const SIZE = { poster: [1000, 1500], backdrop: [1920, 1080] };

// The plugin reads the library through the server's own API and needs a key for it. Shown until that works; then the page as it was.
export async function connected(container) {
  for (;;) {
    let health;
    try { health = await api('GET', HEALTH); } catch (e) { health = { Status: 'Failed', Detail: await explain(e) }; }
    if (health.Status === 'Ok') { return; }
    await new Promise((resolve) => {
      const note = h('p', { class: 'foWarning', role: 'alert' }, health.Detail || '');
      const url = h('input', { type: 'url', class: 'foAdmInput', value: 'http://127.0.0.1:8096', 'aria-label': 'Address of this server' });
      const connect = btn('Connect', async () => {
        connect.disabled = true;
        try { await configure(url.value.trim()); resolve(); } catch (e) { note.textContent = await explain(e); connect.disabled = false; }
      }, { kind: 'primary' });
      container.replaceChildren(h('div', { class: 'foAdm foAdmTheme' }, h('section', { class: 'foAdmCard' }, h('h3', {}, 'Connect Franchise Organizer to this server'),
        h('p', { class: 'foAdmSub' }, 'The plugin reads your library and keeps its collections through the server\u2019s own API. Connect creates an API key for it, which you can see and revoke under Dashboard \u2192 API Keys.'),
        note,
        h('div', { class: 'foAdmField' }, h('label', {}, 'Address of this server, as seen from the server itself'), url,
          h('p', { class: 'foAdmHint' }, 'The port inside the container if there is one, and the base URL if you set one.')),
        h('p', { class: 'foAdmHint' }, `If this keeps failing with a message about the egress allowlist, the server does not let the plugin call it yet. Set FERROFIN_WASM_PRIVATE_HTTP_ALLOW=${PLUGIN}, or wasm_private_http_allow = "${PLUGIN}" in config.toml, and restart.`),
        h('div', { class: 'foAdmActions start' }, connect))));
    });
  }
}

async function configure(serverUrl) {
  const app = 'Franchise Organizer';
  const keys = async () => (await api('GET', 'Auth/Keys')).Items.filter((k) => k.AppName === app);
  let own = await keys();
  if (!own.length) { await api('POST', `Auth/Keys?app=${encodeURIComponent(app)}`, undefined, undefined, 'text'); own = await keys(); }
  await api('POST', `Plugins/${PLUGIN}/Configuration`, { ServerUrl: serverUrl, ApiKey: own[0].AccessToken }, undefined, 'text');
}

// An image that is too large for a request, drawn smaller. Others are sent as they are.
export async function shrink(file, slot) {
  if (file.size <= MAX_IMAGE / 2) { return file; }
  const picture = await createImageBitmap(file);
  const [w, hgt] = SIZE[slot];
  let scale = Math.min(1, Math.max(w / picture.width, hgt / picture.height));
  for (const quality of [0.9, 0.8, 0.7, 0.6]) {
    const canvas = h('canvas', { width: Math.round(picture.width * scale), height: Math.round(picture.height * scale) });
    canvas.getContext('2d').drawImage(picture, 0, 0, canvas.width, canvas.height);
    const blob = await new Promise((resolve) => { canvas.toBlob(resolve, 'image/jpeg', quality); });
    if (blob && blob.size <= MAX_IMAGE) { return new File([blob], file.name.replace(/\.\w+$/, '') + '.jpg', { type: 'image/jpeg' }); }
    scale *= 0.85;
  }
  throw new Error('The image could not be made small enough.');
}

// An export, sent in as many requests as its size needs: the franchises first, then the uploaded artwork.
export async function importFile(text) {
  const send = (body) => ApiClient.ajax({ type: 'POST', url: ApiClient.getUrl(ADMIN + 'Import'), data: body, contentType: 'application/json', dataType: 'json' });
  if (new Blob([text]).size < MAX_REQUEST) { return send(text); }
  const file = JSON.parse(text);
  const total = { Restored: [], Skipped: [], ArtworkRestored: 0, ArtworkSkipped: 0 };
  const parts = [...(file.franchises || []).map((f) => ({ franchises: [f] })), ...(file.customArtwork || []).map((a) => ({ franchises: [], customArtwork: [a] }))];
  for (const part of parts) {
    const r = await send(JSON.stringify({ exportVersion: file.exportVersion, ...part }));
    total.Restored.push(...r.Restored); total.Skipped.push(...r.Skipped);
    total.ArtworkRestored += r.ArtworkRestored; total.ArtworkSkipped += r.ArtworkSkipped;
  }
  return total;
}
