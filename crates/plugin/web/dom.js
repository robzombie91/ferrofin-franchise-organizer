// Small DOM helpers shared by the franchise page and the dashboard editor. Text only, never innerHTML: names come from
// the library and from administrators.
// Display labels only. The keys are also used in URLs and saved preferences.
export const BROWSE_MODES = [['flat', 'Seasons'], ['grouped', 'Shows'], ['manual', 'Viewing Order'], ['chronological', 'Release Order']];

export function h(tag, attrs, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v === undefined || v === null || v === false) { continue; }
    if (k === 'class') { e.className = v; } else if (k.startsWith('on')) { e.addEventListener(k.slice(2), v); } else { e.setAttribute(k, v === true ? '' : v); }
  }
  for (const kid of kids.flat()) { if (kid !== null && kid !== undefined && kid !== false) { e.append(kid.nodeType ? kid : document.createTextNode(String(kid))); } }
  return e;
}

// Local paths avoid depending on the host app's Material Icons font in a WebView.
// Buttons and badges carry their own accessible labels.
const paths = {
  play_arrow: 'M7 4L20 12L7 20Z', check: 'M4 12L10 18L21 6',
  replay: 'M5 8A9 9 0 1 1 4 16M5 3V8H10',
  skip_next: 'M5 5L15 12L5 19ZM19 5V19',
  vertical_align_top: 'M4 4H20M12 21V8M6 14L12 8L18 14',
  arrow_back: 'M20 12H4M11 5L4 12L11 19', arrow_upward: 'M12 20V4M5 11L12 4L19 11',
  arrow_downward: 'M12 4V20M5 13L12 20L19 13',
  expand_less: 'M5 15L12 8L19 15', expand_more: 'M5 9L12 16L19 9',
  chevron_left: 'M15 5L8 12L15 19', chevron_right: 'M9 5L16 12L9 19',
  view_list: 'M4 5H5M9 5H20M4 12H5M9 12H20M4 19H5M9 19H20',
  grid_view: 'M3 3H10V10H3ZM14 3H21V10H14ZM3 14H10V21H3ZM14 14H21V21H14Z',
  tv: 'M2 5H22V18H2ZM8 21H16', movie: 'M3 4H21V20H3ZM3 10H21M5 4L8 10M12 4L15 10',
  videocam: 'M2 6H15V18H2ZM15 10L22 6V18L15 14Z',
  folder: 'M2 5H9L12 8H22V20H2Z', folder_off: 'M2 5H9L12 8H22V20H2ZM3 2L22 22',
  create_new_folder: 'M2 5H9L12 8H22V20H2ZM12 11V17M9 14H15',
  menu: 'M3 6H21M3 12H21M3 18H21', add: 'M4 12H20M12 4V20',
  drag_indicator: 'M8 5H9M15 5H16M8 12H9M15 12H16M8 19H9M15 19H16',
  edit: 'M4 16L17 3L21 7L8 20L3 21ZM14 6L18 10',
  delete: 'M3 6H21M9 6V3H15V6M6 6L7 21H17L18 6M10 10V17M14 10V17',
  content_copy: 'M8 8H21V21H8ZM4 16H3V3H16V4',
  undo: 'M4 10H14Q21 10 21 19M10 4L4 10L10 16',
  redo: 'M20 10H10Q3 10 3 19M14 4L20 10L14 16',
  star: 'M12 2L15 9L22 9L17 14L18 21L12 17L6 21L7 14L2 9L9 9Z',
  drive_file_move: 'M2 5H9L12 8H22V20H2ZM7 14H17M14 11L17 14L14 17',
  place: 'M12 22Q4 14 4 10A8 8 0 1 1 20 10Q20 14 12 22ZM9 10A3 3 0 1 0 15 10A3 3 0 1 0 9 10',
  tune: 'M3 6H21M3 12H21M3 18H21M8 4V8M16 10V14M10 16V20',
  visibility: 'M2 12Q12 -3 22 12Q12 27 2 12ZM9 12A3 3 0 1 0 15 12A3 3 0 1 0 9 12',
  visibility_off: 'M2 12Q12 -3 22 12Q12 27 2 12ZM3 3L21 21',
  warning: 'M12 2L22 21H2ZM12 9V14M12 17V17.2',
  help_outline: 'M2 12A10 10 0 1 0 22 12A10 10 0 1 0 2 12M9 9A3 3 0 1 1 13 12L12 14M12 17V17.2',
  auto_fix_high: 'M3 18L14 7L17 10L6 21ZM17 2V6M15 4H19M19 15V19M17 17H21',
  call_split: 'M12 22V12L5 5M12 12L19 5M5 10V5H10M19 10V5H14'
};

