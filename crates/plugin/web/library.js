// Franchise cards in Jellyfin Web's library listings, and optional hiding of the originals (presentation only).
//
// The server never filters anything: it tells this script, per user, which franchises have a member in which library
// (GET FranchiseOrganizer/LibraryEntries). On a library's listing page (#/tv, #/movies, #/list with a library id) a card
// built from a native card is inserted into the grid and links straight to #/franchise?id=. If a franchise hides its
// originals, their cards are hidden in the card's own listing and, once the replacement page is confirmed reachable,
// in every other library listing too (the server only offers hiding to users who can open a library showing the card). Nothing else is touched: not item pages, search, home rows,
// playback, nor any request. Anything that goes wrong leaves the stock listing as Jellyfin drew it.
import { sortKeyOf, detectOrderWith, placementWith } from './order.js';
import { listingOf, sortOf, filterParams, letterParams, letterMatches, valueOf, franchiseValue, compareTuple, follows, FIELDS } from './sorting.js';
import { artworkImage, routeClick, routeTo, icon } from './dom.js';
const LISTING = /^#\/(movies|tv|list)(\?|$|\/)/;
const dash = (id) => (id || '').replace(/-/g, '').toLowerCase();
let observer = null;
let data = null; // the last LibraryEntries answer: kept across navigations (a revisit is placed before the first paint) and refreshed on each one
let busy = false;
let nav = 0; // navigation token: answers for an earlier navigation never act on a later one
let unavailable = -1; // the navigation whose LibraryEntries request failed with nothing known: its listing is left as Jellyfin draws it
const reach = new Map(); // franchise -> whether its replacement page answered for this user (needed before hiding in a library without the card)

const api = (path) => ApiClient.ajax({ type: 'GET', url: ApiClient.getUrl('Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/' + path), dataType: 'json' });
const libraryId = () => dash(new URLSearchParams(location.hash.split('?')[1] || '').get('topParentId') || new URLSearchParams(location.hash.split('?')[1] || '').get('parentId'));
const nameOf = (card) => (card.querySelector('.cardText bdi, .cardText')?.textContent || '').trim();
const natives = (container) => [...container.querySelectorAll('.card[data-id]')].filter((c) => !c.dataset.foFranchise);

// The paged, vertically wrapping grid of the active library page, not the horizontal rows of other tabs.
function grids() {
  return [...document.querySelectorAll('.page:not(.hide) .itemsContainer.vertical-wrap')].filter((c) => c.offsetParent !== null && natives(c).length > 0);
}

