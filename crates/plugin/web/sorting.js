// Phase 9.4.3: which listing Jellyfin Web is showing, sorted and filtered how, and the sort values of native items and of a franchise card.
// Pure functions, no DOM and no requests (tests/web/sorting.test.mjs); library.js does the requests and the placing.
//
// Jellyfin Web 12.4's React library pages keep their view settings in localStorage under `${viewType} - ${libraryId}` ([RUN] Phase 9.0b and 9.4.3;
// [SRC] the web bundle's `getSettingsKey`): { SortBy: [...], SortOrder: 'Ascending'|'Descending', StartIndex, Filters: { Status, Genres, ... }, Alphabet }.
// No key means the defaults (SortName, Ascending, no filter). The tab is the URL's `tab` parameter, else the user's landing tab (local user setting
// `${userId}-landing-${libraryId}`), else the first tab. Jellyfin 12.4's server orders every SortBy field in the one SortOrder, and the web's own sort
// options all end with SortName ([SRC] RequestHelpers.GetOrderBy, BaseItemRepository.ApplyOrder).
import { sortKeyOf, compare } from './order.js';

// The listing tabs that get franchise cards: the main listing of each library type, and the Movies favourites (an implied IsFavorite filter).
// Every other tab (Suggestions, Collections, Genres, Studios, Episodes, Upcoming, Playlists) shows no franchise card: a franchise is not a collection,
// genre or episode, and the Collections tab already lists the franchise's own native collection.
const TABS = {
  movies: { 0: { viewType: 'movies', kind: 'Movie' }, 2: { viewType: 'favorites', kind: 'Movie', favorites: true } },
  tv: { 0: { viewType: 'series', kind: 'Series' } }
};
const VIEW_INDEX = { movies: { movies: 0, suggestions: 1, favorites: 2, collections: 3, genres: 4, studios: 5, playlists: 6 }, tv: { series: 0, suggestions: 1, upcoming: 2, genres: 3, studios: 4, episodes: 5, collections: 6, playlists: 7 } };

/** The supported sort modes, by Jellyfin Web's SortBy lists. Anything else (Random, ratings, runtime, play count, date played) is unsupported. */
export const MODES = {
  SortName: 'name',
  'DateCreated,SortName': 'added',
  'ProductionYear,PremiereDate,SortName': 'release',
  'PremiereDate,SortName': 'premiere',
  'DateLastContentAdded,SortName': 'contentAdded'
};
/** The item fields the sort values need (one request per page; the same for the franchise's members). */
export const FIELDS = 'SortName,DateCreated,PremiereDate,ProductionYear,DateLastMediaAdded';

const parse = (text) => { try { const v = JSON.parse(text); return v && typeof v === 'object' ? v : null; } catch { return null; } };

/**
 * What the listing on screen is. `route` is movies, tv or list (from the hash); `get(key)` reads localStorage.
 * Returns null when this tab shows no franchise card, or { viewType, kind, favorites, settings } where settings is null for a page without stored React
 * settings (the legacy #/list route: the name order is then inferred as before 9.4.3).
 */
export function listingOf(route, library, tab, userId, get) {
  if (route === 'list') { return { viewType: null, kind: null, favorites: false, settings: null }; }
  const tabs = TABS[route];
  if (!tabs || !library) { return null; }
  let index = tab === null || tab === undefined || tab === '' ? null : Number(tab);
  if (index === null) {
    const landing = userId ? get(`${userId}-landing-${library}`) : null;
    index = landing && VIEW_INDEX[route][landing] !== undefined ? VIEW_INDEX[route][landing] : 0;
  }
  const view = tabs[index];
  if (!view) { return null; }
  const stored = get(`${view.viewType} - ${library}`);
  const settings = stored === null || stored === undefined ? {} : parse(stored);
  return { ...view, favorites: !!view.favorites, settings: settings || {}, corrupt: stored !== null && stored !== undefined && !settings };
}

/** The sort mode ('name', 'added', 'release', 'premiere', 'contentAdded'), or null when unsupported; and 'asc' or 'desc'. */
export function sortOf(settings) {
  const by = Array.isArray(settings?.SortBy) ? settings.SortBy.join(',') : typeof settings?.SortBy === 'string' ? settings.SortBy : 'SortName';
  const order = settings?.SortOrder === 'Descending' ? 'desc' : 'asc';
  return { by, mode: MODES[by] || null, order };
}

// Filters Jellyfin Web 12.4 turns into query parameters, and how ([SRC] the web bundle's library query builder; Jellyfin.Api ItemsController binders).
const LISTS = { Genres: ['Genres', '|'], OfficialRatings: ['OfficialRatings', '|'], Tags: ['Tags', '|'], Years: ['Years', ','], StudioIds: ['StudioIds', ','],
  SeriesStatus: ['SeriesStatus', ','], VideoTypes: ['VideoTypes', ','], AudioLanguages: ['AudioLanguages', ','], SubtitleLanguages: ['SubtitleLanguages', ','] };
const STATUS = new Set(['IsPlayed', 'IsUnplayed', 'IsFavorite', 'IsResumable']);
const FEATURES = { HasSubtitles: 'HasSubtitles', HasTrailer: 'HasTrailer', HasSpecialFeature: 'HasSpecialFeature', HasThemeSong: 'HasThemeSong', HasThemeVideo: 'HasThemeVideo' };

/**
 * The query parameters of the listing's filters (without the letter), or null when a filter is present that this script does not know: the caller then
 * does not claim to know which franchises match or where they sort.
 */
