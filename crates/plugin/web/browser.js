// The unified franchise browser: a page of our own (#/franchise?id=...) drawn over Jellyfin Web's content area, using
// Jellyfin's own item data, images and watched state. All ordering comes from the plugin's API; nothing is computed here.
const PAGE = 50;
// The user's saved choice of viewing order and mode (server side, per user and franchise). Written only when the user chooses; see prefs.js.
// The server refuses a write or a reset that is based on an old revision with 409 and the current state in the body; prefs.js adopts that state and does not retry.
const prefsRequest = (method, path, body) => ApiClient.ajax({ type: method, url: ApiClient.getUrl(path), dataType: 'json', contentType: 'application/json', data: body === undefined ? undefined : JSON.stringify(body) })
  .catch(async (e) => {
    if (e?.status !== 409) { throw e; }
    let current = null;
    try { current = await e.json(); } catch { /* prefs.js asks the server instead */ }
    throw Object.assign(new Error('The saved view was changed elsewhere.'), { status: 409, state: current });
  });
// Another window or device saved a choice first: what is saved is now what the server says. What is on screen is left as the user chose it; the next visit shows the saved choice.
const prefsClient = createPrefs(prefsRequest, { onConflict: (id, current) => {
  if (state.franchise?.Id !== id) { return; }
  state.saved = savedFrom(current);
  toast('Your saved view was changed in another window or on another device, and that choice was kept. Choose again to replace it.');
} });
// What the server holds for the user and franchise, as the page keeps it: the order and mode, and (0.6.1.0) the layout per mode and the inline browser's entry per mode.
const savedFrom = (c) => (c && (c.viewId || c.mode || c.layouts || c.entries) ? { viewId: c.viewId, mode: c.mode, stale: c.stale, layouts: c.layouts, entries: c.entries } : null);
// List or grid for each mode. Defaults keep what 0.6.0.0 showed: cards in the inline browsers, rows in the timelines.
const LAYOUT_DEFAULT = { flat: 'grid', grouped: 'grid', manual: 'list', chronological: 'list' };
// Layouts a surface offers: List or Grid everywhere (timelines, the shelf of a movie-only franchise and the inline episode browsers). Carousel was removed (D-059): a stored
// "carousel" reads as Grid and is never rewritten by a read, so a rollback still finds it.
const WIDE = ['list', 'grid'];
const known = (v) => (v === 'carousel' ? 'grid' : v);
// The inline episode browser's layout is remembered apart from the timeline's, under "inline.<mode>" (0.7.0.0). Before that, Seasons and Shows kept it under the mode
// itself; a "list" there is still honoured until the user chooses again.
const inlineLayoutOf = (mode) => {
  const v = known(state.saved?.layouts?.['inline.' + mode]);
  if (WIDE.includes(v)) { return v; }
  return (mode === 'flat' || mode === 'grouped') && state.saved?.layouts?.[mode] === 'list' ? 'list' : 'grid';
};
const layoutOf = (mode, choices = WIDE) => {
  const pick = (v) => (choices.includes(v) ? v : null);
  return pick(known(state.saved?.layouts?.[mode])) || pick(LAYOUT_DEFAULT[mode]) || choices[0];
};
const state = { saved: null, mode: 'flat', params: null, franchise: null, views: null, source: null, next: null, nextFor: null, browser: null, plainPage: null, token: 0 };
// Only a return (Back/Forward, which is how the player and an item page give the page back) restores the remembered season and scroll; any new navigation, also to a
// link or a hash written by script, opens the Next Up season. popstate cannot tell them apart (a link click and a hash write fire it too), so the Navigation API's
// navigation type is used; a browser without it falls back to "a popstate just happened".
let navType = null;
let popAt = 0;
if (window.navigation?.addEventListener) { window.navigation.addEventListener('navigate', (e) => { navType = e.navigationType; }); } else { window.addEventListener('popstate', () => { popAt = Date.now(); }); }
let root;
let unplace = null; // stops mount()'s header tracking (observers, listeners, frame and timer)

const api = (path, params) => ApiClient.ajax({ type: 'GET', url: ApiClient.getUrl('Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/' + path, params), dataType: 'json' });
const TICKS = 10000000;

import { BROWSE_MODES as MODES, h, toast, icon, plural, artworkImage, sweepArtwork, loads, formatDay, itemData, itemHref, routeClick, routeTo, headerBottom } from './dom.js';
let sweepTimer = 0; const FRESH_SWEEP = 20000;
import { createEpisodeBrowser } from './episodes.js';
import { readState, writeState, isStandalone, episodeNumber, isSeason, isGroup, entryKey, entryLabel, seriesCount, chooseDefault } from './seasons.js';
import { createPrefs, effective, viewerOpen, viewerChange, viewerAvailable, landscapeOf } from './prefs.js';
import * as Nav from './navigate.js';
export { h, toast };

// ---- hash state: the hash is the single source of truth, so Back and reload work
function go(changes, replace) {
  const p = new URLSearchParams(state.params);
  for (const [k, v] of Object.entries(changes)) { v === null || v === undefined ? p.delete(k) : p.set(k, v); }
  const hash = '#/franchise?' + p.toString();
  if (replace) { history.replaceState(null, '', hash); } else { location.hash = hash; } // either way the route watcher shows it
}

// Opens an in-app route (an item's details page) through Jellyfin's router, as its own links do, so Back behaves as on its pages (T27, D-054); without the router, the hash.
const openRoute = (href) => { if (!routeTo(href)) { location.hash = href; } };

// Everything the franchise page started is stopped here: in-flight loads (their token is stale, so their results are dropped),
// the lazy-loading observer, the resize listener and the layout timer. Safe to call at any time, also twice.
export function hide() {
  remember();
  state.browser?.destroy();
  state.browser = null; state.plainPage = null;
  state.next = null; state.nextFor = null;
  state.token++;
  state.franchise = null; // data is fetched again on the next visit: views may have changed meanwhile
  state.sentinel?.disconnect();
  state.sentinel = null;
  state.lazy?.disconnect();
  state.lazy = null;
  state.timeline = null;
  clearTimeout(sweepTimer); sweepTimer = setTimeout(() => sweepArtwork(0), FRESH_SWEEP); // the page's uploaded artwork, once nothing shows it any more
  unplace?.(); unplace = null;
  if (root) { root.remove(); root = null; }
  document.getElementById('foApp')?.remove();
  document.body.classList.remove('foShown');
}

// What is kept for coming back (from the player, or Back): the selected season, the row's and the page's scroll position. Session only; never sent anywhere.
function remember() {
  state.timeline?.save?.();
  if (state.franchise && state.view && root && !state.browser && state.plainPage) { writeState(sessionStorage, state.franchise.Id, state.plainPage, { top: root.scrollTop }); return; } // a page without a viewer (T19)
  if (!state.franchise || !state.view || !root || !state.browser) { return; }
  writeState(sessionStorage, state.franchise.Id, state.browserPage, { key: state.browser.key(), left: state.browser.left(), top: root.scrollTop });
}

// The session-state key of a page's inline browser: the Seasons page keeps the key it always had, Shows its own.
// Whether this franchise offers the inline episode viewer in a mode (its InlineViewer setting, T18). Unavailable: no viewerSection, no viewer.<mode>/inline.<mode> reads.
const viewerHere = (mode) => viewerAvailable(state.franchise?.InlineViewer, mode);
const pageKey = (view, mode) => (mode === 'flat' ? view.Id : `${view.Id}.${mode}`);