export function build(template, entry) {
  const c = template.cloneNode(true);
  for (const a of [...c.attributes]) { if (/^data-(?!fo-)/.test(a.name)) { c.removeAttribute(a.name); } }
  c.dataset.foFranchise = entry.FranchiseId;
  c.removeAttribute('data-fo-hidden');
  c.style.display = '';
  // Jellyfin's delegated handlers act on .itemAction / data-id: none of them may see this card. A plain link does the work.
  // The hover state stays (card-hoverable and an empty overlay), so the card darkens, zooms or shines like its neighbours
  // under Jellyfin's own styles and themes (ElegantFin and the KefinTweaks skins key their animations on them). Only the
  // overlay's buttons go: they would act on the template's item.
  c.querySelectorAll('.cardOverlayContainer').forEach((o) => o.replaceChildren());
  c.querySelectorAll('.indicators, .cardIndicators, .innerCardFooter, .cardOverlayButton, .cardProgressBar, .playedIndicator').forEach((e) => e.remove());
  c.querySelectorAll('[data-id], [data-action]').forEach((e) => { e.removeAttribute('data-id'); e.removeAttribute('data-action'); e.classList.remove('itemAction'); });
  const href = '#/franchise?id=' + entry.FranchiseId;
  const scalable = c.querySelector('.cardScalable') || c;
  const link = Object.assign(document.createElement('a'), { className: 'foCardLink', href });
  link.setAttribute('aria-label', entry.Name);
  // A plain click opens the franchise through Jellyfin's router, as its own cards do, so the entry carries the router's state and Back from it behaves (T27, D-054).
  const viaRouter = (e) => { if (routeClick(e, href) && routeTo(href)) { e.preventDefault(); } };
  link.addEventListener('click', viaRouter);
  scalable.append(link);
  const texts = c.querySelectorAll('.cardText');
  texts.forEach((t, i) => {
    t.querySelectorAll('a').forEach((a) => { a.setAttribute('href', href); a.addEventListener('click', viaRouter); });
    const target = t.querySelector('bdi') || t.querySelector('a') || t;
    target.textContent = i === 0 ? entry.Name : 'Franchise';
  });
  const image = c.querySelector('.cardImageContainer');
  if (image) {
    // Start from Jellyfin's own placeholder (theme background and icon), whatever the template card looked like.
    image.style.backgroundImage = '';
    image.classList.remove('coveredImage', 'lazy', 'lazy-hidden', 'blurhashed');
    for (const a of ['data-src', 'data-blurhash']) { image.removeAttribute(a); } // Jellyfin's lazy loader would otherwise paint the template's artwork
    image.replaceChildren(); // the template's lazy-loaded <img> and blurhash wrapper carry its artwork
    const content = c.querySelector('.cardContent');
    if (content && !/defaultCardBackground\d/.test(content.className)) { content.classList.add('defaultCardBackground', 'defaultCardBackground' + (1 + ([...entry.Name].reduce((n, ch) => n + ch.charCodeAt(0), 0) % 5))); }
    image.append(icon(template.dataset.type === 'Movie' ? 'movie' : 'tv', 'cardImageIcon'));
    // An uploaded poster (if the administrator chose one) first; if it cannot be loaded the automatic or member image below is used instead.
    const itemUrl = ApiClient.getImageUrl(entry.ImageItemId, { type: 'Primary', maxHeight: 500, quality: 90 });
    const paint = (url, onFail) => {
      const probe = new Image();
      probe.onload = () => { image.style.backgroundImage = `url("${url}")`; image.classList.add('coveredImage'); image.querySelector('.cardImageIcon')?.remove(); };
      if (onFail) { probe.onerror = onFail; }
      probe.src = url;
    };
    if (entry.CustomPoster) { artworkImage(entry.FranchiseId, 'poster', entry.CustomPoster).then((url) => (url ? paint(url, () => paint(itemUrl)) : paint(itemUrl))); } else { paint(itemUrl); }
  }
  return c;
}

// Jellyfin Web 12.4's library pages are React pages: the Previous/Next buttons and the "1-100 of 285" range sit in the toolbar outside the
// page element and carry no btnPreviousPage/btnNextPage class (BUG-006). Older pages keep those classes. Icons are locale independent.
function pagesAround() {
  const buttons = [...document.querySelectorAll('button')].filter((b) => !b.closest('.card') && b.offsetParent !== null);
  const flag = (legacy, icon) => {
    const b = document.querySelector('.page:not(.hide) ' + legacy) || buttons.find((x) => x.querySelector(`svg[data-testid="${icon}"]`));
    return !!b && !b.disabled;
  };
  const range = [...document.querySelectorAll('span')].map((e) => e.children.length ? null : /^(\d+)\s*[-\u2013]\s*(\d+)\D+(\d+)$/.exec(e.textContent.trim())).find(Boolean);
  return { previous: flag('.btnPreviousPage', 'NavigateBeforeIcon'), next: flag('.btnNextPage', 'NavigateNextIcon'), start: range ? Number(range[1]) : null };
}

// What is on screen (Phase 9.4.3): the listing tab, and its sort, filters and letter as Jellyfin Web 12.4 stores them (see sorting.js). Computed on every
// pass: it is a handful of localStorage reads, and the user can change the sort or a filter at any time.
const KINDS = { movies: 'Movie', tv: 'Series' };
const route = () => location.hash.slice(2).split(/[?/]/)[0];
const hashParam = (name) => new URLSearchParams(location.hash.split('?')[1] || '').get(name);
const userId = () => dash(ApiClient.getCurrentUserId());
function planOf() {
  let listing = null;
  try { listing = listingOf(route(), libraryId(), hashParam('tab'), userId(), (k) => localStorage.getItem(k)); } catch { listing = null; }
  if (!listing) { return null; } // a tab without franchise cards
  const kind = listing.kind || KINDS[route()];
  if (listing.settings === null || listing.corrupt) { return { kind, legacy: true }; } // no stored React settings: the name order is inferred, as before 9.4.3
  const { by, mode, order } = sortOf(listing.settings);
  const filters = filterParams(listing.settings, listing.favorites);
  const letter = letterParams(listing.settings);
  const filtered = !!filters && Object.keys(filters).length > 0;
  const start = Number.isInteger(listing.settings.StartIndex) && listing.settings.StartIndex > 0 ? listing.settings.StartIndex : 0;
  return { kind, legacy: false, by, mode, order, filters, letter, filtered, start, sig: JSON.stringify([by, order, filters, letter]) };
}

