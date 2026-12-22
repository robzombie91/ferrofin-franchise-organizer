// The searchable media picker of the viewing-order editor (Phase 9.2): series, seasons, episodes, movies and specials from one box, found with Jellyfin's own search
// (as the signed-in administrator), a page at a time. The library is never loaded whole: a search asks for PAGE items, "Show more" asks for the next page, and the list
// shown is capped. The query, the filters, the results and the scroll position belong to the picker, not to a redraw of the editor, so consecutive additions keep them
// (BUG-008); only Clear empties them. Tested in the browser (research/phase0/phase92.mjs); the pure helpers are tested in tests/web/picker.test.mjs.
import { h, plural } from './dom.js';

export const PAGE = 20;
export const MAX_SHOWN = 300;
export const DEBOUNCE = 300;
export const TYPES = [['all', 'Everything'], ['Series', 'Series'], ['Season', 'Seasons'], ['Episode', 'Episodes'], ['Movie', 'Movies'], ['special', 'Specials']];
const dash = (id) => (id || '').replace(/-/g, '').toLowerCase();
export const same = (a, b) => !!a && !!b && dash(a) === dash(b);

// The query for one search page. Specials are episodes of season 0.
export function queryFor({ term, type, seriesId, season, start }) {
  const q = { SearchTerm: term, Recursive: true, StartIndex: start, Limit: PAGE, Fields: 'ProductionYear,PremiereDate,ParentIndexNumber,IndexNumber,SeriesName,SeriesId,SeasonId,ChildCount', SortBy: 'SortName', SortOrder: 'Ascending', EnableTotalRecordCount: true,
    IncludeItemTypes: type === 'all' ? 'Series,Season,Episode,Movie' : type === 'special' ? 'Episode' : type };
  if (type === 'special') { q.ParentIndexNumber = 0; }
  if (seriesId) { q.ParentId = seriesId; }
  if (season !== '' && season !== null && season !== undefined && (type === 'Episode' || type === 'Season' || type === 'special' || seriesId)) { q.ParentIndexNumber = Number(season); }
  return q;
}

// A short description of a result: "Series · 1999", "Episode · S2E5 · Show", "Movie · 2010".
export function describe(i) {
  const parts = i.Type === 'Season' ? [] : [i.Type === 'Episode' && i.ParentIndexNumber === 0 ? 'Special' : i.Type];
  if (i.Type === 'Episode') { parts.push(`S${i.ParentIndexNumber ?? '?'}E${i.IndexNumber ?? '?'}`); }
  if (i.Type === 'Season') { parts.push(i.IndexNumber === 0 ? 'Specials' : `Season ${i.IndexNumber ?? '?'}`); }
  if (i.SeriesName && i.Type !== 'Series') { parts.push(i.SeriesName); }
  if (i.ProductionYear) { parts.push(String(i.ProductionYear)); }
  return parts.join(' · ');
}

export const fetchSeasons = async (seriesId) => (await ApiClient.getJSON(ApiClient.getUrl(`Shows/${seriesId}/Seasons`, { userId: ApiClient.getCurrentUserId(), fields: 'ChildCount' }))).Items;