function mount() {
  if (root && root.isConnected) { return root; }
  // The page is Jellyfin Web's own items container, so a right-click on an item card (data-id and data-serverid, see itemData) opens Jellyfin's item menu, as in a
  // library. Its click handling acts only on .itemAction and .card elements, which this page has none of. In touch mode the container cancels every contextmenu
  // (Jellyfin selects by long press instead); a touch long press here keeps the browser's own menu, so this handler, registered first, keeps the event from it.
  root = h('div', { is: 'emby-itemscontainer', class: 'foApp', id: 'foApp', 'data-multiselect': 'false',
    oncontextmenu: (e) => { if (e.pointerType === 'touch' || e.mozInputSource === 5 || e.sourceCapabilities?.firesTouchEvents) { e.stopImmediatePropagation(); } },
    // A plain click on an in-app link of this page goes through Jellyfin's router (T27, D-054): a plain hash link adds a history entry without the router's state, and Back
    // from the item then misbehaves (iPhone). Links whose own handler already acted (drill cards, go()) are skipped; without the router the link's default runs.
    onclick: (e) => {
      const a = e.target?.closest?.('a[href^="#/"]');
      if (!a || !e.currentTarget.contains(a) || a.hasAttribute('target')) { return; }
      const href = a.getAttribute('href');
      if (routeClick(e, href) && routeTo(href)) { e.preventDefault(); }
    } });
  // Colours come from whatever the active theme paints: the first opaque background from the body outwards.
  const opaque = (c) => c && c !== 'transparent' && !/^rgba\(.*,\s*0\)$/.test(c);
  const paint = [document.body, document.querySelector('.backgroundContainer'), document.documentElement].map((e) => e && getComputedStyle(e));
  root.style.setProperty('--fo-bg', paint.find((c) => c && opaque(c.backgroundColor))?.backgroundColor || '#101010');
  root.style.setProperty('--fo-fg', getComputedStyle(document.documentElement).color);
  // Directly below Jellyfin's visible header (T30, D-056), measured live, never a fixed height: in 12.4 that is the MUI AppBar (fixed, above this overlay; .skinHeader is
  // 0px tall there), which wraps to two rows on a phone and grows by the safe area in the iPhone app. The value goes to --fo-top; the CSS takes the larger of it and the
  // safe-area inset. Measured again when a header box resizes or changes class/style, on resize, rotation and visual-viewport changes, next frame and shortly after mount.
  unplace?.();
  const candidates = () => [...document.querySelectorAll('.MuiAppBar-root, .skinHeader, .skinHeader > *')].filter((e) => !e.closest('#foApp'));
  let watched = [];
  const place = () => {
    if (!root) { return; }
    const els = candidates();
    root.style.setProperty('--fo-top', headerBottom(els.map((e) => {
      const r = e.getBoundingClientRect(); const cs = getComputedStyle(e);
      return { top: r.top, bottom: r.bottom, visible: cs.display !== 'none' && cs.visibility !== 'hidden' && Number(cs.opacity) > 0 && r.height > 0 };
    }), window.innerHeight) + 'px');
    if (els.length !== watched.length || els.some((e, i) => e !== watched[i])) { // the header was replaced or added: observe the current boxes
      sizes.disconnect(); attrs.disconnect(); watched = els;
      for (const e of els) { sizes.observe(e); attrs.observe(e, { attributes: true, attributeFilter: ['class', 'style'] }); }
    }
  };
  const sizes = new ResizeObserver(place);
  const attrs = new MutationObserver(place);
  const vv = window.visualViewport;
  place();
  const frame = requestAnimationFrame(place);
  const timer = setTimeout(place, 800);
  window.addEventListener('resize', place);
  window.addEventListener('orientationchange', place);
  vv?.addEventListener('resize', place);
  unplace = () => {
    sizes.disconnect(); attrs.disconnect(); cancelAnimationFrame(frame); clearTimeout(timer);
    window.removeEventListener('resize', place); window.removeEventListener('orientationchange', place); vv?.removeEventListener('resize', place);
  };
  document.body.append(root);
  document.body.classList.add('foShown');
  return root;
}

// Jellyfin's router does not know the #/franchise route and titles the browser tab "Page not found" there. While the franchise page is shown the tab carries the franchise's
// name (set after Jellyfin's own title, which it sets when the route mounts); Jellyfin sets its own title again whenever it navigates to another page.
function titleTab() {
  const name = state.franchise?.Name;
  if (name && root) { document.title = name; }
}

export async function show(params) {
  state.params = params;
  state.returning = window.navigation?.addEventListener ? navType === 'traverse' : Date.now() - popAt < 3000;
  const token = ++state.token;
  const app = mount();
  const id = params.get('id');
  try {
    if (!state.franchise || state.franchise.Id !== id) {
      app.replaceChildren(status('loading', 'Loading franchise…'));
      const [franchise, views, saved] = await Promise.all([api('Franchises/' + id), api(`Franchises/${id}/Views`), prefsClient.load(id)]);
      if (token !== state.token) { return; }
      state.franchise = franchise;
      state.views = views;
      state.saved = saved;
      if (saved?.stale) { // the saved order was deleted: clear what is left of it, keep the saved mode
        const keep = { mode: saved.mode, layouts: saved.layouts, entries: saved.entries };
        const any = keep.mode || keep.layouts || keep.entries;
        state.saved = any ? { viewId: null, stale: false, ...keep } : null;
        prefsClient.reset(id).then((r) => r.ok && any && prefsClient.save(id, keep));
      }
      state.source = await sourceItem(franchise);
      if (token !== state.token) { return; }
    }
    titleTab();
    const chosen = effective({ views: state.views, params, saved: state.saved, modes: shownModes().map(([m]) => m), fallbackMode: fallbackMode() });
    const view = chosen.view;
    state.mode = chosen.mode;
    if (!view) { app.replaceChildren(status('empty', 'This franchise has no views.')); return; }
    state.view = view;
    await render(token, view);
    if (token === state.token) { titleTab(); setTimeout(() => token === state.token && titleTab(), 600); }
  } catch (e) {
    if (token !== state.token) { return; }
    state.franchise = null;
    const gone = e?.status === 404 || e?.status === 403;
    app.replaceChildren(status('error', gone ? 'This franchise is not available to you.' : 'The franchise could not be loaded.', () => show(params)));
  }
}

// "Reset saved view": the user's own choice for this franchise is forgotten and the franchise's default is shown.
async function resetSaved() {
  const id = state.franchise?.Id;
  if (!id) { return; }
  const result = await prefsClient.reset(id);
  if (result.conflict) { // someone else chose after this page last read it: nothing was reset; show what is saved now
    state.saved = savedFrom(result.state);
    toast('Your saved view was changed in another window or on another device, so it was not reset. Reset again to forget the current choice.');
    show(state.params);
    return;
  }
  if (!result.ok) { toast('Your saved view could not be reset.'); return; }
  state.saved = null;
  const before = location.hash;
  go({ view: null, mode: null, node: null, season: null, from: null });
  if (location.hash === before) { show(state.params); }
  toast('Saved view reset. Showing the default view.');
}

function status(kind, text, retry) {
  return h('div', { class: 'foStatus foStatus-' + kind, role: kind === 'error' ? 'alert' : 'status' },
    kind === 'loading' ? h('div', { class: 'foSpinner' }) : null, h('p', {}, text),
    retry ? h('button', { is: 'emby-button', class: 'raised emby-button', onclick: retry }, 'Try again') : null);
}

// ---- layout: a native series page. Artwork and overview come from the franchise's collection if it has them,
// otherwise from its first series; nothing is written anywhere.
async function sourceItem(franchise) {
  const user = ApiClient.getCurrentUserId();
  const info = await api('PageInfo/' + franchise.Id).catch(() => null);
  if (!info) { return {}; }
  const one = (id) => (id ? ApiClient.getItem(user, id).catch(() => null) : null);
  const [poster, backdrop] = await Promise.all([one(info.PosterItemId), one(info.BackdropItemId)]);
  // The administrator's uploaded images win when they load; otherwise the item images above are used.
  const [customPoster, customBackdrop] = await Promise.all([
    info.CustomPoster ? artworkImage(franchise.Id, 'poster', info.CustomPoster).then(loads) : null,
    info.CustomBackdrop ? artworkImage(franchise.Id, 'backdrop', info.CustomBackdrop).then(loads) : null]);
  // The first accessible member's own description, never a join of several. A custom description wins.
  const members = info.MemberIds?.length ? (await ApiClient.getItems(user, { Ids: info.MemberIds.join(','), Fields: 'Overview,Genres' }).catch(() => ({ Items: [] }))).Items : [];
  const ordered = info.MemberIds.map((id) => members.find((m) => m.Id.replace(/-/g, '') === id.replace(/-/g, ''))).filter(Boolean);
  return {
    customPoster,
    customBackdrop,
    poster: poster?.ImageTags?.Primary ? poster : null,
    backdrop: backdrop?.BackdropImageTags?.length ? backdrop : null,
    overview: info.Description || ordered.find((m) => m.Overview)?.Overview || null,
    rating: ordered.find((m) => m.OfficialRating)?.OfficialRating || null,
    genres: [...new Set(ordered.flatMap((m) => m.Genres || []))].slice(0, 4) };
}


// The modes an administrator left enabled for this franchise (General > Viewing modes; a presentation choice, not access control). A remembered mode that is hidden is neither used
// nor forgotten (it applies again if the mode is shown again); the page then opens in the configured default, else the first shown mode. The server never lets all four be hidden.
function shownModes() {
  const hidden = state.franchise?.HiddenModes || [];
  const shown = MODES.filter(([m]) => !hidden.includes(m));
  return shown.length ? shown : MODES;
}
function fallbackMode() {
  const shown = shownModes().map(([m]) => m);
  const wanted = state.franchise?.DefaultMode;
  return wanted && shown.includes(wanted) ? wanted : shown.includes('flat') ? 'flat' : shown[0];
}

function years(items) {
  const ys = items.map((i) => i?.ProductionYear).filter(Boolean);
  if (!ys.length) { return null; }
  const a = Math.min(...ys), z = Math.max(...ys);
  return a === z ? String(a) : `${a} - ${z}`;
}

// Jellyfin's own placeholder: a theme-coloured card background with a Material icon, as native cards without artwork.
const placeholderClass = (name) => 'defaultCardBackground defaultCardBackground' + (1 + ([...String(name)].reduce((n, c) => n + c.charCodeAt(0), 0) % 5));
const placeholderIcon = (name) => icon(name, 'foIcon');