// Which libraries can need this script, per user, from the last answer: lets a cold start hold a grid only where cards or hidden originals can appear,
// and never touch a library without franchises (no answer yet and no hint: held until the answer, at most HOLD_LIMIT).
// Before Jellyfin knows the signed-in user (a cold start paints its first listing very early) the last user's hint stands in.
const hintKey = (user) => `foLibraryHint-${user || 'last'}`;
function writeHint() {
  try {
    const all = data.Franchises || [];
    const hint = JSON.stringify({ libs: [...new Set(all.flatMap((f) => f.LibraryIds.map(dash)))], hides: all.some((f) => f.HideOriginals) });
    localStorage.setItem(hintKey(userId()), hint);
    localStorage.setItem(hintKey(), hint);
  } catch { /* storage full or blocked: no hint, no harm */ }
}
function hinted(library, user) {
  try {
    const h = JSON.parse(localStorage.getItem(hintKey(user)) || 'null');
    return !h || h.hides || h.libs.includes(library);
  } catch { return true; }
}

// Holding a grid: while a franchise card's place (or whether an original is hidden) is not known yet, the grid keeps its layout but is not painted, so
// the user never sees the native grid rearranged. Released in the same pass that completes it; never longer than HOLD_LIMIT (then the native grid
// shows, and any late change is applied as before 9.4.3). Only the grid, never the page; Jellyfin's toolbar and paging stay visible.
const HOLD_LIMIT = 2000;
const holds = new Map(); // grid -> fail-open timer
let gaveUp = new WeakSet(); // grids released by the timer during this navigation: not held again
function hold(grid) {
  if (holds.has(grid) || gaveUp.has(grid)) { return; }
  grid.dataset.foHeld = '1';
  grid.style.visibility = 'hidden';
  holds.set(grid, setTimeout(() => { gaveUp.add(grid); release(grid); }, HOLD_LIMIT));
}
function release(grid) {
  clearTimeout(holds.get(grid));
  holds.delete(grid);
  if (grid.dataset.foHeld) { grid.removeAttribute('data-fo-held'); grid.style.visibility = ''; }
}
function releaseAll() {
  for (const g of [...holds.keys()]) { release(g); }
  for (const g of document.querySelectorAll('[data-fo-held]')) { release(g); }
}