export function createPicker({ seriesOptions, status, onAdd, onPlace }) {
  // status(item) -> { added: bool, note: string } says whether the result is already in the order being edited.
  const st = { term: '', type: 'all', seriesId: '', season: '', items: [], total: 0, loading: false, error: null, searched: false, scroll: 0, seq: 0 };
  let timer = 0;
  const root = h('section', { class: 'foPicker', 'aria-label': 'Add from the library' });
  const live = h('div', { class: 'foWsSr', role: 'status', 'aria-live': 'polite' });
  const list = h('ul', { class: 'foPickList', 'aria-label': 'Search results', tabindex: 0 });
  list.addEventListener('scroll', () => { st.scroll = list.scrollTop; });
  const more = h('button', { type: 'button', class: 'emby-button raised foPickMore', onclick: () => run(false) }, 'Show more');
  const note = h('p', { class: 'foHint foPickNote' });
  const q = h('input', { type: 'search', class: 'foInput foPickQ', placeholder: 'Search series, seasons, episodes, movies…', 'aria-label': 'Search the library', value: st.term, autocomplete: 'off' });
  const typeSel = h('select', { class: 'foInput', 'aria-label': 'Show' }, TYPES.map(([v, t]) => h('option', { value: v }, t)));
  const seriesSel = h('select', { class: 'foInput', 'aria-label': 'Only from this series' });
  const seasonIn = h('input', { type: 'number', class: 'foInput foPickSeason', min: '0', placeholder: 'Season', 'aria-label': 'Only this season number' });

  const fillSeries = () => {
    const keep = st.seriesId;
    seriesSel.replaceChildren(h('option', { value: '' }, 'Any series'), ...seriesOptions().map((s) => h('option', { value: s.id, selected: s.id === keep }, s.name)));
  };

  const row = (i) => {
    const s = status(i);
    const img = i.ImageTags?.Primary ? ApiClient.getImageUrl(i.Id, { type: 'Primary', maxHeight: 96, tag: i.ImageTags.Primary, quality: 80 }) : null;
    const actions = [];
    const add = (label, fn, cls = '') => h('button', { type: 'button', class: `emby-button raised foBtn ${cls}`, 'aria-label': `${label}: ${i.Name}`, onclick: fn }, label);
    if (i.Type === 'Series') { actions.push(add(s.series ? 'Added' : 'Add series', () => onAdd(i, { as: 'series' }), s.series ? 'foIsAdded' : ''), add('Add a season…', () => onAdd(i, { as: 'season' }))); }
    else if (i.Type === 'Season') { actions.push(add(s.added ? 'Added' : 'Add season', () => onAdd(i, { as: 'seasonItem' }), s.added ? 'foIsAdded' : '')); }
    else { actions.push(add(s.added ? 'Added' : 'Add', () => onAdd(i, { as: 'item' }), s.added ? 'foIsAdded' : ''), add('Place between episodes…', () => onPlace(i))); }
    return h('li', { class: 'foPickRow' + (s.added || s.series ? ' foPickAdded' : ''), 'data-item-id': i.Id },
      h('div', { class: 'foWsThumb foPickThumb' }, img ? h('img', { src: img, alt: '', loading: 'lazy', width: 40, height: 60 }) : h('span', { 'aria-hidden': 'true' }, (i.Name || '?')[0])),
      h('div', { class: 'foPickText' }, h('b', {}, i.Name), h('small', {}, describe(i)), s.note ? h('span', { class: 'foWsChip ok' }, s.note) : null),
      h('div', { class: 'foPickActions' }, actions));
  };

  const paint = () => {
    list.replaceChildren(...st.items.slice(0, MAX_SHOWN).map(row));
    if (st.error) { note.textContent = st.error; } else if (!st.searched) { note.textContent = 'Type to search the library. Nothing is loaded until you do.'; }
    else if (!st.items.length && !st.loading) { note.textContent = 'Nothing found. Try another word, or another filter.'; }
    else { note.textContent = `${plural(st.total, 'result')}${st.items.length < st.total ? `, ${st.items.length} shown` : ''}${st.items.length >= MAX_SHOWN ? '. Narrow the search to see more.' : ''}`; }
    more.hidden = st.loading || st.items.length >= st.total || st.items.length >= MAX_SHOWN;
    more.disabled = st.loading;
    root.classList.toggle('foBusy', st.loading);
    list.scrollTop = st.scroll;
  };

  // A new search (reset) or the next page. An answer to an older search is dropped.
  async function run(reset) {
    const hasFilter = st.seriesId || st.type !== 'all';
    if (!st.term.trim() && !hasFilter) { st.items = []; st.total = 0; st.searched = false; st.loading = false; st.error = null; paint(); return; }
    const mine = ++st.seq;
    if (reset) { st.items = []; st.total = 0; st.scroll = 0; }
    st.loading = true; st.error = null; st.searched = true; paint();
    try {
      const r = await ApiClient.getItems(ApiClient.getCurrentUserId(), queryFor({ term: st.term.trim(), type: st.type, seriesId: st.seriesId, season: st.season, start: st.items.length }));
      if (mine !== st.seq) { return; }
      st.items = reset ? r.Items : [...st.items, ...r.Items];
      st.total = r.TotalRecordCount ?? st.items.length;
      live.textContent = `${plural(st.total, 'result')}.`;
    } catch { if (mine !== st.seq) { return; } st.error = 'The library could not be searched. Check the connection and try again.'; }
    st.loading = false; paint();
  }

  const soon = () => { clearTimeout(timer); timer = setTimeout(() => run(true), DEBOUNCE); };
  q.addEventListener('input', () => { st.term = q.value; soon(); });
  q.addEventListener('keydown', (e) => { if (e.key === 'Enter') { clearTimeout(timer); run(true); } });
  typeSel.addEventListener('change', () => { st.type = typeSel.value; run(true); });
  seriesSel.addEventListener('change', () => { st.seriesId = seriesSel.value; run(true); });
  seasonIn.addEventListener('input', () => { st.season = seasonIn.value; soon(); });
  // Near the end of the list the next page comes by itself.
  list.addEventListener('scroll', () => { if (!st.loading && st.items.length < st.total && st.items.length < MAX_SHOWN && list.scrollTop + list.clientHeight > list.scrollHeight - 80) { run(false); } });

  const clear = () => { clearTimeout(timer); st.seq++; Object.assign(st, { term: '', type: 'all', seriesId: '', season: '', items: [], total: 0, loading: false, error: null, searched: false, scroll: 0 }); q.value = ''; typeSel.value = 'all'; seriesSel.value = ''; seasonIn.value = ''; paint(); q.focus(); };
  fillSeries();
  root.append(h('div', { class: 'foPickBar' }, q, h('button', { type: 'button', class: 'emby-button raised', onclick: clear }, 'Clear')),
    h('div', { class: 'foPickFilters' }, h('label', {}, h('span', {}, 'Show'), typeSel), h('label', {}, h('span', {}, 'Series'), seriesSel), h('label', {}, h('span', {}, 'Season'), seasonIn)),
    note, list, more, live);
  paint();
  return { el: root, clear, repaint: () => { fillSeries(); const sc = st.scroll; paint(); list.scrollTop = sc; }, focus: () => q.focus(), state: st };
}