function header(view, mode) {
  const src = state.source || {};
  const poster = src.customPoster || (src.poster ? ApiClient.getImageUrl(src.poster.Id, { type: 'Primary', maxHeight: 600, tag: src.poster.ImageTags.Primary, quality: 90 }) : null);
  const backdrop = src.customBackdrop || (src.backdrop ? ApiClient.getImageUrl(src.backdrop.Id, { type: 'Backdrop', maxWidth: 1600, tag: src.backdrop.BackdropImageTags[0], quality: 80 }) : null);
  // A choice made by the user is remembered (and only that: what the page picks by itself is not).
  const choose = (changes) => {
    const fresh = { ...(changes.view ? { viewId: changes.view } : {}), ...(changes.mode ? { mode: changes.mode } : {}) };
    if (Object.keys(fresh).length) { state.saved = { viewId: null, mode: null, ...(state.saved || {}), ...fresh }; prefsClient.save(state.franchise.Id, fresh); }
    go({ ...changes, node: null, season: null, from: null });
  };
  const overview = src.overview ? h('p', { class: 'overview foOverview foClamp', id: 'foOverview' }, src.overview) : null;
  const more = overview && src.overview.length > 260 ? h('button', { type: 'button', class: 'foLink emby-button', 'aria-expanded': 'false', 'aria-controls': 'foOverview',
    onclick: (e) => { const open = overview.classList.toggle('foClamp') === false; e.target.textContent = open ? 'Show less' : 'Show more'; e.target.setAttribute('aria-expanded', String(open)); } }, 'Show more') : null;
  return h('div', { class: 'foHero' },
    backdrop ? h('div', { class: 'foBackdrop', style: `background-image:url("${backdrop}")` }) : null,
    h('div', { class: 'foHeroInner' },
      h('div', { class: 'foPoster' + (poster ? '' : ' foNoPoster ' + placeholderClass(state.franchise.Name)), style: poster ? `background-image:url("${poster}")` : null }, poster ? null : placeholderIcon('tv')),
      h('div', { class: 'foInfo foHeroText' },
        h('div', { class: 'nameContainer foNameContainer' }, h('h1', { class: 'itemName foItemName' }, h('bdi', {}, state.franchise.Name))), // Jellyfin's title wrapper: skins style the name as on a series page
        h('div', { class: 'itemMiscInfo foMeta', id: 'foMeta' }, src.rating ? h('span', { class: 'mediaInfoItem mediaInfoOfficialRating' }, src.rating) : null,
          src.genres?.length ? h('span', { class: 'mediaInfoItem foGenres' }, src.genres.join(', ')) : null),
        h('div', { class: 'foActions' }, h('div', { id: 'foNext', class: 'foNext' })),
        h('div', { class: 'foModes', role: 'group', 'aria-label': 'Show as' },
          shownModes().length > 1 ? shownModes().map(([m, label]) => h('button', { type: 'button', class: 'foMode emby-button' + (m === mode ? ' foOn' : ''), 'aria-pressed': String(m === mode), onclick: () => m !== mode && choose({ mode: m }) }, label)) : null,
          state.views.length > 1 ? h('label', { class: 'foSelect' }, h('span', {}, 'View'),
            h('select', { class: 'emby-select-withcolor foSelectBox', 'aria-label': 'View', onchange: (e) => choose({ view: e.target.value }) },
              state.views.map((v) => h('option', { value: v.Id, selected: v.Id === view.Id }, v.Name)))) : null,
          state.saved ? h('button', { type: 'button', class: 'foLink emby-button foReset', title: 'Forget the view and mode you chose for this franchise and show its default', onclick: resetSaved }, 'Reset saved view') : null),
        overview, more)));
}

async function render(token, view) {
  remember(); // before the old content goes: the season and scroll positions of the page being left
  const p = state.params;
  const mode = state.mode;
  const app = root;
  const body = h('div', { class: 'foBody' });
  const head = header(view, mode);
  if (p.get('node') && mode !== 'manual' && mode !== 'chronological') { head.classList.add('foCompact'); }
  app.replaceChildren(head, body);
  const back = !state.browser && state.returning && (mode === 'flat' || mode === 'grouped') && !p.get('node') ? readState(sessionStorage, state.franchise.Id, pageKey(view, mode)) : null;
  app.scrollTop = 0; // a remembered vertical position is applied once the content exists (renderFlat); before that the page is only "Loading…" and could not scroll
  state.browser?.destroy(); state.browser = null; state.plainPage = null;
  state.sentinel?.disconnect(); state.sentinel = null; state.timeline = null; // a timeline's observers, when this render shows another mode
  state.lazy?.disconnect(); state.lazy = null;
  refreshNext();

  if (mode === 'manual' || mode === 'chronological') { await renderTimeline(token, body, view, mode); }
  else if (!p.get('node') && mode === 'flat') { await renderFlat(token, body, view, back); }
  else if (p.get('node')) { await renderItems(token, body, view); }
  else { await renderSections(token, body, view, back); }
}

function meta(parts) {
  const slot = document.getElementById('foMeta');
  if (!slot) { return; }
  for (const old of slot.querySelectorAll('.foMetaItem')) { old.remove(); }
  slot.prepend(...parts.filter(Boolean).map((t) => h('span', { class: 'mediaInfoItem foMetaItem' }, t)));
}

// ---- cards
function imageOf(item, height) {
  if (!item) { return null; }
  const tag = item.ImageTags?.Primary;
  if (tag) { return ApiClient.getImageUrl(item.Id, { type: 'Primary', maxHeight: height, tag, quality: 90 }); }
  if (item.SeriesPrimaryImageTag && item.SeriesId) { return ApiClient.getImageUrl(item.SeriesId, { type: 'Primary', maxHeight: height, tag: item.SeriesPrimaryImageTag, quality: 90 }); }
  return null;
}

const label = (item) => {
  if (!item) { return ''; }
  if (item.Type === 'Episode') { return (item.ParentIndexNumber != null && item.IndexNumber != null ? `S${item.ParentIndexNumber}:E${item.IndexNumber}${item.IndexNumberEnd ? '–' + item.IndexNumberEnd : ''} · ` : '') + item.Name; }
  return item.Name;
};

function progress(item) {
  const ud = item?.UserData;
  if (!ud || ud.Played || !ud.PlaybackPositionTicks || !item.RunTimeTicks) { return null; }
  return Math.min(100, Math.round((ud.PlaybackPositionTicks / item.RunTimeTicks) * 100));
}

function badges(item) {
  const ud = item?.UserData;
  const out = [];
  if (ud?.Played && item.Type !== 'Series' && item.Type !== 'Season') { out.push(h('span', { class: 'foBadge foPlayed', title: 'Watched' }, icon('check'), h('span', { class: 'foSr' }, 'Watched'))); }
  else if (ud?.UnplayedItemCount > 0) { out.push(h('span', { class: 'foBadge foCount', title: ud.UnplayedItemCount + ' unwatched' }, ud.UnplayedItemCount)); }
  return out;
}

// Artwork that is a poster (2:3): films, series, collections, seasons. In a 16:9 frame (timeline cards and rows, where films stand between episodes) it is shown whole,
// at its own proportions, never cropped or stretched; the frame keeps every card the same size, so the sequence and the play buttons line up.
const POSTER_TYPES = new Set(['Movie', 'Series', 'BoxSet', 'Season', 'Trailer']);
const isPoster = (item) => POSTER_TYPES.has(item?.Type);

// `art`: the uniform 16:9 look (D-059): landscape artwork where the item has it (a movie's Backdrop, else Thumb; others Thumb, else Backdrop); without it the poster stays, whole in the 16:9 frame.
function card({ item, title, subtitle, href, onclick, wide, tag, play, art }) {
  const land = art && wide ? landscapeOf(item) : null;
  const fit = wide && isPoster(item) && !land;
  const url = land ? ApiClient.getImageUrl(land.id, { type: land.type, maxHeight: 300, tag: land.tag, quality: 90 }) : imageOf(item, fit ? 450 : wide ? 300 : 450);
  const pct = progress(item);
  const media = h('div', { class: 'foImage' + (wide ? ' foWide' : '') + (fit ? ' foPosterFit' : '') + (url ? '' : ' ' + placeholderClass(title || item?.Name || '?')), style: url ? `background-image:url("${url}")` : null },
    url ? null : placeholderIcon(item?.Type === 'Movie' ? 'movie' : item?.Type === 'Episode' ? 'videocam' : 'tv'), badges(item),
    pct !== null ? h('div', { class: 'foProgress', title: pct + '% watched' }, h('div', { style: `width:${pct}%` })) : null,
    tag ? h('span', { class: 'foTag' }, tag) : null);
  const link = h('a', { class: 'foCard', href: href || '#', onclick: onclick ? (e) => { e.preventDefault(); onclick(e); } : null }, media,
    h('div', { class: 'foText' }, h('div', { class: 'foName', title }, title), subtitle ? h('div', { class: 'foSub' }, subtitle) : null));
  return h('div', { class: 'foCell' + (wide ? ' foCellWide' : ''), ...(href?.startsWith('#/details?id=') ? itemData(item) : {}) }, link, play ? playButton(play) : null);
}

// The accessible name says what plays ("Play S1:E3 · Title"), as on the inline cards; the tooltip stays short.
function playButton(play) {
  const verb = play.resume ? 'Resume' : 'Play';
  return h('button', { type: 'button', class: 'foPlay emby-button', title: verb, 'aria-label': play.name ? `${verb} ${play.name}` : verb, onclick: (e) => { e.stopPropagation(); play.run(); } }, icon('play_arrow'));
}

// ---- playback: through this browser's own Jellyfin session, so the native player, watched state and resume are used
export async function playItems(ids, startTicks) {
  if (!ids?.length || !ids[0]) { toast('Nothing to play.'); return; }
  try {
    const sessions = await ApiClient.getSessions({ DeviceId: ApiClient.deviceId() });
    const session = sessions?.[0];
    if (!session) { throw new Error('no session'); }
    await ApiClient.sendPlayCommand(session.Id, { ItemIds: ids.join(','), PlayCommand: 'PlayNow', StartPositionTicks: startTicks || 0 });
  } catch (e) {
    console.warn('[FranchiseOrganizer] play command failed, opening the item instead', e);
    openRoute(itemHref({ Id: ids[0] }));
  }
}

