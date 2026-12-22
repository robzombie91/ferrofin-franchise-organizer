// Placing a movie, special or other single item between the episodes of a series, visually (Phase 9.2): choose the series, then the season, then the episode, then
// before or after it, and see the item in its place between its neighbours ("E54, <the film>, E55") before applying. The anchor is stored with the series' stable source
// reference; the library's item IDs are never copied. Seasons are told apart by their own name and episode count, so two series that both have a "season 1" (or a season called
// 2019) cannot be mixed up. A multi-episode file is one choice (E5-E6): the engine places the item before or after the whole file. An unnumbered season cannot be anchored to
// (its key is its position, which changes), and the dialog says so.
import { h, trapTab } from './dom.js';
import { fetchSeasons } from './picker.js';

const EPISODES = 40;
const dash = (id) => (id || '').replace(/-/g, '').toLowerCase();
export const seasonLabel = (s) => (s.IndexNumber === null || s.IndexNumber === undefined ? `${s.Name} (unnumbered)` : s.IndexNumber === 0 ? 'Specials (season 0)' : s.IndexNumber >= 1000 ? `Season ${s.IndexNumber}` : `Season ${s.IndexNumber}`);
export const episodeLabel = (e) => `E${e.IndexNumber ?? '?'}${e.IndexNumberEnd && e.IndexNumberEnd !== e.IndexNumber ? `–E${e.IndexNumberEnd}` : ''}`;

// The anchor this choice describes, or null while it is incomplete.
export function anchorOf({ seriesId, season, episode, placement }) {
  if (!seriesId || !season || season.IndexNumber === null || season.IndexNumber === undefined || !episode || episode.IndexNumber === null || episode.IndexNumber === undefined) { return null; }
  return { SeriesItemId: seriesId, Season: season.IndexNumber, Episode: episode.IndexNumber, Placement: placement === 'Before' ? 'Before' : 'After' };
}

// The neighbours shown around the item. adjacentTo answers [previous, the episode, next] (the ends have only two).
export function contextOf(neighbours, episodeId, placement, name) {
  const at = neighbours.findIndex((n) => dash(n.Id) === dash(episodeId));
  if (at < 0) { return []; }
  const before = neighbours.slice(0, at), me = neighbours[at], after = neighbours.slice(at + 1);
  const mark = { inserted: true, name };
  return placement === 'Before' ? [...before.map((n) => ({ ep: n })), mark, { ep: me, anchor: true }, ...after.map((n) => ({ ep: n }))] : [...before.map((n) => ({ ep: n })), { ep: me, anchor: true }, mark, ...after.map((n) => ({ ep: n }))];
}