// The items a listing page shows, fetched with the fields the sort values need: the same query Jellyfin Web makes for the page (its sort, filters,
// letter and start), sent when the listing is opened or its state changes, so it arrives with Jellyfin's own answer. One request per page, as the
// per-page Ids lookup it replaces; it starts one item early, which is the previous page's last item (the neighbour a page-top card needs).
const facts = new Map(); // item id -> { SortName, Name, DateCreated, ... }, or null when the lookup failed. Kept across navigations, refreshed on each.
const asking = new Set();
let listingFetch = null; // { key, promise } of the listing query in flight
const pageSize = () => { const n = Number(localStorage.getItem(`${ApiClient.getCurrentUserId()}-libraryPageSize`)); return Number.isInteger(n) && n >= 0 ? n : 100; };
function prefetch(plan, library) {
  if (!plan || plan.legacy || !plan.mode || !plan.filters || !library) { return; }
  const size = pageSize();
  const key = `${nav}|${library}|${plan.sig}|${plan.start}|${size}`;
  if (listingFetch?.key === key || prefetch.done === key) { return; }
  const from = Math.max(0, plan.start - 1);
  const query = { ParentId: library, IncludeItemTypes: plan.kind, Recursive: true, Fields: FIELDS, SortBy: plan.by, SortOrder: direction(plan.order), ...plan.filters, ...plan.letter,
    StartIndex: from, EnableTotalRecordCount: false, EnableImages: false };
  if (size > 0) { query.Limit = size + plan.start - from; }
  const promise = ApiClient.getItems(ApiClient.getCurrentUserId(), query)
    .then((r) => {
      const items = r.Items || [];
      for (const i of items) { facts.set(i.Id, i); }
      if (plan.start > 0 && items[0]) { neighbours.set(`${library}|${plan.start + 1}|${plan.sig}|${plan.order}`, valueOf(plan.mode, items[0])); }
    }, () => {})
    .finally(() => { if (listingFetch?.key === key) { listingFetch = null; prefetch.done = key; } apply(); });
  listingFetch = { key, promise };
}
// Items still unknown after that (a page size the plugin could not read, the legacy #/list route): by Ids, once.
function requestFacts(cards) {
  if (listingFetch) { return; } // the listing query will bring them; asked again when it is back
  const ids = cards.map((c) => c.dataset.id).filter((id) => id && !facts.has(id) && !asking.has(id));
  if (!ids.length) { return; }
  ids.forEach((id) => asking.add(id));
  const fallback = () => { for (const id of ids) { if (!facts.has(id)) { facts.set(id, null); } } };
  ApiClient.getItems(ApiClient.getCurrentUserId(), { Ids: ids.join(','), Fields: FIELDS, EnableTotalRecordCount: false, EnableImages: false })
    .then((r) => { for (const i of r.Items || []) { facts.set(i.Id, i); } fallback(); }, fallback)
    .finally(() => { ids.forEach((id) => asking.delete(id)); apply(); });
}

// A card that would sit at the top of page 2+ depends on the last item of the previous page. Normally brought by the listing query; otherwise fetched once
// (one item, with the listing's own sort, filters and letter), then the placement reruns.
const neighbours = new Map(); // `${library}|${start}|${sort, filters, letter, order}` -> sort value of the previous page's last item, or null when it cannot be told
const neighbourAsking = new Set();
/** Asks for the neighbour if nobody is bringing it; true while it is on its way (the card then waits, held, instead of appearing late). */
function requestNeighbour(id, start, kind, mode, query) {
  if (neighbours.has(id)) { return false; }
  if (listingFetch || neighbourAsking.has(id)) { return true; }
  const library = libraryId();
  if (!library || !start || start < 2) { neighbours.set(id, null); return false; }
  neighbourAsking.add(id);
  ApiClient.getItems(ApiClient.getCurrentUserId(), { ParentId: library, IncludeItemTypes: kind || undefined, Recursive: true, Fields: FIELDS, StartIndex: start - 2, Limit: 1, EnableTotalRecordCount: false, EnableImages: false, ...query })
    .then((r) => { const item = r.Items?.[0]; neighbours.set(id, item ? valueOf(mode, item) : null); }, () => { neighbours.set(id, null); })
    .finally(() => { neighbourAsking.delete(id); apply(); });
  return true;
}
const direction = (order) => (order === 'desc' ? 'Descending' : 'Ascending');