const resumeTicks = (item) => (progress(item) !== null ? item.UserData.PlaybackPositionTicks : 0);
const playOne = (item) => ({ resume: progress(item) !== null, name: label(item), run: () => playItems([item.Id], resumeTicks(item)) });

// ---- paging with revisions: a 412 means something changed since the first page, so start again from the top
async function paged(path, params, token, onPage) {
  let revision = null;
  for (let attempt = 0; attempt < 3; attempt++) {
    try {
      let start = 0, total = Infinity, first = true;
      while (start < total) {
        const page = await api(path, { ...params, startIndex: start, limit: 100, ...(revision ? { ifRevision: revision } : {}) });
        if (token !== state.token) { return; }
        revision = page.Revision || revision;
        total = page.TotalRecordCount;
        onPage(page.Items, first);
        first = false;
        start += 100;
        if (!page.Items.length) { break; }
      }
      return;
    } catch (e) {
      if (e?.status !== 412) { throw e; }
      toast('The franchise changed, so the list was reloaded.');
      revision = null;
    }
  }
  throw new Error('The franchise keeps changing');
}

// ---- layout control: List and Grid, compact, for one viewing mode. A choice is applied at once (no request) and remembered by the server for this user, franchise and mode.
const LAYOUT_DEFS = [['list', 'view_list', 'List layout'], ['grid', 'grid_view', 'Grid layout']];
function layoutControl(mode, onChange, choices = WIDE, current = layoutOf(mode, choices)) {
  const defs = LAYOUT_DEFS.filter(([l]) => choices.includes(l));
  const buttons = defs.map(([l, ic, text]) => h('button', { type: 'button', class: 'foLayoutBtn emby-button' + (l === current ? ' foOn' : ''), 'aria-pressed': String(l === current), 'aria-label': text, title: text, onclick: () => pick(l) }, icon(ic)));
  function pick(l) {
    if (l === current) { return; }
    current = l;
    buttons.forEach((b, n) => { const on = defs[n][0] === l; b.classList.toggle('foOn', on); b.setAttribute('aria-pressed', String(on)); });
    state.saved = { viewId: null, mode: null, ...(state.saved || {}), layouts: { ...(state.saved?.layouts || {}), [mode]: l } };
    prefsClient.save(state.franchise.Id, { layouts: { [mode]: l } });
    onChange(l);
  }
  return h('div', { class: 'foLayoutControl', role: 'group', 'aria-label': mode.startsWith('inline.') ? 'Episode layout' : 'Layout' }, buttons);
}

// The inline episode browser of a mode (Seasons or Shows), fed by the flat sections. Where it opens: the position remembered for a return, else the entry this user
// last chose here (saved on the server), else the entry holding Next Up.
// In Viewing Order and Release Order (`beside`), the same browser sits above the timeline as a companion: a series selector when there is more than one series, its own List/Grid/
// List/Grid control (remembered apart from the timeline's), the season remembered under the timeline's mode. It never changes the timeline.
function inlineBrowser(token, view, mode, sections, next, back, beside = false) {
  const chosen = state.saved?.entries?.[mode];
  let browser = null;
  const control = layoutControl('inline.' + mode, (l) => browser?.setLayout(l), WIDE, inlineLayoutOf(mode));
  const manySeries = new Set(sections.filter((s) => s.Kind === 'Season').map((s) => s.NodeId)).size > 1;
  browser = createEpisodeBrowser({
    franchiseId: state.franchise.Id, viewId: view.Id, sections, next, mode: beside ? (manySeries ? 'grouped' : 'flat') : mode,
    layout: inlineLayoutOf(mode), layoutControl: control, scroller: () => root, wantTop: back?.top || 0,
    saved: back || (chosen ? { key: chosen, left: 0, top: 0 } : null),
    load: (path, params) => api(path, params), play: (ids, ticks) => playItems(ids, ticks),
    isLive: () => token === state.token,
    onSelect: (key) => { state.saved = { viewId: null, mode: null, ...(state.saved || {}), entries: { ...(state.saved?.entries || {}), [mode]: key } }; prefsClient.save(state.franchise.Id, { entries: { [mode]: key } }); },
    onScroll: () => {}, onError: (text) => toast(text), openItem: (id) => { openRoute(itemHref({ Id: id })); },
    // The page's height changes when the cards arrive; a remembered vertical position is applied after that, not before.
    onReady: () => { if (back?.top) { restoreTop(token, back.top); } } });
  if (browser) { state.browser = browser; state.browserPage = pageKey(view, mode); }
  return browser;
}

// The "Episodes" section of a mode (9.4.4): its heading, a Hide/Show episodes toggle and the inline browser in a panel. Hidden or shown is remembered per franchise and mode
// ("viewer.<mode>"), written only when the user clicks the toggle. A viewer that opens hidden is not built (no episode requests) until it is first shown; hiding it later only
// hides the panel, so the season, series and layout stay. state.browser is a stand-in that is there either way: Next Up shows the viewer without remembering that, and a
// refresh of a hidden viewer waits until it is shown. Null when the sections hold no season (the page shows its shelves instead).
// Returns { el, built }: built says whether the browser exists already (then it restores a remembered page position itself, as before).
function viewerSection(token, view, mode, sections, next, back, beside = false) {
  if (!sections.some(isSeason)) { return null; }
  const entries = sections.filter((s) => isSeason(s) || isStandalone(s) || isGroup(s));
  const multi = seriesCount(sections) > 1;
  const startKey = chooseDefault(entries, next, back?.key || state.saved?.entries?.[mode]);
  let open = viewerOpen(state.saved?.layouts, mode);
  let real = null; let latestNext = next; let waiting = null; // waiting: a refresh asked for while hidden, as { next }
  const panel = h('div', { class: 'foViewerPanel', id: 'foViewer-' + mode });
  const current = h('span', { class: 'foViewerCurrent foSub' });
  const text = h('span', {});
  const ic = h('span', { class: 'foChevron', 'aria-hidden': 'true' });
  const toggle = h('button', { type: 'button', class: 'foViewerToggle emby-button', 'aria-controls': panel.id, onclick: () => { set(!open); keep(); } }, ic, text);
  const stand = {
    key: () => (real ? real.key() : startKey),
    left: () => (real ? real.left() : 0),
    refresh: (n) => { latestNext = n; if (real && open) { return real.refresh(n); } if (real) { waiting = { next: n }; } return undefined; },
    async jumpToNext() { set(true); await real?.jumpToNext(); },
    destroy: () => real?.destroy()
  };
  function build(first) {
    // Built at render: the page position of a return is restored by the browser. Built later: only the remembered season, never the old page position.
    real = inlineBrowser(token, view, mode, sections, latestNext, first ? back : (back ? { ...back, top: 0 } : null), beside);
    if (real) { panel.append(real.el); }
    if (token === state.token) { state.browser = stand; }
  }
  function draw() {
    toggle.setAttribute('aria-expanded', String(open));
    ic.replaceChildren(icon(open ? 'expand_less' : 'expand_more'));
    text.textContent = open ? 'Hide episodes' : 'Show episodes';
    panel.hidden = !open;
    const s = entries.find((x) => entryKey(x) === stand.key());
    current.textContent = !open && s ? entryLabel(s, multi) : '';
    current.hidden = open || !s;
  }
  // Shows or hides the panel. Building waits for the first showing; a refresh asked for while hidden runs now.
  function set(on) {
    if (on === open || token !== state.token) { return; }
    open = on;
    if (open && !real) { build(false); } else if (open && waiting) { real.refresh(waiting.next); }
    if (open) { waiting = null; }
    draw();
  }
  // The toggle's click: the only place the choice is remembered.
  function keep() {
    state.saved = { viewId: null, mode: null, ...(state.saved || {}), layouts: { ...(state.saved?.layouts || {}), ...viewerChange(mode, open).layouts } };
    prefsClient.save(state.franchise.Id, viewerChange(mode, open));
  }
  if (open) { build(true); }
  state.browser = stand; state.browserPage = pageKey(view, mode);
  draw();
  const el = h('div', { class: 'foSection' + (beside ? ' foCompanion' : '') },
    h('div', { class: 'foViewerHead' }, h('h2', { class: 'sectionTitle foSectionTitle' }, 'Episodes'), toggle, current), panel);
  return { el, built: !!real };
}

// A film in the List layout of a shelf (the same artwork, name, kind and Play as the cards).
function shelfRow(s, n) {
  const item = s.Item; const href = itemHref(item);
  return h('div', { class: 'foRow', 'data-index': n },
    h('div', { class: 'foIndex' }, n + 1),
    h('a', { class: 'foThumb', href }, card({ item, title: '', wide: true, href }).querySelector('.foImage')),
    h('div', { class: 'foInfo' }, h('a', { class: 'foName', href }, s.Name || item.Name || 'Untitled'), h('div', { class: 'foSub' }, KIND[s.Category] || '')),
    playButton(playOne(item)));
}

// The shelf of a franchise that has no inline episode browser (only films and specials): Grid or List, remembered per mode like every other layout.
function shelfSection(mode, title, sections, view) {
  let layout = layoutOf(mode);
  const box = h('div', {});
  const control = layoutControl(mode, (l) => { layout = l; draw(); }, WIDE, layoutOf(mode));
  function draw() {
    const art = layout !== 'list'; // Grid: the uniform 16:9 look (D-059)
    box.className = layout === 'list' ? 'foShelfList' : 'foGrid foGridWide';
    box.replaceChildren(...sections.map((s, n) => (layout === 'list' ? shelfRow(s, n) : sectionCard(s, view, art))));
  }
  draw();
  return h('div', { class: 'foSection' }, h('div', { class: 'foNoteRow' }, h('h2', { class: 'sectionTitle foSectionTitle' }, title), h('div', { class: 'foBrowserTools' }, control)), box);
}