export function openAnchorDialog({ title, itemName, series, current, onApply, onRemove, opener }) {
  const st = { seriesId: current?.seriesItemId || series[0]?.id || '', season: null, episode: null, placement: current?.placement || 'After', seasons: [], episodes: [], total: 0, term: '', neighbours: [], seq: 0 };
  const err = h('p', { class: 'foWarn', role: 'alert' });
  const seriesSel = h('select', { class: 'foInput', 'aria-label': 'Series' }, series.map((s) => h('option', { value: s.id, selected: dash(s.id) === dash(st.seriesId) }, s.name)));
  const seasonBox = h('div', { class: 'foAnchorSeasons', role: 'radiogroup', 'aria-label': 'Season' });
  const find = h('input', { type: 'search', class: 'foInput', placeholder: 'Find an episode by number or title', 'aria-label': 'Find an episode', autocomplete: 'off' });
  const epList = h('ul', { class: 'foAnchorEpisodes', role: 'radiogroup', 'aria-label': 'Episode' });
  const moreBtn = h('button', { type: 'button', class: 'emby-button raised', onclick: () => loadEpisodes(false) }, 'Show more episodes');
  const place = ['After', 'Before'].map((p) => h('label', { class: 'foWsMode' }, h('input', { type: 'radio', name: 'foPlace', value: p, checked: st.placement === p, onchange: () => { st.placement = p; paintContext(); paintApply(); } }), ` ${p} this episode`));
  const ctx = h('div', { class: 'foAnchorContext', 'aria-live': 'polite' });
  const apply = h('button', { type: 'button', class: 'emby-button raised button-submit', onclick: () => { const a = anchorOf({ ...st, seriesId: st.seriesId }); if (a) { done(); onApply(a); } } }, 'Place here');
  const stale = current && !current.valid ? h('p', { class: 'foWarn' }, `This item is currently placed at ${current.text}, which is not available. Choose a new place, or remove the placement.`) : null;

  const done = () => { bg.remove(); opener?.focus?.(); };
  const bg = h('div', { class: 'foWsModal foAnchorModal', role: 'dialog', 'aria-modal': 'true', 'aria-label': title, onkeydown: (e) => { if (e.key === 'Escape') { e.stopPropagation(); done(); } else { trapTab(e, bg); } } },
    h('div', { class: 'foAnchorBox' }, h('h3', {}, title), h('p', { class: 'foHint' }, `“${itemName}” is shown between the episodes you choose. The series' own order is not changed.`), stale,
      h('label', { class: 'foField' }, h('span', {}, 'Series'), seriesSel), h('h4', {}, 'Season'), seasonBox,
      h('h4', {}, 'Episode'), find, epList, moreBtn, h('fieldset', { class: 'foPlace' }, h('legend', {}, 'Place the item'), ...place), h('h4', {}, 'In place'), ctx, err,
      h('div', { class: 'foRowActions' }, apply, current ? h('button', { type: 'button', class: 'emby-button raised button-delete', onclick: () => { done(); onRemove?.(); } }, 'Remove placement') : null,
        h('button', { type: 'button', class: 'emby-button raised', onclick: done }, 'Cancel'))));

  const paintApply = () => { const ok = !!anchorOf(st); apply.disabled = !ok; apply.textContent = ok ? `Place ${st.placement.toLowerCase()} ${episodeLabel(st.episode)} of ${seasonLabel(st.season)}` : 'Place here'; };
  const paintContext = () => {
    if (!st.episode) { ctx.replaceChildren(h('p', { class: 'foHint' }, 'Choose an episode to see where the item would sit.')); return; }
    ctx.replaceChildren(h('ol', { class: 'foContext' }, contextOf(st.neighbours.length ? st.neighbours : [st.episode], st.episode.Id, st.placement, itemName).map((c) => c.inserted
      ? h('li', { class: 'foContextInserted' }, h('b', {}, itemName), h('small', {}, 'the item, placed here'))
      : h('li', { class: c.anchor ? 'foContextAnchor' : '' }, h('b', {}, episodeLabel(c.ep)), ' ', c.ep.Name))));
  };
  const paintEpisodes = () => {
    epList.replaceChildren(...(st.episodes.length ? st.episodes.map((e) => h('li', {}, h('button', { type: 'button', role: 'radio', 'aria-checked': String(st.episode?.Id === e.Id), class: 'foAnchorPick' + (st.episode?.Id === e.Id ? ' foOn' : ''), onclick: () => pickEpisode(e) },
      h('b', {}, episodeLabel(e)), ' ', e.Name, e.PremiereDate ? h('small', {}, ' · ' + e.PremiereDate.slice(0, 10)) : null, e.IndexNumberEnd && e.IndexNumberEnd !== e.IndexNumber ? h('small', {}, ' · one file') : null))) : [h('li', { class: 'foHint' }, st.season ? 'No episodes found.' : 'Choose a season first.')]));
    moreBtn.hidden = st.episodes.length >= st.total;
  };
  const paintSeasons = () => {
    seasonBox.replaceChildren(...st.seasons.map((s) => {
      const usable = s.IndexNumber !== null && s.IndexNumber !== undefined;
      const twins = st.seasons.filter((x) => x.IndexNumber === s.IndexNumber).length > 1;
      return h('button', { type: 'button', role: 'radio', 'aria-checked': String(st.season?.Id === s.Id), disabled: !usable, class: 'foAnchorPick foAnchorSeason' + (st.season?.Id === s.Id ? ' foOn' : ''), onclick: () => pickSeason(s), title: usable ? s.Name : 'An unnumbered season cannot be used: its place in the list changes when seasons change.' },
        h('b', {}, seasonLabel(s)), s.Name && !/^season \d+$|^specials$/i.test(s.Name) && s.Name !== seasonLabel(s) ? h('small', {}, ` ${s.Name}`) : null, h('small', {}, ` · ${s.ChildCount ?? '?'} episodes${twins ? ' · same number as another season of this series' : ''}`));
    }));
    if (!st.seasons.length) { seasonBox.append(h('p', { class: 'foHint' }, 'This series has no seasons in the library.')); }
  };

  async function loadSeasons() {
    const mine = ++st.seq; st.season = null; st.episode = null; st.episodes = []; st.total = 0; st.neighbours = [];
    seasonBox.replaceChildren(h('p', { class: 'foHint' }, 'Loading seasons…')); paintEpisodes(); paintContext(); paintApply();
    try { const s = await fetchSeasons(st.seriesId); if (mine !== st.seq) { return; } st.seasons = s; err.textContent = ''; } catch { if (mine === st.seq) { err.textContent = 'The seasons could not be loaded.'; st.seasons = []; } }
    paintSeasons();
    if (current && dash(current.seriesItemId) === dash(st.seriesId)) { const s = st.seasons.find((x) => x.IndexNumber === current.season); if (s) { await pickSeason(s, current.episode); } }
  }
  async function loadEpisodes(reset) {
    if (!st.season) { return; }
    const mine = ++st.seq;
    if (reset) { st.episodes = []; st.total = 0; }
    try {
      const r = await ApiClient.getItems(ApiClient.getCurrentUserId(), { ParentId: st.season.Id, IncludeItemTypes: 'Episode', SortBy: 'IndexNumber', SortOrder: 'Ascending', StartIndex: st.episodes.length, Limit: EPISODES, SearchTerm: st.term.trim() || undefined, Fields: 'PremiereDate,IndexNumber,IndexNumberEnd', EnableTotalRecordCount: true });
      if (mine !== st.seq) { return; }
      st.episodes = reset ? r.Items : [...st.episodes, ...r.Items]; st.total = r.TotalRecordCount ?? st.episodes.length; err.textContent = '';
    } catch { if (mine === st.seq) { err.textContent = 'The episodes could not be loaded.'; } }
    paintEpisodes();
  }
  async function pickSeason(s, episodeNumber) {
    st.season = s; st.episode = null; st.neighbours = []; st.term = ''; find.value = ''; paintSeasons(); paintContext(); paintApply();
    await loadEpisodes(true);
    if (episodeNumber !== undefined) { const e = st.episodes.find((x) => x.IndexNumber === episodeNumber); if (e) { await pickEpisode(e); } }
  }
  async function pickEpisode(e) {
    st.episode = e; paintEpisodes(); paintContext(); paintApply();
    const mine = st.seq;
    try {
      const n = await ApiClient.getJSON(ApiClient.getUrl(`Shows/${st.seriesId}/Episodes`, { userId: ApiClient.getCurrentUserId(), adjacentTo: e.Id, Fields: 'IndexNumber,IndexNumberEnd' }));
      if (mine === st.seq && st.episode?.Id === e.Id) { st.neighbours = n.Items; paintContext(); }
    } catch { /* the context is only a help */ }
  }

  seriesSel.addEventListener('change', () => { st.seriesId = seriesSel.value; loadSeasons(); });
  let t = 0;
  find.addEventListener('input', () => { clearTimeout(t); t = setTimeout(() => { st.term = find.value; loadEpisodes(true); }, 250); });
  document.body.append(bg);
  paintEpisodes(); paintContext(); paintApply();
  if (st.seriesId) { loadSeasons(); } else { seasonBox.replaceChildren(h('p', { class: 'foWarn' }, 'Add a series to this order first: an item is placed between the episodes of a series in the franchise.')); }
  seriesSel.focus();
}