// The members of this listing's franchises that match its filters, with their sort fields: one request (in chunks of 100 ids) as the signed-in user, so
// only items they can see, judged by Jellyfin itself. Kept per franchise and filter set, refreshed on each navigation. An empty answer means no member
// matches: the card is not shown in this filtered listing.
const memberFacts = new Map(); // `${franchise}|${filters}` -> matching members, or null when they cannot be told
const memberAsking = new Map(); // `${filters}` -> navigation key of the batch in flight
const membersOfEntry = (entry) => entry.Members || (entry.MemberIds?.length ? entry.MemberIds : null);
function prefetchMembers(plan, entries) {
  if (!plan || plan.legacy || !plan.mode || !plan.filters || !(plan.filtered || plan.mode !== 'name')) { return; }
  const fsig = JSON.stringify(plan.filters);
  const wanted = entries.filter((f) => membersOfEntry(f)?.length);
  const ids = [...new Set(wanted.flatMap((f) => membersOfEntry(f).map(dash)))].sort();
  const key = `${nav}|${fsig}|${ids.join(',')}`;
  if (memberAsking.get(fsig) === key || prefetchMembers.done?.has(key)) { return; }
  for (const f of entries) { if (!membersOfEntry(f)?.length) { memberFacts.set(`${f.FranchiseId}|${fsig}`, null); } } // an older server: members unknown
  if (!ids.length) { return; }
  memberAsking.set(fsig, key);
  const chunks = []; for (let i = 0; i < ids.length; i += 100) { chunks.push(ids.slice(i, i + 100)); }
  Promise.all(chunks.map((c) => ApiClient.getItems(ApiClient.getCurrentUserId(), { Ids: c.join(','), Fields: FIELDS, EnableTotalRecordCount: false, EnableImages: false, ...plan.filters }).then((r) => r.Items || [])))
    .then((lists) => {
      const found = new Map(lists.flat().map((i) => [dash(i.Id), i]));
      for (const f of wanted) { memberFacts.set(`${f.FranchiseId}|${fsig}`, membersOfEntry(f).map((m) => found.get(dash(m))).filter(Boolean)); }
    }, () => { for (const f of wanted) { if (!memberFacts.has(`${f.FranchiseId}|${fsig}`)) { memberFacts.set(`${f.FranchiseId}|${fsig}`, null); } } })
    .finally(() => {
      if (memberAsking.get(fsig) === key) { memberAsking.delete(fsig); }
      (prefetchMembers.done ??= new Set()).add(key);
      apply();
    });
}
function membersOf(entry, plan) {
  const id = `${entry.FranchiseId}|${JSON.stringify(plan.filters)}`;
  return memberFacts.has(id) ? memberFacts.get(id) : undefined; // undefined: the batch is on its way (or will be asked on the next pass)
}

const once = (pages) => ({ index: pages.previous ? null : 0 }); // unknown: shown once, first on the first page (the pre-9.4.3 rule for other sorts)

/**
 * Where the franchise card goes on this page: { index } (before that native card), { index: null } (another page), { index: null, excluded: true } (it
 * does not match the listing's filters or letter), or undefined while something loads.
 */
function targetIndex(cards, entry, plan, pages) {
  const key = sortKeyOf(entry.SortName, entry.Name);
  if (!plan.legacy) {
    if (!plan.mode || !plan.filters) { return once(pages); } // a sort or a filter this script does not support: never guessed, and nothing to fetch
    if (!letterMatches(key, plan.letter)) { return { index: null, excluded: true }; }
  }
  if (cards.some((c) => !facts.has(c.dataset.id))) { requestFacts(cards); return undefined; }
  const items = cards.map((c) => facts.get(c.dataset.id));
  if (items.some((i) => i === null)) { return once(pages); }

  if (plan.legacy) {
    const keys = items.map((i) => [sortKeyOf(i.SortName, i.Name)]);
    const order = detectOrderWith(keys, compareTuple);
    const id = `${libraryId()}|${pages.start}|${order}`;
    const result = placementWith(keys, [key], pages, neighbours.has(id) ? neighbours.get(id) : undefined, compareTuple, order);
    if (result.needsBefore && pages.start && requestNeighbour(id, pages.start, plan.kind, 'name', { SortBy: 'SortName', SortOrder: direction(order) })) { return undefined; }
    return { index: result.index };
  }
  let members = [];
  if (plan.filtered || plan.mode !== 'name') {
    members = membersOf(entry, plan);
    if (members === undefined) { return undefined; }
    if (members === null) { return once(pages); }
    if (!members.length) { return { index: null, excluded: true }; }
  }
  const value = franchiseValue(plan.mode, members, key);
  if (!value) { return once(pages); }
  const values = items.map((i) => valueOf(plan.mode, i));
  // The stored direction is checked against the page itself; a page that does not follow it (settings changed elsewhere, an older page) is not trusted.
  let order = plan.order;
  if (!follows(values, order)) {
    if (plan.mode !== 'name') { return once(pages); }
    order = detectOrderWith(values, compareTuple);
  }
  const id = `${libraryId()}|${pages.start}|${plan.sig}|${order}`;
  const result = placementWith(values, value, pages, neighbours.has(id) ? neighbours.get(id) : undefined, compareTuple, order);
  // On its way: held rather than shown and moved (or taken away) when it arrives.
  if (result.needsBefore && pages.start && requestNeighbour(id, pages.start, plan.kind, plan.mode, { SortBy: plan.by, SortOrder: direction(order), ...plan.filters, ...plan.letter })) { return undefined; }
  return { index: result.index };
}