// ---- Shows: the inline episode browser (series selector, then that series' seasons), then the series as cards (the way to a series' seasons page)
async function renderSections(token, body, view, back) {
  body.replaceChildren(status('loading', 'Loading…'));
  const grid = h('div', { class: 'foGrid' });
  const all = [];
  const flatAll = [];
  const nextEntry = nextFor(view, 'manual');
  const base = `Franchises/${state.franchise.Id}/Views/${view.Id}/Sections`;
  await Promise.all([
    paged(base, { presentation: 'grouped' }, token, (items, first) => { if (first) { grid.replaceChildren(); } all.push(...items); }),
    paged(base, { presentation: 'flat' }, token, (items) => flatAll.push(...items))]);
  const next = await nextEntry.catch(() => null);
  if (token !== state.token) { return; }
  for (const s of all) { grid.append(sectionCard(s, view)); }
  const seasons = flatAll.filter((s) => s.Kind === 'Season').length;
  meta([years(all.map((s) => s.Item)), seasons ? `${seasons} season${seasons === 1 ? '' : 's'}` : null]);
  if (!all.length) { body.replaceChildren(status('empty', 'Nothing in this view is available to you.')); return; }
  const parts = [];
  const viewer = viewerHere('grouped') ? viewerSection(token, view, 'grouped', flatAll, next, back) : null;
  if (!viewerHere('grouped')) { state.plainPage = pageKey(view, 'grouped'); }
  if (viewer) { parts.push(viewer.el); }
  const only = all.every((s) => s.Kind === 'Item');
  const heading = only ? (all.every((s) => s.Category === 'Movie') ? 'Movies' : 'Entries') : 'Shows';
  parts.push(!viewer && only ? shelfSection('grouped', heading, all, view) : h('div', { class: 'foSection' }, h('h2', { class: 'sectionTitle foSectionTitle' }, heading), grid));
  body.replaceChildren(...parts);
  state.sections = all;
  if (back?.top && !viewer?.built) { restoreTop(token, back.top); }
  refreshNext();
}

// The default page of a franchise: the inline episode browser (season selector + one row of episode cards), then the movies and specials, then the
// seasons as posters (the way to the full episode list of a season). One Sections request feeds all three; Timeline/Next is shared with the Play button.
async function renderFlat(token, body, view, back) {
  body.replaceChildren(status('loading', 'Loading…'));
  const all = [];
  const nextEntry = nextFor(view, 'manual');
  await paged(`Franchises/${state.franchise.Id}/Views/${view.Id}/Sections`, { presentation: 'flat' }, token, (items) => all.push(...items));
  const next = await nextEntry.catch(() => null);
  if (token !== state.token) { return; }
  const seasons = all.filter((s) => s.Kind === 'Season');
  const standalone = all.filter(isStandalone);
  const groups = all.filter((s) => s.Kind === 'Group');
  const total = seasons.reduce((n, s) => n + (s.EpisodeCount ?? s.ItemCount ?? s.Item?.ChildCount ?? 0), 0);
  // A season split into parts (episode ranges) is still one season.
  const seasonCount = new Set(seasons.map((s) => s.Item?.Id ?? s.NodeId)).size;
  meta([years(all.map((s) => s.Item)), seasonCount ? plural(seasonCount, 'season') : null, total ? plural(total, 'episode') : null, standalone.length ? plural(standalone.length, standalone.every((s) => s.Category === 'Movie') ? 'movie' : 'movie or special', standalone.every((s) => s.Category === 'Movie') ? 'movies' : 'movies and specials') : null]);
  if (!all.length) { body.replaceChildren(status('empty', 'Nothing in this view is available to you.')); return; }
  const parts = [];
  const viewer = viewerHere('flat') ? viewerSection(token, view, 'flat', all, next, back) : null;
  if (!viewerHere('flat')) { state.plainPage = pageKey(view, 'flat'); }
  if (viewer) { parts.push(viewer.el); }
  if (standalone.length) {
    const heading = standalone.every((s) => s.Category === 'Movie') ? 'Movies' : 'Movies and specials';
    parts.push(!viewer && !seasons.length && !groups.length && standalone.every((s) => s.Kind === 'Item') ? shelfSection('flat', heading, standalone, view)
      : h('div', { class: 'foSection' }, h('h2', { class: 'sectionTitle foSectionTitle' }, heading), h('div', { class: 'foGrid' }, standalone.map((s) => sectionCard(s, view)))));
  }
  if (groups.length) { parts.push(h('div', { class: 'foSection' }, h('h2', { class: 'sectionTitle foSectionTitle' }, 'Groups'), h('div', { class: 'foGrid' }, groups.map((s) => sectionCard(s, view))))); }
  if (seasons.length) { parts.push(h('div', { class: 'foSection' }, h('h2', { class: 'sectionTitle foSectionTitle' }, 'Seasons'), h('div', { class: 'foGrid' }, seasons.map((s) => sectionCard(s, view))))); }
  body.replaceChildren(...parts);
  state.sections = all;
  if (back?.top && !viewer?.built) { restoreTop(token, back.top); }
  refreshNext();
}

// The page's vertical position after a return: applied when the content has been laid out, and once more shortly after (images and the Movies shelf settle),
// unless the user has scrolled meanwhile.
function restoreTop(token, top) {
  let applied = null;
  const apply = () => { if (token !== state.token || !root || (applied !== null && Math.abs(root.scrollTop - applied) > 4)) { return; } root.scrollTop = top; applied = root.scrollTop; };
  requestAnimationFrame(apply);
  setTimeout(apply, 500);
}

const KIND = { Movie: 'Movie', Special: 'Special', Ova: 'OVA', Short: 'Short', Featurette: 'Featurette', Other: 'Other' };

function sectionCard(s, view, art = false) {
  const item = s.Item;
  const sub = s.Kind === 'Season' ? item?.SeriesName : s.Kind === 'Group' ? `${s.ItemCount} item${s.ItemCount === 1 ? '' : 's'}` : s.Kind === 'Item' ? KIND[s.Category] : null;
  const title = s.Name || item?.Name || 'Untitled';
  const drill = () => go({ node: s.NodeId, season: s.SeasonNumber ?? null, from: null });
  if (s.Kind === 'Item') {
    return card({ item, title, subtitle: sub, href: itemHref(item), tag: KIND[s.Category], play: item ? playOne(item) : null, wide: art, art });
  }
  return card({ item, title: s.Number != null && s.Kind === 'Season' && s.Number !== item?.IndexNumber ? `${title}` : title, subtitle: sub, onclick: drill, href: '#/franchise?' + state.params, wide: art, art });
}

// ---- items of one section: seasons of a series, episodes of a season, a group's items
async function renderItems(token, body, view) {
  const node = state.params.get('node');
  const season = state.params.get('season');
  body.replaceChildren(status('loading', 'Loading…'));
  const list = [];
  await paged(`Franchises/${state.franchise.Id}/Views/${view.Id}/Sections/${node}/Items`, season !== null ? { season } : {}, token, (items) => list.push(...items));
  if (token !== state.token) { return; }
  if (!list.length) { body.replaceChildren(status('empty', 'Nothing here is available to you.')); return; }
  const up = h('button', { class: 'foCrumb emby-button', onclick: () => history.back() }, icon('arrow_back'), ' Back');
  const seasons = list.every((i) => i.Type === 'Season' || i.Type === 'Series');
  if (seasons) {
    body.replaceChildren(up, h('div', { class: 'foGrid' }, list.map((i) => card({
      item: i, title: i.Name, subtitle: i.SeriesName,
      onclick: () => (i.IndexNumber != null ? go({ node, season: i.IndexNumber }) : openRoute(itemHref(i))), href: itemHref(i) }))));
    return;
  }
  const ids = list.map((i) => i.Id);
  body.replaceChildren(up, h('div', { class: 'foEpisodes' }, list.map((i, n) => episodeRow(i, ids, n))));
}

// An episode as a native-style list entry: thumbnail with progress, number and title, runtime, play.
function episodeRow(i, ids, n) {
  const minutes = i.RunTimeTicks && i.RunTimeTicks >= 30 * TICKS ? Math.max(1, Math.round(i.RunTimeTicks / TICKS / 60)) + ' min' : null;
  const thumb = card({ item: i, title: '', wide: true, href: itemHref(i) }).querySelector('.foImage');
  return h('div', { class: 'listItem foEpisode' },
    h('a', { class: 'foThumb', href: itemHref(i), 'aria-label': i.Name }, thumb),
    h('div', { class: 'listItemBody foInfo' },
      h('a', { class: 'foName listItemBodyText', href: itemHref(i) }, label(i)),
      h('div', { class: 'foSub' }, [i.Type === 'Episode' ? null : i.Type, minutes, i.UserData?.Played ? 'Watched' : null].filter(Boolean).join(' · ')),
      i.Overview ? h('div', { class: 'foOverviewLine' }, i.Overview) : null),
    playButton({ resume: progress(i) !== null, name: label(i), run: () => playItems(ids.slice(n), resumeTicks(i)) }));
}