export function filterParams(settings, favorites = false) {
  const params = {};
  const filters = settings?.Filters && typeof settings.Filters === 'object' ? settings.Filters : {};
  for (const [name, value] of Object.entries(filters)) {
    if (value === null || value === undefined || (Array.isArray(value) && value.length === 0)) { continue; }
    if (!Array.isArray(value)) { return null; }
    if (name === 'Status') {
      if (!value.every((v) => STATUS.has(v))) { return null; }
      params.Filters = value.join(',');
    } else if (LISTS[name]) {
      const [param, sep] = LISTS[name];
      if (value.some((v) => String(v).includes(sep))) { return null; } // cannot be sent faithfully
      params[param] = value.join(sep);
    } else if (name === 'Features') {
      for (const f of value) { if (!FEATURES[f]) { return null; } params[FEATURES[f]] = true; }
    } else if (name === 'VideoBasicFilter') {
      for (const f of value) {
        if (f === 'IsHD') { params.IsHD = true; } else if (f === 'IsSD') { params.IsHD = false; } else if (f === 'Is4K') { params.Is4K = true; } else if (f === 'Is3D') { params.Is3D = true; } else { return null; }
      }
    } else { return null; } // EpisodeFilter and anything newer: not known here
  }
  if (favorites) { params.IsFavorite = true; }
  return params;
}

/** The letter picker: { NameStartsWith } or { NameLessThan: 'A' } for "#", or {} when none. */
export function letterParams(settings) {
  const a = settings?.Alphabet;
  if (a === null || a === undefined || a === '') { return {}; }
  return a === '#' ? { NameLessThan: 'A' } : { NameStartsWith: String(a) };
}

/** Whether a franchise's sort key passes the letter picker, as Jellyfin's SortName test does (lower-cased prefix, or ordinal "< a" for "#"). */
export function letterMatches(key, letter) {
  if (letter.NameStartsWith) { return key.startsWith(letter.NameStartsWith.toLowerCase()); }
  if (letter.NameLessThan) { return key < letter.NameLessThan.toLowerCase(); }
  return true;
}

// A date as Jellyfin serialises it (1 to 7 fraction digits, maybe a zone) to a string that orders like the stored ticks.
export function dateKey(text) {
  if (!text) { return null; }
  const m = /^(\d{4}-\d{2}-\d{2})(?:T(\d{2}:\d{2}:\d{2})(?:\.(\d{1,7}))?)?/.exec(String(text));
  return m ? `${m[1]}T${m[2] || '00:00:00'}.${(m[3] || '').padEnd(7, '0')}` : null;
}

// Jellyfin's PremiereDate ordering falls back to the first of January of the production year ([SRC] OrderMapper).
const premiereOf = (item) => dateKey(item.PremiereDate) || (Number.isInteger(item.ProductionYear) ? `${String(item.ProductionYear).padStart(4, '0')}-01-01T00:00:00.0000000` : null);
const yearOf = (item) => (Number.isInteger(item.ProductionYear) ? item.ProductionYear : null);

/** The sort value of a native item (a tuple ending with its SortName key). */
export function valueOf(mode, item) {
  const key = sortKeyOf(item.SortName, item.Name);
  switch (mode) {
    case 'name': return [key];
    case 'added': return [dateKey(item.DateCreated), key];
    case 'release': return [yearOf(item), premiereOf(item), key];
    case 'premiere': return [premiereOf(item), key];
    case 'contentAdded': return [dateKey(item.DateLastMediaAdded), key];
    default: return null;
  }
}

/**
 * The franchise card's sort value from its members that match the listing (already filtered by Jellyfin): its own sort key; for Date added and Date
 * episode added the newest member (it is as new as its newest part); for Release date the earliest member (it begins with its first release). Null when
 * no member has the value: the caller then falls back rather than guess.
 */
export function franchiseValue(mode, members, key) {
  const pick = (values, newest) => values.filter((v) => v !== null).sort().at(newest ? -1 : 0) ?? null;
  switch (mode) {
    case 'name': return [key];
    case 'added': { const d = pick(members.map((m) => dateKey(m.DateCreated)), true); return d === null ? null : [d, key]; }
    case 'contentAdded': { const d = pick(members.map((m) => dateKey(m.DateLastMediaAdded)), true); return d === null ? null : [d, key]; }
    case 'premiere': { const d = pick(members.map(premiereOf), false); return d === null ? null : [d, key]; }
    case 'release': {
      const dated = members.map((m) => [yearOf(m), premiereOf(m)]).filter(([y, p]) => y !== null || p !== null);
      if (!dated.length) { return null; }
      dated.sort((a, b) => compareTuple([...a, ''], [...b, '']));
      return [dated[0][0], dated[0][1], key];
    }
    default: return null;
  }
}

/** Orders two sort values: a missing value first (SQLite orders NULL first ascending), numbers and dates by value, the last element (the SortName key) as Jellyfin's name order. */
export function compareTuple(a, b) {
  for (let i = 0; i < a.length; i++) {
    const x = a[i]; const y = b[i];
    if (x === y) { continue; }
    if (x === null) { return -1; }
    if (y === null) { return 1; }
    if (i === a.length - 1) { const c = compare(x, y); if (c) { return c; } continue; }
    if (typeof x === 'number') { return x < y ? -1 : 1; }
    return x < y ? -1 : 1;
  }
  return 0;
}

/** Whether a page's values follow the stated order (at least 90% of the distinct neighbouring pairs, as the name order is judged). */
export function follows(values, order, cmp = compareTuple) {
  let agree = 0; let total = 0;
  for (let i = 1; i < values.length; i++) {
    const c = cmp(values[i - 1], values[i]);
    if (!c) { continue; }
    total++;
    if ((order === 'asc' && c < 0) || (order === 'desc' && c > 0)) { agree++; }
  }
  return total === 0 ? values.length > 0 : agree / total >= 0.9;
}