function insertAt(card, cards, index) {
  if (index < cards.length) { cards[index].before(card); } else { cards[cards.length - 1].after(card); }
}

// Number of native cards in front of a card, in document order.
const nativesBefore = (card, cards) => cards.filter((c) => c.compareDocumentPosition(card) & Node.DOCUMENT_POSITION_FOLLOWING).length;

// Runs synchronously in the MutationObserver callback, i.e. after Jellyfin changed the grid and before the browser paints it.
function apply() {
  if (busy || !LISTING.test(location.hash)) { return; }
  busy = true;
  try {
    if (!window.ApiClient?.getCurrentUserId?.()) { // cold start: Jellyfin is drawing before this script can ask anything
      const library = libraryId();
      if (library && hinted(library)) { for (const g of grids()) { hold(g); } }
      return;
    }
    const plan = planOf();
    if (!plan) { restore(); return; } // a tab without franchise cards (Collections, Episodes, Genres...): the stock listing
    const library = libraryId();
    if (!data) { // first visit, answer not in yet: hold only where this user can have cards or hidden originals
      if (library && unavailable !== nav && hinted(library, userId())) { for (const g of grids()) { hold(g); } }
      return;
    }
    const entries = library ? (data.Franchises || []).filter((f) => f.LibraryIds.some((l) => dash(l) === library)) : [];
    if (entries.length) { prefetch(plan, library); prefetchMembers(plan, entries); }
    const wanted = new Map(entries.map((f) => [f.FranchiseId, f]));
    const owner = new Map();
    for (const f of entries) { if (f.HideOriginals) { for (const m of f.MemberIds) { if (!owner.has(dash(m))) { owner.set(dash(m), f); } } } }
    // Other libraries: hide the originals of franchises placed elsewhere, but only while their replacement page is confirmed reachable.
    const unsure = new Set(); // members of such franchises whose page has not answered yet: their grid is held until it does
    for (const f of data.Franchises || []) {
      if (!f.HideOriginals || wanted.has(f.FranchiseId)) { continue; }
      const r = reach.get(f.FranchiseId);
      for (const m of f.MemberIds) { if (r === true && !owner.has(dash(m))) { owner.set(dash(m), f); } else if (r === undefined) { unsure.add(dash(m)); } }
    }
    const current = grids();
    for (const g of [...holds.keys()]) { if (!current.includes(g)) { release(g); } } // replaced or emptied by Jellyfin
    for (const container of current) {
      // Reconcile: drop cards of franchises that no longer apply, never double up.
      const seen = new Set();
      for (const c of container.querySelectorAll('[data-fo-franchise]')) {
        const id = c.dataset.foFranchise;
        if (!wanted.has(id) || seen.has(id)) { c.remove(); } else { seen.add(id); }
      }
      const cards = natives(container);
      const pages = pagesAround();
      let pending = false;
      const elsewhere = new Set(); // cards that belong on another page of this listing: their originals are hidden here too
      for (const f of entries) {
        const target = targetIndex(cards, f, plan, pages);
        const existing = [...container.querySelectorAll('[data-fo-franchise]')].find((c) => c.dataset.foFranchise === f.FranchiseId);
        if (target === undefined) { pending = true; if (existing) { seen.add(f.FranchiseId); } continue; } // sort values still loading
        const index = target.index;
        // Another page, or not in this filtered listing at all: its originals are hidden here too (the card replaces them where it is shown).
        if (index === null) { existing?.remove(); seen.delete(f.FranchiseId); elsewhere.add(f.FranchiseId); continue; }
        if (existing) {
          // Rendering is asynchronous (cards arrive, the sort or the page changes): put an already placed card right if it is not.
          if (nativesBefore(existing, cards) !== index) { insertAt(existing, cards, index); }
        } else { insertAt(build(cards[0], f), cards, index); }
        seen.add(f.FranchiseId);
      }
      for (const card of cards) {
        const id = dash(card.dataset.id);
        const f = owner.get(id);
        const hide = !!f && (seen.has(f.FranchiseId) || elsewhere.has(f.FranchiseId) || !wanted.has(f.FranchiseId));
        if (hide && !card.dataset.foHidden) { card.dataset.foHidden = '1'; card.style.display = 'none'; }
        if (!hide && card.dataset.foHidden) { card.style.display = ''; card.removeAttribute('data-fo-hidden'); } // its franchise no longer hides it here
        if (!hide && unsure.has(id)) { pending = true; }
      }
      if (pending) { hold(container); } else { release(container); }
    }
  } catch (e) {
    console.warn('[FranchiseOrganizer] library cards failed; showing the stock listing', e);
    restore();
  } finally { busy = false; }
}