// ---- timelines
// Viewing Order and Release Order (Phase 9.4.1B): a window of the timeline is rendered, never the whole of it. Pages are fetched as the user nears either end (List and Grid:
// the page scrolls), with Load more / Show earlier entries kept as fallbacks. At most MAX_RENDERED entries stay in the page; the far end is
// dropped (and fetched again when the user comes back), keeping what is on screen still. Search and jump work on the server's outline of the whole order, so a distant
// entry is reached by loading the page around it, not every page before it. Indexes, order and item IDs are the server's; Play always queues from the server.
const MAX_RENDERED = 300;
const LEAD = 10; // entries loaded before a jump target, so it has context above it
const tlKey = (view, mode) => `fo.tl.${state.franchise?.Id}.${view.Id}.${mode}`;
function readTimeline(view, mode) { try { return JSON.parse(sessionStorage.getItem(tlKey(view, mode)) || 'null'); } catch { return null; } }

async function renderTimeline(token, body, view, order) {
  const orderLabel = MODES.find(([key]) => key === order)[1];
  const franchise = state.franchise.Id;
  const base = `Franchises/${franchise}/Views/${view.Id}/Timeline`;
  let layout = layoutOf(order);
  const shape = () => 'foList' + (layout === 'grid' ? ' foListGrid' : '');
  const list = h('div', { class: shape() });
  const loaded = []; // the rendered window, in order: a layout change redraws from this, with no request
  const lazy = lazyArt();
  state.lazy?.disconnect(); state.lazy = lazy;
  const foot = h('div', { class: 'foFoot' });
  const head = h('div', { class: 'foFoot' });
  const counter = h('div', { class: 'foTlCount', role: 'status', 'aria-live': 'polite' });
  body.replaceChildren(status('loading', 'Loading entries…'));
  const back = state.returning && !state.params.get('from') ? readTimeline(view, state.mode) : null;
  // Coming back: the page around the entry that was first on screen (not the old window's top, which may be far above it after scrolling).
  const from = back ? Math.max(0, (Number.isInteger(back.at) ? back.at - LEAD : back.top | 0)) : Math.max(0, parseInt(state.params.get('from') || '0', 10) || 0);
  let top = from, next = from, total = Infinity, revision = null, busy = null, failed = false, retry = null, gen = 0, autoRun = 0;
  let outline = null, outlineLoad = null;
  const live = () => token === state.token;

  // One page. A stale revision (the franchise or library changed) restarts the window where it is; the caller drops what it asked for.
  async function load(start) {
    try {
      const page = await api(base, { order, startIndex: start, limit: PAGE, ...(revision ? { ifRevision: revision } : {}) });
      if (!live()) { return null; }
      revision = page.Revision || revision;
      total = page.TotalRecordCount;
      return page;
    } catch (e) {
      if (e?.status !== 412 || !live()) { throw e; }
      toast('The franchise changed, so the list was reloaded.');
      revision = null; outline = null; outlineLoad = null;
      setTimeout(() => live() && reset(top), 0);
      return null;
    }
  }

  const items = () => [...list.children].filter((el) => el.dataset.index !== undefined);
  const rows = (entries) => { const els = entries.map((e) => (layout === 'list' ? timelineRow(e) : timelineCard(e))); lazy.watch(els); return els; };
  const pos = (el) => el.getBoundingClientRect().top;
  const keepStill = (el, before) => { const d = pos(el) - before; if (!d) { return; } if (root) { root.scrollTop += d; } };
  const lastIndex = () => (loaded.length ? loaded[loaded.length - 1].Index : top - 1);

  // Released by the next render or hide() even if this render is abandoned before it finishes (replaced below by the full set once the page is shown).
  state.sentinel = { disconnect() { state.cleanup?.abort(); } };

  // How many of the first n entries may go: in a grid whole rows only, so the entries that stay keep their columns.
  function droppable(n, fromStart) {
    if (layout === 'grid' && fromStart) { const across = Math.max(1, getComputedStyle(list).gridTemplateColumns.split(' ').length); n -= n % across; }
    return Math.max(0, n);
  }
  // Focus never falls out of the list with a dropped entry: it moves to the nearest entry that stays (without scrolling), so the keyboard keeps its place.
  function keepFocus(gone, stay) {
    if (!stay || !gone.some((el) => el.contains(document.activeElement))) { return; }
    (stay.querySelector('a[href], button') || stay).focus({ preventScroll: true });
  }
  function dropStart(n) {
    const kids = items(); n = droppable(n, true); if (!n) { return; }
    const keep = kids[n]; const before = keep ? pos(keep) : 0;
    keepFocus(kids.slice(0, n), keep);
    for (const el of kids.slice(0, n)) { lazy.forget(el); el.remove(); }
    loaded.splice(0, n); top = loaded[0]?.Index ?? top;
    if (keep) { keepStill(keep, before); }
  }
  function dropEnd(n) {
    const kids = items(); n = droppable(n, false); if (!n) { return; }
    keepFocus(kids.slice(-n), kids[kids.length - n - 1]);
    for (const el of kids.slice(-n)) { lazy.forget(el); el.remove(); }
    loaded.splice(-n); next = lastIndex() + 1;
  }

  async function more(auto) {
    if (busy || next >= total || (auto && failed)) { return; }
    busy = 'end'; failed = false; retry = () => more(); updateFoot();
    const g = gen;
    try {
      const page = await load(next);
      if (!page || g !== gen) { return; }
      const fresh = page.Items.filter((e) => e.Index > lastIndex()); // never a duplicate, never out of order
      loaded.push(...fresh);
      list.append(...rows(fresh));
      next = Math.max(next, page.StartIndex + PAGE);
      if (!page.Items.length) { next = total; } // a short page that ends the list ends the loop
      if (loaded.length > MAX_RENDERED) { dropStart(loaded.length - MAX_RENDERED); }
    } catch { if (g === gen) { failed = true; } }
    finally { if (g === gen) { busy = null; updateFoot(); } }
    if (auto && g === gen && !failed) { followUp(); }
  }
  async function earlier(auto) {
    if (busy || top <= 0 || (auto && failed)) { return; } // after a failure only the Retry button asks again
    busy = 'start'; failed = false; retry = () => earlier(); updateFoot();
    const g = gen;
    try {
      const start = Math.max(0, top - PAGE);
      const page = await load(start);
      if (!page || g !== gen) { return; }
      const fresh = page.Items.filter((e) => e.Index < top);
      const keep = items()[0]; const before = keep ? pos(keep) : 0;
      loaded.unshift(...fresh);
      list.prepend(...rows(fresh));
      top = fresh.length ? fresh[0].Index : start;
      if (keep) { keepStill(keep, before); }
      if (loaded.length > MAX_RENDERED) { dropEnd(loaded.length - MAX_RENDERED); }
    } catch { if (g === gen) { failed = true; } }
    finally { if (g === gen) { busy = null; updateFoot(); } }
  }
  // An automatic load whose trigger is still in range asks again, a few times at most until the user scrolls: opening the page never fetches the whole franchise.
  function followUp() {
    if (autoRun >= 2 || next >= total) { return; }
    const near = foot.getBoundingClientRect().top < window.innerHeight + 600;
    if (near) { autoRun++; more(true); }
  }

  // Jump: show the window around an index (no page in between is loaded), then bring the entry into view and mark it briefly.
  async function reset(start) {
    const g = ++gen; busy = 'jump'; failed = false; retry = () => reset(start); updateFoot();
    try {
      const page = await load(Math.max(0, start));
      if (!page || g !== gen) { return false; }
      loaded.length = 0; loaded.push(...page.Items);
      top = page.Items[0]?.Index ?? page.StartIndex; next = page.StartIndex + PAGE;
      lazy.reset();
      list.replaceChildren(...rows(loaded));
      return true;
    } catch { if (g === gen) { failed = true; } return false; }
    finally { if (g === gen) { busy = null; updateFoot(); } }
  }
  function reveal(index, flash = true, block = 'center') {
    const el = list.querySelector(`[data-index="${index}"]`);
    if (!el) { return false; }
    el.scrollIntoView({ block, inline: block === 'start' ? 'start' : 'center' });
    if (flash) {
      el.classList.remove('foFlash'); void el.offsetWidth; el.classList.add('foFlash');
      setTimeout(() => el.classList.remove('foFlash'), 2200);
      if (!el.hasAttribute('tabindex')) { el.setAttribute('tabindex', '-1'); }
      el.focus({ preventScroll: true });
    }
    return true;
  }
  async function jumpTo(index, flash = true) {
    if (!(index >= 0) || index >= total) { return; }
    if (index >= top && index <= lastIndex() && reveal(index, flash)) { return; }
    if (await reset(Math.max(0, index - LEAD)) && live()) { reveal(index, flash); }
  }

  function updateFoot() {
    const shown = loaded.length ? `${top + 1}–${lastIndex() + 1}` : '0';
    // The full text for everyone (and screen readers); a compact copy shown instead on narrow screens.
    counter.replaceChildren(...(Number.isFinite(total) ? [h('span', { class: 'foTlCountFull' }, `Showing ${shown} of ${total}`), h('span', { class: 'foTlCountShort', 'aria-hidden': 'true' }, `${shown} / ${total}`)] : []));
    foot.replaceChildren(
      failed ? status('error', 'Could not load more.', () => { failed = false; (retry || more)(); })
        : busy === 'end' || busy === 'jump' ? h('div', { class: 'foEnd foLoading' }, 'Loading…')
        : next < total ? h('button', { type: 'button', class: 'emby-button raised foMore', onclick: () => more() }, `Load more (${lastIndex() + 1} of ${total})`)
        : h('div', { class: 'foEnd' }, `End of ${orderLabel} · ${total} entries`));
    head.replaceChildren(top > 0 ? (busy === 'start' ? h('div', { class: 'foEnd foLoading' }, 'Loading…') : h('button', { type: 'button', class: 'emby-button raised foMore', onclick: () => earlier() }, 'Show earlier entries')) : '');
  }

  // ---- the navigation bar: search, series, season, position, Next Up, beginning. The outline is fetched once, after the first page, and again if the timeline changed.
  const getOutline = () => {
    if (outline && outline.Revision === revision) { return Promise.resolve(outline); }
    outlineLoad ??= api(`${base}/Outline`, { order }).then((o) => { outlineLoad = null; if (!live()) { return null; } outline = o; fillJumps(); return o; }, () => { outlineLoad = null; return null; });
    return outlineLoad;
  };
  const results = h('ul', { class: 'foTlResults', role: 'listbox', 'aria-label': 'Search results', hidden: true });
  const say = h('span', { class: 'foSr', role: 'status', 'aria-live': 'polite' });
  const closeResults = () => { results.hidden = true; results.replaceChildren(); };
  const pick = (e) => { closeResults(); jumpTo(e.Index); };
  const searchBox = h('input', { type: 'search', class: 'foInput foTlSearch', placeholder: 'Search this order: title, series, S01E15…', 'aria-label': 'Search ' + orderLabel, autocomplete: 'off',
    oninput: () => { clearTimeout(searchBox._t); searchBox._t = setTimeout(runSearch, 150); },
    onkeydown: (e) => { if (e.key === 'ArrowDown' && !results.hidden) { e.preventDefault(); results.querySelector('button')?.focus(); } else if (e.key === 'Escape') { closeResults(); } else if (e.key === 'Enter') { e.preventDefault(); runSearch(true); } } });
  async function runSearch(first) {
    const q = searchBox.value.trim();
    if (!q) { closeResults(); say.textContent = ''; return; }
    const o = await getOutline();
    if (!o || searchBox.value.trim() !== q) { if (!o) { say.textContent = 'Search is not available right now.'; } return; }
    const found = Nav.search(o.Entries, q, 30);
    if (first && found.items.length) { pick(found.items[0]); return; }
    results.replaceChildren(...found.items.map((e) => h('li', { role: 'none' }, h('button', { type: 'button', role: 'option', class: 'foTlResult', onclick: () => pick(e),
      onkeydown: (ev) => { const all = [...results.querySelectorAll('button')]; const i = all.indexOf(ev.currentTarget);
        if (ev.key === 'ArrowDown') { ev.preventDefault(); all[i + 1]?.focus(); } else if (ev.key === 'ArrowUp') { ev.preventDefault(); (all[i - 1] || searchBox).focus(); } else if (ev.key === 'Escape') { closeResults(); searchBox.focus(); } } }, Nav.describe(e)))),
      found.more ? h('li', { class: 'foHint' }, `${found.more} more: refine the search`) : '', found.items.length ? '' : h('li', { class: 'foHint' }, 'No match in this order.'));
    results.hidden = false;
    say.textContent = found.items.length ? `${found.items.length + found.more} matches` : 'No match';
  }
  const seriesSel = h('select', { class: 'foInput foTlSeries', 'aria-label': 'Jump to a series', onfocus: () => getOutline(), onchange: (e) => { const v = e.target.value; fillSeasons(); if (v !== '') { jumpTo(Number(v)); } } },
    h('option', { value: '' }, 'Series…'));
  const seasonSel = h('select', { class: 'foInput foTlSeason', 'aria-label': 'Jump to a season', onfocus: () => getOutline(), onchange: (e) => { if (e.target.value !== '') { jumpTo(Number(e.target.value)); } } },
    h('option', { value: '' }, 'Season…'));
  function fillJumps() {
    if (!outline) { return; }
    const keep = seriesSel.value;
    seriesSel.replaceChildren(h('option', { value: '' }, 'Series…'), ...Nav.seriesList(outline.Entries).map((s) => h('option', { value: s.index, 'data-series': s.label, selected: String(s.index) === keep }, s.label)));
    fillSeasons();
  }
  function fillSeasons() {
    const series = seriesSel.selectedOptions[0]?.dataset.series || null;
    seasonSel.replaceChildren(h('option', { value: '' }, 'Season…'), ...(outline ? Nav.seasonList(outline.Entries, series) : []).map((s) => h('option', { value: s.index }, s.label)));
  }
  const posBox = h('input', { type: 'number', class: 'foInput foTlPos', min: 1, inputmode: 'numeric', placeholder: '#', 'aria-label': 'Go to position', onkeydown: (e) => { if (e.key === 'Enter') { e.preventDefault(); goPos(); } } });
  const goPos = () => { const i = Nav.positionIndex(posBox.value, total); if (i === null) { toast(`Enter a position from 1 to ${total}.`); return; } jumpTo(i); };
  async function jumpNext() { const n = await nextFor(view, order); if (!live()) { return; } if (n && n.Index >= 0) { jumpTo(n.Index); } else { toast('Everything here is watched.'); } } // the bar's Next up, and the hero's chip when there is no viewer
  const btn = (text, title, fn, ic) => h('button', { type: 'button', class: 'emby-button raised foTlBtn', title, 'aria-label': title, onclick: fn }, ic ? icon(ic) : '', ic ? h('span', { class: 'foTlBtnText' }, text) : text); // with an icon, the text is hidden on narrow screens
  const nav = h('div', { class: 'foTlNav', role: 'search', 'aria-label': 'Find in ' + orderLabel },
    h('div', { class: 'foTlFind' }, searchBox, results, say),
    seriesSel, seasonSel,
    h('span', { class: 'foTlGo' }, posBox, btn('Go', 'Go to the position', goPos)),
    btn('Next up', 'Jump to Next Up', jumpNext, 'skip_next'),
    btn('Beginning', 'Back to the beginning', async () => { await jumpTo(0, false); if (live()) { body.scrollIntoView({ block: 'start' }); } }, 'vertical_align_top'),
    counter);
  document.addEventListener('pointerdown', (e) => { if (!nav.contains(e.target)) { closeResults(); } }, { signal: cleanup().signal });

  // The inline episode browser shown above the timeline: its sections and Next Up are asked for alongside the first page.
  // Not asked for at all when the franchise offers no viewer in this order (T19).
  const companion = [];
  const withViewer = viewerHere(order);
  const companionReady = withViewer ? paged(`Franchises/${franchise}/Views/${view.Id}/Sections`, { presentation: 'flat' }, token, (items) => companion.push(...items)).then(() => true, () => false) : Promise.resolve(false);
  const companionNext = withViewer ? nextFor(view, order).catch(() => null) : Promise.resolve(null);
  let first = await load(from);
  if (first && !first.Items.length && from > 0 && total > 0) { first = await load(0); } // a remembered window beyond a timeline that has since become shorter
  if (!first) { return; }
  if (!first.Items.length && total === 0) { body.replaceChildren(status('empty', 'No entries are available to you in this order.')); return; }
  loaded.push(...first.Items);
  top = first.Items[0]?.Index ?? from;
  list.append(...rows(first.Items));
  next = first.StartIndex + PAGE;
  // List or Grid: the same entries in the same order; the first entry the user can see stays where it is (at the top of the page nothing moves).
  const relayout = (l) => {
    const kids = items();
    const rect = (el) => el.getBoundingClientRect();
    const firstSeen = kids.find((el) => rect(el).bottom > (root ? rect(root).top : 0) + 1);
    const at = firstSeen?.dataset.index; const before = firstSeen ? rect(firstSeen).top : undefined;
    layout = l;
    list.className = shape();
    lazy.reset();
    list.replaceChildren(...rows(loaded));
    const el = at !== undefined ? list.querySelector(`[data-index="${at}"]`) : null;
    if (el && root && before !== undefined) { root.scrollTop += rect(el).top - before; }
    pageObs.unobserve(foot); pageObs.observe(foot); pageObs.unobserve(head); pageObs.observe(head); // the page's own triggers count again
  };
  const control = layoutControl(order, relayout, WIDE, layoutOf(order));
  const [haveSections, nextUp] = await Promise.all([companionReady, companionNext]);
  if (!live()) { return; }
  const viewer = haveSections ? viewerSection(token, view, order, companion, nextUp, null, true) : null;
  body.replaceChildren(h('div', { class: 'foNoteRow' }, h('div', { class: 'foNote' }, order === 'chronological' ? 'Sorted by release date. Entries without a date come last.' : 'In the sequence set for this view.'), h('div', { class: 'foBrowserTools' }, control)),
    viewer ? viewer.el : '',
    viewer ? h('h2', { class: 'sectionTitle foSectionTitle' }, orderLabel) : '', h('div', { class: 'foTlSection' }, nav, head, list, foot)); // the bar sticks while its timeline is on screen
  // The bar's height, for the entries' scroll margin: a jump lands below the sticky bar, whatever its wrapped height.
  const section = nav.parentElement;
  section.style.setProperty('--fo-tl-nav', `${nav.offsetHeight}px`); // now, not on the observer's first callback: the restore below runs before it
  const navObs = new ResizeObserver(() => section.style.setProperty('--fo-tl-nav', `${nav.offsetHeight}px`));
  navObs.observe(nav);
  state.cleanup?.signal.addEventListener('abort', () => navObs.disconnect(), { once: true });
  updateFoot();
  const pageObs = new IntersectionObserver((hits) => { for (const x of hits) { if (x.isIntersecting) { if (x.target === foot) { more(true); } else { earlier(true); } } } }, { rootMargin: '600px' });
  pageObs.observe(foot); pageObs.observe(head);
  // The scroll position itself is the trigger (throttled to one check per frame); the observers above are a second path. Either way more() and earlier()
  // ignore a call while a page is on its way, so no page is ever asked for twice.
  let ticking = false;
  const nearEnds = () => {
    ticking = false;
    if (!live() || busy) { return; }
    if (foot.getBoundingClientRect().top < window.innerHeight + 600) { more(true); }
    else if (top > 0 && head.getBoundingClientRect().bottom > -600) { earlier(true); }
  };
  const onScroll = () => { autoRun = 0; if (!ticking) { ticking = true; requestAnimationFrame(nearEnds); } };
  root?.addEventListener('scroll', onScroll, { passive: true }); list.addEventListener('scroll', onScroll, { passive: true });
  window.addEventListener('scroll', onScroll, { passive: true, signal: state.cleanup?.signal });
  // No disconnect of state.sentinel here: it is this render's own interim sentinel (render() disconnected the previous one), and its abort would end state.cleanup
  // made above, taking the bar's observer and the window listeners with it..
  state.sentinel = { disconnect() { pageObs.disconnect(); navObs.disconnect(); root?.removeEventListener('scroll', onScroll); state.cleanup?.abort(); } };
  if (viewer) { refreshNext(); } // the hero's "Next up" now opens the season in the inline browser
  setTimeout(() => live() && getOutline(), 400); // fills the series and season lists; search waits for it if typed sooner
  // What is kept for coming back from the player: the window and the first entry on screen.
  const firstOnScreen = () => { const kids = items(); const r = (el) => el.getBoundingClientRect(); const el = kids[Nav.firstVisible(kids.map((x) => r(x).bottom), Math.max(root ? r(root).top : 0, r(nav).bottom))]; return el ? Number(el.dataset.index) : top; }; // not under the sticky bar
  state.timeline = { base, order, revision: () => revision, reveal: (index) => jumpTo(index), jump: jumpTo, next: jumpNext, save: () => { try { sessionStorage.setItem(tlKey(view, state.mode), JSON.stringify({ top, at: firstOnScreen() })); } catch { /* storage full or off */ } } };
  if (!viewer && !withViewer) { refreshNext(); } // no viewer here: the hero's "Next up" jumps in this timeline
  if (back && Number.isInteger(back.at)) { requestAnimationFrame(() => live() && reveal(back.at, false, 'start')); }
}