export function icon(name, extra = '') {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  const path = document.createElementNS(ns, 'path');
  svg.setAttribute('class', ('foIc ' + extra).trim());
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('focusable', 'false');
  svg.setAttribute('width', '1em');
  svg.setAttribute('height', '1em');
  path.setAttribute('d', paths[name] || paths.help_outline);
  path.setAttribute('fill', name === 'play_arrow' || name === 'skip_next' ? 'currentColor' : 'none');
  path.setAttribute('stroke', 'currentColor');
  path.setAttribute('stroke-width', '2');
  path.setAttribute('stroke-linecap', 'round');
  path.setAttribute('stroke-linejoin', 'round');
  svg.append(path);
  return svg;
}

// What Jellyfin Web's item menu reads from a card (its itemShortcuts, on a right-click inside an emby-itemscontainer): the original item's id, type and server.
// Only cards that open a Jellyfin item carry it.
export const itemData = (item, serverId = item?.ServerId || globalThis.ApiClient?.serverId()) =>
  (item?.Id ? { 'data-id': item.Id, 'data-serverid': serverId, 'data-type': item.Type, 'data-isfolder': String(!!item.IsFolder) } : {});

// The link to an item's details page in the form Jellyfin's own cards use (appRouter.getRouteUrl): '#/details?id=<Id>&serverId=<server>'.
export const itemHref = (item, serverId = item?.ServerId || globalThis.ApiClient?.serverId()) =>
  `#/details?id=${encodeURIComponent(item.Id)}${serverId ? `&serverId=${encodeURIComponent(serverId)}` : ''}`;

// Whether a click on an in-app link ('#/...') is a plain activation the page may hand to Jellyfin's router (T27, D-054): main button, no modifier (those open a new tab
// or window), not already handled, no target. Anything else keeps the browser's default.
export const routeClick = (e, href) => !!e && e.button === 0 && !e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey && !e.defaultPrevented &&
  typeof href === 'string' && href.startsWith('#/');

// Navigates to an in-app route through Jellyfin's router (window.Emby.Page, its appRouter), the way its own links do, so the history entry carries the router's state
// and Back behaves as on Jellyfin's pages. Without the router: false, and the caller falls back to the plain link or hash.
export function routeTo(href) {
  const page = globalThis.Emby?.Page;
  if (!page || typeof page.show !== 'function') { return false; }
  page.show(href);
  return true;
}

// Where Jellyfin's visible header ends (T30): the largest bottom of the visible header boxes ({ top, bottom, visible }) that start in the top half of the viewport,
// rounded up; 0 when none is visible. A box above the viewport or a header placed lower down (a bottom bar) does not count.
export const headerBottom = (boxes, viewportHeight) =>
  Math.ceil(Math.max(0, ...(boxes || []).filter((b) => b && b.visible && b.bottom > 0 && b.top < viewportHeight / 2).map((b) => b.bottom)));

// "1 viewing order", "2 viewing orders": the count with its correctly inflected noun.
// Keeps Tab and Shift+Tab inside an open modal dialog: from the last control Tab wraps to the first, and back. Call from the dialog's keydown handler.
export function trapTab(e, root) {
  if (e.key !== 'Tab') { return; }
  const all = [...root.querySelectorAll('button, input, select, textarea, a[href], [tabindex]:not([tabindex="-1"])')].filter((el) => !el.disabled && !el.hidden && el.getClientRects().length);
  if (!all.length) { e.preventDefault(); return; }
  const first = all[0], last = all[all.length - 1], at = document.activeElement;
  if (e.shiftKey ? at === first || !root.contains(at) : at === last || !root.contains(at)) { e.preventDefault(); (e.shiftKey ? last : first).focus(); }
}
export const plural = (n, one, many = one + 's') => `${n} ${n === 1 ? one : many}`;