/** Asks, for this user, whether the franchise pages that would replace originals in this library really answer. Anything else: no hiding here. */
function probe(entries, mine) {
  return Promise.all(entries.map((f) => api('PageInfo/' + f.FranchiseId).then(() => true, () => false).then((ok) => { if (mine === nav) { reach.set(f.FranchiseId, ok); } })));
}

/** Puts every card back as Jellyfin drew it. */
export function restore() {
  releaseAll();
  for (const c of document.querySelectorAll('[data-fo-franchise]')) { c.remove(); }
  for (const c of document.querySelectorAll('[data-fo-hidden]')) { c.style.display = ''; c.removeAttribute('data-fo-hidden'); }
}

function observe() {
  if (observer) { return; }
  // Synchronous: the callback runs after Jellyfin changed the page and before it is painted, so the user sees the grid only once it is right.
  // Changes inside a card (images, blurhash, indicators) cannot move a card: skipped.
  observer = new MutationObserver((records) => { if (records.some((r) => !r.target.closest?.('.card'))) { apply(); } });
  observer.observe(document.body, { childList: true, subtree: true });
}

/** At start-up, before Jellyfin draws (main.js imports this module at once): on a listing page, watch from the first frame. */
export function early() {
  if (LISTING.test(location.hash) && document.body) { observe(); }
}

function stop() {
  observer?.disconnect();
  observer = null;
  releaseAll();
}

// One LibraryEntries request at a time, shared by quick successive navigations. A failure (or a request aborted by a reload) is not an answer: it
// resolves to null, and neither the kept answer nor the hint is replaced by it (an empty answer would tell the next cold start there is nothing to hold).
let entriesFetch = null;
function fetchEntries() {
  entriesFetch ??= api('LibraryEntries').catch(() => null).finally(() => { entriesFetch = null; });
  return entriesFetch;
}

/** Called on every navigation. Does nothing off the library listing pages. */
export async function listings() {
  if (!LISTING.test(location.hash)) { stop(); return; }
  const mine = ++nav;
  gaveUp = new WeakSet();
  // Everything kept between navigations belongs to one signed-in user: another user (sign-out and sign-in in the same tab) starts from nothing.
  if (cacheUser !== userId()) { forget(); cacheUser = userId(); }
  for (const [k, v] of facts) { if (v === null) { facts.delete(k); } } // a failed lookup is asked again on the next visit
  try {
    observe();
    apply(); // a revisit: placed at once from what is known, then refreshed below
    const fresh = await fetchEntries();
    if (mine !== nav || !LISTING.test(location.hash)) { return; }
    if (!fresh) { // no answer: whatever is known stays as it is; with nothing known, Jellyfin's own listing (fail open)
      if (!data) { unavailable = mine; releaseAll(); }
      return;
    }
    data = fresh;
    writeHint();
    if (!(data.Franchises || []).length) { stop(); restore(); return; }
    const here = libraryId();
    const elsewhere = (data.Franchises || []).filter((f) => f.HideOriginals && f.MemberIds.length && !f.LibraryIds.some((l) => dash(l) === here));
    apply();
    if (elsewhere.length) { await probe(elsewhere, mine); if (mine === nav) { apply(); } }
  } catch (e) {
    console.warn('[FranchiseOrganizer] library cards unavailable; showing the stock listing', e);
    stop();
    restore();
  }
}

let cacheUser = null;
function forget() {
  neighbours.clear();
  facts.clear();
  memberFacts.clear();
  reach.clear();
  neighbourAsking.clear();
  prefetch.done = null;
  prefetchMembers.done = null;
  data = null;
}

/** After a setting changed: forget the answer and start again. */
export async function refresh() {
  forget();
  stop();
  restore();
  await listings();
}
