// Where a franchise card belongs in a library listing that Jellyfin sorted by name. Pure functions, no DOM, so they can be
// tested on their own (tests/web/order.test.mjs).
//
// Jellyfin sorts by SortName, which drops leading articles ("The Promised Neverland" sits under P) and pads numbers. A listing
// is therefore rarely strictly ordered by the visible titles, so the direction is judged by a large majority of neighbouring
// pairs rather than by every pair, and the active direction (ascending or descending) is honoured.
const ARTICLES = /^(the|a|an)\s+/i;
export const keyOf = (name) => (name || '').trim().replace(ARTICLES, '').toLowerCase();
/** Key of an item's SortName as Jellyfin stores it (articles already dropped); falls back to the visible title. */
export const sortKeyOf = (sortName, name) => (sortName ? sortName.trim().toLowerCase() : keyOf(name));
export const compare = (a, b) => a.localeCompare(b, undefined, { sensitivity: 'base', numeric: true });

/** 'asc', 'desc', or null when the keys do not follow a name order (another sort, or too little to tell). */
export const detectOrder = (keys) => detectOrderWith(keys, compare);

/** The same for any comparator (Phase 9.4.3: tuples of sort values). */
export function detectOrderWith(keys, cmp) {
  let up = 0;
  let down = 0;
  for (let i = 1; i < keys.length; i++) {
    const c = cmp(keys[i - 1], keys[i]);
    if (c < 0) { up++; } else if (c > 0) { down++; }
  }
  const pairs = up + down;
  if (keys.length < 2 || pairs === 0) { return null; }
  if (up / pairs >= 0.9) { return 'asc'; }
  if (down / pairs >= 0.9) { return 'desc'; }
  return null;
}

/**
 * Where the franchise card goes on this page of the listing.
 * `index`: the index among the native cards before which it goes (keys.length = after the last), or null when it belongs on another page.
 * An unrecognised order puts it first on the first page only, so it is shown once.
 * `needsBefore`: the card would sit at the top of a page that has a previous page, so its place depends on the last item of that previous
 * page; pass that item's key as `before` (null when unknown) and the card is shown here exactly when it sorts at or after it.
 * A card that sorts after the last item of a page is never claimed by that page: the next page claims it, so it is shown once, never twice and never lost.
 * @param {string[]} keys keyOf() of the native cards, in page order
 * @param {string} name the franchise name
 * @param {{previous: boolean, next: boolean}} pages whether Jellyfin offers a previous / next page
 * @param {string|null|undefined} before keyOf() of the last item of the previous page, when known
 */
export function placement(keys, name, pages, before) { return placementByKey(keys, keyOf(name), pages, before); }

/**
 * The same, for a key that is already a sort key. A custom sort name is used as Jellyfin uses a forced SortName: verbatim (lower-cased), so a leading
 * "The" is NOT dropped from it (use `sortKeyOf`), whereas a plain title has its article dropped (use `keyOf` / `placement`).
 */
export const placementByKey = (keys, key, pages, before) => placementWith(keys, key, pages, before, compare, detectOrder(keys));

/**
 * The placement rule for any comparator and a known order ('asc', 'desc', or null for unknown: once, first on the first page). Phase 9.4.3 uses it with
 * tuples of the listing's sort fields; the rule itself (one owner page, never twice, never lost, an unknown neighbour hides rather than guesses) is unchanged.
 */
export function placementWith(keys, key, pages, before, cmp, order) {
  if (!order) { return { index: pages.previous ? null : 0, needsBefore: false }; } // unknown order: once, on the first page
  const sign = order === 'asc' ? 1 : -1;
  let index = keys.findIndex((k) => cmp(k, key) * sign > 0);
  if (index < 0) { index = keys.length; }
  if (index === keys.length && pages.next) { return { index: null, needsBefore: false }; }
  if (index === 0 && pages.previous) {
    if (before === undefined || before === null) { return { index: null, needsBefore: before === undefined }; }
    return { index: cmp(before, key) * sign <= 0 ? 0 : null, needsBefore: false };
  }
  return { index, needsBefore: false };
}

/** The index among the native cards before which the franchise card goes, or null when it belongs on another page (see placement). */
export const insertionIndex = (keys, name, pages, before) => placement(keys, name, pages, before).index;