// The administrator's uploaded poster or backdrop of a franchise (served only to signed-in users who can see the franchise). The request carries the user's token in
// an Authorization header, never in a URL (a URL ends up in proxy logs and browser history), and the answer is shown through a local blob URL. The version changes
// with the image content, so a replaced image is fetched anew. Resolves to a blob URL, or null if there is no such image or it cannot be fetched.
// Since 0.7.0.0 the cache is bounded without ever revoking a blob URL that is still on screen: beyond CAP entries, the least recently used ones that no element of the page
// shows are revoked; one that is shown stays until it is not (the next sweep, on a later fetch or a page change). Concurrent requests for one image share one fetch.
const CAP = 40;
const FRESH = 15000;       // ms: a URL just handed out is not revoked yet (its caller may still be decoding it before it is shown)
const blobs = new Map();   // key -> { url, at }, least recently used first
const flying = new Map();  // key -> Promise of a blob URL
function shownUrls() {
  const out = new Set();
  if (typeof document === 'undefined') { return out; }
  for (const img of document.querySelectorAll('img[src^="blob:"]')) { out.add(img.getAttribute('src')); }
  for (const el of document.querySelectorAll('[style*="blob:"]')) { for (const m of el.getAttribute('style').matchAll(/blob:[^"')\s]+/g)) { out.add(m[0]); } }
  return out;
}
// Revokes cached blob URLs that nothing shows, oldest first, until at most `keep` remain (0: every unshown one). Returns how many were revoked.
export function sweepArtwork(keep = CAP) {
  if (blobs.size <= keep) { return 0; }
  const shown = shownUrls(); let revoked = 0;
  const now = Date.now();
  for (const [key, { url, at }] of blobs) {
    if (blobs.size <= keep) { break; }
    if (shown.has(url) || now - at < FRESH) { continue; }
    URL.revokeObjectURL(url); blobs.delete(key); revoked++;
  }
  return revoked;
}
export const artworkCacheSize = () => blobs.size;
export function artworkImage(franchiseId, slot, version) {
  const key = `${franchiseId}/${slot}/${version}`;
  if (blobs.has(key)) { const { url } = blobs.get(key); blobs.delete(key); blobs.set(key, { url, at: Date.now() }); return Promise.resolve(url); } // now the most recently used
  if (flying.has(key)) { return flying.get(key); }
  const p = (async () => {
    try {
      const res = await fetch(ApiClient.getUrl(`Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Artwork/${franchiseId}/${slot}`, { v: version }), { headers: { Authorization: `MediaBrowser Token="${ApiClient.accessToken()}"` }, referrerPolicy: 'no-referrer' });
      if (!res.ok) { return null; }
      const url = URL.createObjectURL(await res.blob());
      blobs.set(key, { url, at: Date.now() });
      sweepArtwork();
      return url;
    } catch { return null; } finally { flying.delete(key); }
  })();
  flying.set(key, p);
  return p;
}

// Resolves to the url if the image decodes, else null (the caller then uses the automatic artwork).
export function loads(url) {
  return url ? new Promise((resolve) => { const probe = new Image(); probe.onload = () => resolve(url); probe.onerror = () => resolve(null); probe.src = url; }) : Promise.resolve(null);
}

export function toast(text) {
  const t = h('div', { class: 'foToast', role: 'status' }, text);
  document.body.append(t);
  setTimeout(() => t.remove(), 5000);
}

// A premiere or sort date is a calendar day, not a moment: the server sends it as midnight UTC. It is written in UTC so that no time zone behind UTC shows the day before.
export function formatDay(value, locale) {
  const d = value ? new Date(value) : null;
  return d && !Number.isNaN(d.getTime()) ? d.toLocaleDateString(locale, { year: 'numeric', month: 'short', day: 'numeric', timeZone: 'UTC' }) : null;
}