// Listeners of the current timeline that live on the document: removed with it.
function cleanup() { state.cleanup?.abort(); state.cleanup = new AbortController(); return state.cleanup; }

// Artwork of timeline entries is fetched when the entry is within a screen of the view: a 50-entry page costs a handful of image requests, in both layouts.
function lazyArt() {
  const obs = new IntersectionObserver((hits) => {
    for (const x of hits) { if (x.isIntersecting) { const el = x.target; if (el.dataset.bg) { el.style.backgroundImage = el.dataset.bg; delete el.dataset.bg; } obs.unobserve(el); } }
  }, { rootMargin: '600px 0px' });
  return {
    watch(els) { for (const el of els) { for (const im of el.querySelectorAll('.foImage')) { if (im.style.backgroundImage) { im.dataset.bg = im.style.backgroundImage; im.style.backgroundImage = ''; obs.observe(im); } } } },
    forget(el) { for (const im of el.querySelectorAll('.foImage')) { obs.unobserve(im); } },
    reset() { obs.disconnect(); },
    disconnect() { obs.disconnect(); } };
}

// What kind of entry this is, when it is not an episode: a movie, special, OVA... (episodes carry their number instead).
const kindOf = (e) => (e.Item?.Type === 'Episode' && !e.Category ? null : (e.Category ? KIND[e.Category] : e.Item?.Type) || null);

// The grid form of a timeline entry: the same artwork, number, title, series, date, watched mark and progress, and the same Play (queue from this entry) as the row.
function timelineCard(e) {
  const item = e.Item;
  const when = formatDay(e.Date);
  const cell = card({ item, title: label(item), subtitle: [item.SeriesName, when].filter(Boolean).join(' · '), href: itemHref(item), wide: true, art: true, tag: kindOf(e), play: { resume: progress(item) !== null, name: label(item), run: () => playFrom(e) } });
  cell.dataset.index = e.Index;
  cell.classList.add('foTlCard');
  return cell;
}

function timelineRow(e) {
  const item = e.Item;
  const when = formatDay(e.Date);
  const source = { Inherited: 'date taken from neighbouring episodes', Override: 'date set by an administrator', None: '' }[e.DateSource];
  const row = h('div', { class: 'foRow', 'data-index': e.Index },
    h('div', { class: 'foIndex' }, e.Index + 1),
    h('a', { class: 'foThumb', href: itemHref(item) }, card({ item, title: '', wide: true, href: itemHref(item) }).querySelector('.foImage')),
    h('div', { class: 'foInfo' },
      h('a', { class: 'foName', href: itemHref(item) }, label(item)),
      h('div', { class: 'foSub' }, [kindOf(e) && item.SeriesName ? h('span', { class: 'foKindPill' }, kindOf(e)) : '', kindOf(e) && item.SeriesName ? ' ' : '', item.SeriesName || kindOf(e) || item.Type, when ? ' · ' + when : '', source ? h('span', { class: 'foSource', title: source }, e.DateSource === 'Override' ? ' (set)' : e.DateSource === 'Inherited' ? ' (inherited)' : '') : ''])),
    playButton({ resume: progress(item) !== null, name: label(item), run: () => playFrom(e) }));
  return row;
}

// Plays an entry and queues the next ones in the same timeline.
async function playFrom(entry, again) {
  const order = state.mode === 'chronological' ? 'chronological' : 'manual';
  try {
    const page = await api(`Franchises/${state.franchise.Id}/Views/${state.view.Id}/Timeline`, { order, startIndex: entry.Index, limit: 50 });
    if (!page.Items?.length) { throw new Error('the timeline returned nothing'); }
    await playItems(page.Items.map((x) => x.Item.Id), again ? 0 : resumeTicks(page.Items[0].Item));
  } catch (e) {
    // The queue could not be built. A known entry still plays on its own; with none (Watch again) there is nothing valid to open, so the user is told and can retry.
    if (entry.Item?.Id) { playItems([entry.Item.Id], again ? 0 : resumeTicks(entry.Item)); } else { toast('Could not start playback. Check the connection and try again.'); }
  }
}

// ---- "next up" in the franchise, from the existing API: the Play / Resume button of the page. One request per view and order, shared with the episode browser.
function nextFor(view, order) {
  const key = `${view.Id}:${order}`;
  if (state.nextFor?.key !== key) {
    // "Everything is watched" is 204 No Content: an empty body is not JSON, so it is read as text (a parse error would have left the hero empty, as in 0.4.1.0).
    state.nextFor = { key, promise: ApiClient.ajax({ type: 'GET', url: ApiClient.getUrl(`Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Franchises/${state.franchise.Id}/Views/${view.Id}/Timeline/Next`, { order }), dataType: 'text' }).then((body) => (body ? JSON.parse(body) : null)) };
  }
  return state.nextFor.promise;
}

export async function refreshNext(fresh) {
  const slot = document.getElementById('foNext');
  if (!slot || !state.franchise || !state.view) { return; }
  const order = state.mode === 'chronological' ? 'chronological' : 'manual';
  if (fresh) { state.nextFor = null; }
  const token = state.token;
  try {
    const next = await nextFor(state.view, order);
    if (token !== state.token) { return; }
    if (!next || !next.Item) {
      state.next = null;
      if (fresh) { state.browser?.refresh(null); }
      slot.replaceChildren(h('button', { type: 'button', class: 'raised emby-button foPlayButton', onclick: () => playFrom({ Index: 0, Item: {} }, true) }, icon('replay'), ' Watch again'), h('span', { class: 'foSub' }, 'Everything is watched'));
      return;
    }
    state.next = next;
    if (fresh) { state.browser?.refresh(next); }
    const resume = progress(next.Item) !== null;
    const where = [episodeNumber(next.Item), next.Item.Name].filter(Boolean).join(' · ');
    const inline = !!state.browser;
    const inTimeline = !inline && !viewerHere(state.mode) && !!state.timeline?.next; // no viewer in this timeline: the chip jumps in it (T19)
    slot.replaceChildren(
      h('button', { type: 'button', class: 'raised button-submit emby-button foPlayButton', title: resume ? 'Resume' : 'Play the next unwatched entry', onclick: () => playFrom(next) }, icon('play_arrow'), h('span', {}, resume ? ' Resume' : ' Play')),
      h(inline || inTimeline ? 'button' : 'a', { class: 'foNextChip emby-button', ...(inline ? { type: 'button', onclick: () => state.browser?.jumpToNext() } : inTimeline ? { type: 'button', onclick: () => state.timeline?.next() } : { href: itemHref(next.Item) }), 'aria-label': 'Next up: ' + where },
        h('span', { class: 'foNextLabel' }, 'Next up'), h('span', { class: 'foNextInfo' }, where || label(next.Item))));
  } catch (e) { if (token === state.token) { slot.replaceChildren(); } }
}
