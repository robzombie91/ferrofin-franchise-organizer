// The inline episode browser of the franchise page (Seasons and, since 0.6.1.0, By series): selectors and the episode cards in one of two layouts, "grid" (a wrapping grid that grows down the page) or "list" (a vertical list); a stored "carousel" reads as Grid (D-059). Drawn from the flat sections the page
// already fetched. Selecting a season loads that season's episodes only (bounded requests, cached); nothing else on the page is redrawn.
// Everything it starts (observers, in-flight loads) is stopped by destroy(). Playback always uses the original item ids.
import { h, icon, itemData, itemHref } from './dom.js';
import { landscapeOf, ART_TYPES } from './prefs.js';
import { entryKey, entryLabel, seriesCount, isSeason, isStandalone, isGroup, chooseDefault, hostEntry, loadTarget, queueFrom, episodeNumber, runtime, progressPercent, CATEGORY, TICKS } from './seasons.js';

const PAGE = 50;     // cards loaded when a season opens and by each scroll to the end
const REQUEST = 200; // the server's page limit: the most one request asks for
const MAX_QUEUE = 300; // the most entries queued when playing from a card
const dash = (id) => (id || '').replace(/-/g, '').toLowerCase();
let instances = 0;

const imageUrl = (item, height, land = null) => {
  if (land) { return ApiClient.getImageUrl(land.id, { type: land.type, maxHeight: height, tag: land.tag, quality: 85 }); }
  if (item?.ImageTags?.Primary) { return ApiClient.getImageUrl(item.Id, { type: 'Primary', maxHeight: height, tag: item.ImageTags.Primary, quality: 85 }); }
  if (item?.ParentThumbImageTag && item.ParentThumbItemId) { return ApiClient.getImageUrl(item.ParentThumbItemId, { type: 'Thumb', maxHeight: height, tag: item.ParentThumbImageTag, quality: 85 }); }
  if (item?.SeriesPrimaryImageTag && item.SeriesId) { return ApiClient.getImageUrl(item.SeriesId, { type: 'Primary', maxHeight: height, tag: item.SeriesPrimaryImageTag, quality: 85 }); }
  return null;
};

// ctx: { onReady() (called once, when the first entry's cards are on screen), franchiseId, viewId, sections, next (Timeline/Next entry or null), saved ({key,left}|null), load(path, params) -> Promise, play(ids, ticks), isLive() -> bool, onSelect(key), onScroll(left), onError(text), openItem(id) }
export function createEpisodeBrowser(ctx) {
  const entries = ctx.sections.filter((s) => isSeason(s) || isStandalone(s) || isGroup(s));
  if (!entries.some(isSeason)) { return null; } // movies (and groups) only: the page shows its shelves instead
  const multi = seriesCount(ctx.sections) > 1;
  const bySeries = ctx.mode === 'grouped';  // By series: a series selector first, then the seasons of that series only
  const known = (l) => (l === 'list' || l === 'grid' ? l : 'grid'); // Carousel was removed (D-059): a stored "carousel" reads as Grid
  let layout = known(ctx.layout);
  const vertical = () => true; // list and grid grow down the page (its own scroll)
  const seriesId = (s) => (isSeason(s) ? 'n' + dash(s.NodeId) : entryKey(s));
  const seriesList = [];
  if (bySeries) {
    for (const s of entries) {
      let g = seriesList.find((x) => x.id === seriesId(s));
      if (!g) { g = { id: seriesId(s), entries: [], label: isSeason(s) ? (s.Item?.SeriesName || s.Name || s.Item?.Name || 'Series') : entryLabel(s, false) }; seriesList.push(g); }
      g.entries.push(s);
    }
  }
  let shownSeries = null;
  const uid = `foBrowser${++instances}`;
  let nextEntry = ctx.next || null;
  const nextId = () => (nextEntry?.Item ? dash(nextEntry.Item.Id) : null);
  const byKey = new Map(entries.map((s) => [entryKey(s), s]));
  const cache = new Map(); // key -> { items, total, pending, fresh }
  let readied = false, current = null, generation = 0, observer = null, lazy = null, destroyed = false, refreshing = false;
  const hostKey = () => { const hit = hostEntry(entries, nextEntry); return hit ? entryKey(hit) : null; };

  const select = h('select', { class: 'emby-select-withcolor foSeasonSelect', 'aria-label': bySeries ? 'Season of the series' : 'Season', onchange: (e) => choose(e.target.value) });
  const chips = h('div', { class: 'foChips', role: 'tablist', 'aria-label': bySeries ? 'Seasons of the series' : 'Seasons and entries' });
  const controls = h('div', { class: 'foSeasonControls' }, chips, select);
  const seriesSelect = bySeries ? h('select', { class: 'emby-select-withcolor foSeriesSelect', 'aria-label': 'Series', onchange: (e) => { const g = seriesList.find((x) => x.id === e.target.value); const k = g && chooseDefault(g.entries, nextEntry, null); if (k) { choose(k); } } },
    seriesList.map((g) => h('option', { value: g.id }, g.label))) : null;
  if (seriesSelect) { seriesSelect.hidden = seriesList.length < 2; }
  // The season controls list the entries of the shown series (all entries in Seasons mode). More than 14 entries: a select instead of chips.
  function fillSeasons(list) {
    select.replaceChildren(...list.map((s) => h('option', { value: entryKey(s) }, entryLabel(s, multi && !bySeries))));
    chips.hidden = list.length > 14;   // many entries: the select only (no chips are built)
    chips.replaceChildren(...(chips.hidden ? [] : list.map((s, n) => chip(s, n))));
    controls.hidden = bySeries && list.length < 2;
    panel.removeAttribute('aria-labelledby');
    panel.setAttribute('role', chips.hidden || controls.hidden ? 'group' : 'tabpanel');
  }
  function chip(s, n) {
    return h('button', { type: 'button', role: 'tab', id: `${uid}-tab${n}`, 'aria-controls': `${uid}-panel`, class: 'foChip' + (isSeason(s) ? '' : ' foChipItem'), 'data-key': entryKey(s), 'aria-selected': 'false', tabindex: '-1',
      onclick: () => choose(entryKey(s)), onkeydown: chipKeys }, isSeason(s) ? null : icon(isGroup(s) ? 'folder' : 'movie'), entryLabel(s, multi && !bySeries));
  }
  function chipKeys(e) {
    const all = [...chips.children]; const i = all.indexOf(e.currentTarget);
    const to = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: all.length - 1 }[e.key];
    if (to === undefined) { return; }
    e.preventDefault(); const t = all[(to + all.length) % all.length]; t.focus(); choose(t.dataset.key);
  }

  // The list holds only cards (and the invisible sentinel); loading, empty and error notices live beside it, so assistive technology never meets a "list" of notices.
  const row = h('div', { class: 'foEpRow', role: 'list', tabindex: '-1', 'aria-label': 'Episodes', onkeydown: rowKeys });
  const note = h('div', { class: 'foRowNote foHint', 'aria-live': 'polite' });
  const foot = h('div', { class: 'foBrowserFoot foHint', 'aria-live': 'polite' });
  const panel = h('div', { class: 'foRowWrap', id: `${uid}-panel`, role: 'tabpanel', 'aria-label': 'Episodes of the selected season' }, row, note);
  const root = h('section', { class: 'foBrowser' + (layout === 'list' ? ' foLayout-list' : layout === 'grid' ? ' foLayout-grid' : ''), 'aria-label': 'Episodes' },
    h('div', { class: 'foBrowserHead' }, seriesSelect, controls, h('div', { class: 'foBrowserTools' }, ctx.layoutControl || null)), panel, foot);
  row.classList.toggle('foEpList', layout === 'list');
  row.classList.toggle('foEpGrid', layout === 'grid');
  if (!bySeries) { fillSeasons(entries); }

  const reduce = () => window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
  row.addEventListener('scroll', () => ctx.onScroll?.(row.scrollLeft), { passive: true });
  function rowKeys(e) {
    const links = [...row.querySelectorAll('.foEpLink')]; const i = links.indexOf(document.activeElement);
    const across = layout === 'grid' ? Math.max(1, links.filter((l) => l.offsetTop === links[0].offsetTop).length) : 1; // a grid's row width, for Up and Down
    const to = { ArrowRight: i + 1, ArrowLeft: i - 1, ...(vertical() ? { ArrowDown: i + across, ArrowUp: i - across } : {}), Home: 0, End: links.length - 1 }[e.key];
    if (to === undefined || i < 0) { return; }
    e.preventDefault(); links[Math.max(0, Math.min(links.length - 1, to))]?.focus();
  }
  const say = (text, alert) => { note.replaceChildren(...(text ? [typeof text === 'string' ? document.createTextNode(text) : text] : [])); note.setAttribute('role', alert ? 'alert' : 'status'); note.hidden = !text; };

  // ---- data: bounded requests, cached per entry
  async function fetchPage(section, start, limit) {
    const params = { startIndex: start, limit, ...(section.SeasonNumber != null ? { season: section.SeasonNumber } : {}) };
    const page = await ctx.load(`Franchises/${ctx.franchiseId}/Views/${ctx.viewId}/Sections/${section.NodeId}/Items`, params);
    return { items: page.Items || [], total: page.TotalRecordCount ?? (page.Items || []).length };
  }
  // One request per entry at a time: asking again while one is in flight (rapid A -> B -> A, or the sentinel firing twice) joins that request instead of being told
  // "nothing more", which would have painted a half-loaded season as empty. `atLeast` sizes the request (up to the server's limit) when a far card is wanted.
  function more(key, atLeast = 0) {
    const c = cache.get(key); const section = byKey.get(key);
    if (!c || c.items.length >= c.total) { return Promise.resolve(false); }
    if (c.pending) { return c.pending; }
    c.pending = (async () => {
      try {
        if (isStandalone(section) && !c.fresh) { // a standalone entry is its own item, already in the sections fetched for the page
          if (section.Item) { c.items.push(section.Item); }
          c.total = c.items.length;
          return c.items.length > 0;
        }
        const page = await fetchPage(section, c.items.length, Math.min(REQUEST, Math.max(PAGE, atLeast - c.items.length)));
        if (destroyed || !ctx.isLive()) { return false; }
        c.items.push(...page.items); c.total = page.items.length ? page.total : c.items.length; // a short page ends the list
        return page.items.length > 0;
      } finally { c.pending = null; }
    })();
    return c.pending;
  }

  // ---- rendering
  function cardOf(item, index, key) {
    const pct = progressPercent(item);
    const num = episodeNumber(item);
    const mins = runtime(item);
    const kind = item.Type === 'Episode' ? null : (CATEGORY[byKey.get(key)?.Category] || (item.Type === 'Movie' ? 'Movie' : item.Type));
    const uniform = ART_TYPES.has(item.Type); // the uniform 16:9 look (D-059): every card is 16:9, the poster only where there is no landscape image
    const land = uniform ? landscapeOf(item) : null;
    const src = imageUrl(item, item.Type === 'Episode' ? 260 : land ? 300 : 400, land);
    const name = item.Name || 'Untitled';
    const origin = item.SeriesName && (multi || item.Type !== 'Episode') ? item.SeriesName : null;
    const resume = pct !== null;
    const spoken = [num, name, kind, mins ? `${mins} minutes` : null, item.UserData?.Played ? 'watched' : null, resume ? `${pct}% watched` : null].filter(Boolean).join(', ');
    const posterCard = !uniform && (item.Type === 'Movie' || item.Type === 'Series' || item.Type === 'BoxSet');
    const thumb = h('div', { class: 'foEpImage' + (posterCard || (uniform && !land) ? ' foPosterFit' : '') }, // a film's poster is shown whole (2:3 in the 16:9 frame)
      src ? h('img', { 'data-src': src, alt: '', decoding: 'async', onerror: (e) => e.target.replaceWith(icon(item.Type === 'Movie' ? 'movie' : 'videocam', 'foEpIcon')) }) : icon(item.Type === 'Movie' ? 'movie' : 'videocam', 'foEpIcon'),
      item.UserData?.Played ? h('span', { class: 'foBadge foPlayed', title: 'Watched' }, icon('check'), h('span', { class: 'foSr' }, 'Watched')) : null,
      kind ? h('span', { class: 'foTag' }, kind) : null,
      pct !== null ? h('div', { class: 'foProgress', title: `${pct}% watched` }, h('div', { style: `width:${pct}%` })) : null);
    const isNext = nextId() && dash(item.Id) === nextId();
    return h('div', { class: 'foEp' + (isNext ? ' foNextUp' : '') + (posterCard ? ' foEpPoster' : ''), role: 'listitem', ...itemData(item) }, // data-id and the rest of what Jellyfin's item menu reads
      h('a', { class: 'foEpLink', href: itemHref(item), 'aria-label': spoken }, thumb,
        h('div', { class: 'foEpText' },
          h('div', { class: 'foEpNum' }, num || (kind || ''), isNext ? h('span', { class: 'foNextTag' }, ' · Next up') : null),
          h('div', { class: 'foEpTitle', title: name }, name),
          h('div', { class: 'foEpMeta' }, [mins ? `${mins} min` : null, origin].filter(Boolean).join(' · ')))),
      h('button', { type: 'button', class: 'foEpPlay emby-button', 'aria-label': `${resume ? 'Resume' : 'Play'} ${[num, name].filter(Boolean).join(' ')}`, title: resume ? 'Resume' : 'Play',
        onclick: () => playFrom(key, index) }, icon('play_arrow')));
  }

  function paint(key) {
    const c = cache.get(key);
    const have = row.querySelectorAll('.foEp').length;
    row.querySelector('.foEpSentinel')?.remove();
    const added = c.items.slice(have).map((item, n) => cardOf(item, have + n, key));
    row.append(...added);
    row.hidden = !c.items.length;
    // Thumbnails load only when their card is within a screen of the row's visible part (and once): a 50-card page costs a handful of image requests, not fifty.
    lazy ??= new IntersectionObserver((hits) => { for (const x of hits) { if (x.isIntersecting) { const img = x.target; img.src = img.dataset.src; lazy.unobserve(img); } } }, { root: vertical() ? null : row, rootMargin: vertical() ? '480px 0px 480px 0px' : '0px 480px 0px 480px' });
    for (const img of row.querySelectorAll('img[data-src]:not([src])')) { lazy.observe(img); }
    say(c.items.length ? '' : 'Nothing in this entry is available to you.');
    if (c.items.length < c.total) {
      const s = h('div', { class: 'foEpSentinel', role: 'listitem', 'aria-hidden': 'true' });
      row.append(s);
      observer?.disconnect();
      observer = new IntersectionObserver((hits) => { if (hits.some((x) => x.isIntersecting) && key === current) { fill(key); } }, { root: vertical() ? null : row, rootMargin: vertical() ? '600px 0px 600px 0px' : '0px 600px 0px 600px' });
      observer.observe(s);
    } else { observer?.disconnect(); }
    const shown = c.items.length;
    foot.textContent = c.total ? `${shown < c.total ? `${shown} of ${c.total}` : c.total} ${byKey.get(key)?.Kind === 'Item' ? 'entry' : c.total === 1 ? 'entry' : 'entries'}` : '';
  }
  async function fill(key) {
    const g = generation;
    try { if (await more(key) && g === generation && key === current) { paint(key); } } catch { if (g === generation) { foot.textContent = 'Could not load more. Scroll back to try again.'; } }
  }

  // Loads (in requests of at most REQUEST) until `count` entries are held, or the entry has no more.
  async function loadThrough(key, count, g) {
    const c = cache.get(key);
    while (c.items.length < Math.min(count, c.total)) { if (!(await more(key, count)) || g !== generation || destroyed) { return false; } }
    return true;
  }

  async function show(key, restoreLeft) {
    const g = ++generation;
    current = key;
    observer?.disconnect();
    lazy?.disconnect(); lazy = null; // the old season's cards are gone; their pending thumbnails are dropped
    if (bySeries) {
      const g = seriesList.find((x) => x.entries.some((s) => entryKey(s) === key));
      if (g && g.id !== shownSeries) { shownSeries = g.id; fillSeasons(g.entries); }
      if (g) { seriesSelect.value = g.id; }
    }
    for (const o of select.options) { o.selected = o.value === key; }
    chips?.querySelectorAll('.foChip').forEach((b) => { const on = b.dataset.key === key; b.setAttribute('aria-selected', String(on)); b.tabIndex = on ? 0 : -1; b.classList.toggle('foOn', on); if (on && !controls.hidden) { panel.setAttribute('aria-labelledby', b.id); } });
    chips?.querySelector('.foChip.foOn')?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
    row.replaceChildren(); row.hidden = true; say('Loading…');
    row.scrollLeft = 0;
    if (!cache.has(key)) { cache.set(key, { items: [], total: Infinity, pending: null, fresh: false }); }
    try {
      const c = cache.get(key);
      if (!c.items.length) { await more(key); if (!(c.total >= 0) || c.total === Infinity) { c.total = c.items.length; } }
      if (g !== generation || destroyed || !ctx.isLive()) { return; }
      paint(key);
      // Next Up of this entry: the server says where it sits in the list, so exactly the pages that reach it are loaded (requests of up to 200, no fixed ceiling and never
      // the whole franchise). Without a position (an older server) pages are tried one at a time, a bounded number of them.
      const holdsNext = !restoreLeft && nextId() && hostKey() === key;
      let target = holdsNext ? row.querySelector(`.foEp[data-id="${nextEntry.Item.Id}"]`) : null;
      if (holdsNext && !target && c.items.length < c.total) {
        const index = Number.isInteger(nextEntry.SectionIndex) ? nextEntry.SectionIndex : null;
        if (index !== null) { await loadThrough(key, loadTarget(index, PAGE), g); } else { for (let guard = 0; guard < 12 && c.items.length < c.total && !c.items.some((i) => dash(i.Id) === nextId()); guard++) { if (!(await more(key)) || g !== generation) { break; } } }
        if (g !== generation || destroyed) { return; }
        paint(key);
        target = row.querySelector(`.foEp[data-id="${nextEntry.Item.Id}"]`);
      }
      // Returning to a position beyond what is loaded: load the pages that make it reachable, then scroll.
      for (let guard = 0; restoreLeft && row.scrollWidth < restoreLeft + row.clientWidth && c.items.length < c.total && guard < 40; guard++) { if (!(await more(key, c.items.length + REQUEST)) || g !== generation) { break; } paint(key); }
      // The list layout returns to the page's own vertical position: enough pages are loaded for it to be reachable (the page applies it afterwards).
      const scroller = ctx.scroller?.();
      for (let guard = 0; vertical() && !readied && ctx.wantTop && scroller && scroller.scrollHeight < ctx.wantTop + scroller.clientHeight && c.items.length < c.total && guard < 40; guard++) { if (!(await more(key, c.items.length + REQUEST)) || g !== generation) { break; } paint(key); }
      if (g !== generation || destroyed) { return; }
      if (restoreLeft) { row.scrollLeft = restoreLeft; } else if (target) { row.scrollLeft = Math.max(0, target.offsetLeft - row.clientWidth / 2 + target.clientWidth / 2 - row.offsetLeft); }
      if (!readied) { readied = true; ctx.onReady?.(); }
    } catch (e) {
      if (g !== generation) { return; }
      if (!readied) { readied = true; ctx.onReady?.(); }
      cache.delete(key);
      row.replaceChildren(); row.hidden = true;
      say(h('span', {}, 'Could not load this season. ', h('button', { type: 'button', class: 'emby-button foLink', onclick: () => show(key) }, 'Try again')), true);
    }
  }
  function choose(key) {
    if (!byKey.has(key) || key === current) { return; }
    ctx.onSelect?.(key);
    show(key);
  }

  // Re-reads what is on screen (watched marks, resume progress, the Next Up card) after the user may have watched elsewhere (another tab, the mobile app).
  // The selection and the scroll position stay; entries that are not on screen are forgotten and read again when selected.
  async function refresh(next) {
    if (destroyed || refreshing || !current) { return; }
    refreshing = true;
    try {
      if (next !== undefined) { nextEntry = next || null; }
      const key = current; const g = generation;
      for (const k of [...cache.keys()]) { if (k !== key) { cache.delete(k); } }
      const c = cache.get(key);
      if (!c) { return; }
      await c.pending?.catch(() => {});
      const want = c.items.length; const section = byKey.get(key);
      const fresh = []; let total = c.total;
      while (fresh.length < want) {
        const page = await fetchPage(section, fresh.length, Math.min(REQUEST, want - fresh.length));
        if (!page.items.length) { break; }
        fresh.push(...page.items); total = page.total;
      }
      if (g !== generation || destroyed || !ctx.isLive() || !fresh.length) { return; }
      c.items = fresh; c.total = Math.max(total, fresh.length); c.fresh = true;
      const left = row.scrollLeft; const focused = document.activeElement?.closest?.('.foEp')?.dataset.id;
      lazy?.disconnect(); lazy = null;
      row.replaceChildren(); paint(key);
      row.scrollLeft = left;
      if (focused) { row.querySelector(`.foEp[data-id="${focused}"] .foEpLink`)?.focus({ preventScroll: true }); }
    } catch { /* keep what is shown; the next return tries again */ } finally { refreshing = false; }
  }

  // ---- playback from a card: that entry and the ones after it in its section (at most MAX_QUEUE of them), original ids only, in the section's own order
  async function playFrom(key, index) {
    const c = cache.get(key);
    if (!c) { return; }
    try { await loadThrough(key, Math.min(c.total, index + MAX_QUEUE), generation); } catch { /* play what is loaded */ }
    const queue = queueFrom(c.items, index, MAX_QUEUE);
    if (!queue.length) { ctx.onError?.('Nothing here can be played.'); return; }
    const first = queue[0]; const p = progressPercent(first);
    ctx.play(queue.map((i) => i.Id), p !== null ? first.UserData.PlaybackPositionTicks : 0);
  }

  // List or grid, without a request: the cards that are there stay (same items, same order, same ids); only their arrangement and the observers change.
  function firstVisibleId() {
    const cards = [...row.querySelectorAll('.foEp')];
    const box = row.getBoundingClientRect(); const top = ctx.scroller?.()?.getBoundingClientRect().top ?? 0;
    const hit = cards.find((el) => { const r = el.getBoundingClientRect(); return vertical() ? r.bottom > top + 1 : r.right > box.left + 1; });
    return hit?.dataset.id || null;
  }
  // The first card the user can see stays where it is on the screen (the page is moved by exactly the distance it moved), so switching at the top of the page moves nothing.
  function setLayout(next) {
    next = known(next);
    if (destroyed || next === layout) { return; }
    const card = (id) => (id ? [...row.querySelectorAll('.foEp')].find((x) => x.dataset.id === id) : null);
    const anchor = firstVisibleId();
    const before = card(anchor)?.getBoundingClientRect().top;
    layout = next;
    root.classList.toggle('foLayout-list', layout === 'list');
    root.classList.toggle('foLayout-grid', layout === 'grid');
    row.classList.toggle('foEpList', layout === 'list');
    row.classList.toggle('foEpGrid', layout === 'grid');
    observer?.disconnect(); lazy?.disconnect(); lazy = null;
    const c = current ? cache.get(current) : null;
    if (!c || !c.items.length) { return; } // still loading (or nothing there): show() paints in the new layout when the cards arrive
    paint(current);
    const el = card(anchor);
    if (vertical()) { row.scrollLeft = 0; } else if (el) { row.scrollLeft = Math.max(0, el.offsetLeft - row.offsetLeft); }
    const scroller = ctx.scroller?.();
    if (el && scroller && before !== undefined) { scroller.scrollTop += el.getBoundingClientRect().top - before; }
  }

  const start = chooseDefault(entries, nextEntry, ctx.saved?.key);
  show(start, ctx.saved && ctx.saved.key === start ? ctx.saved.left : 0);
  return {
    el: root,
    key: () => current,
    setLayout,
    layout: () => layout,
    left: () => row.scrollLeft,
    refresh,
    // The Next Up entry's section is opened and its card focused (the hero's "Next up" button). An entry this browser does not list opens its own page.
    async jumpToNext() {
      if (!nextEntry?.Item) { return; }
      const hit = hostEntry(entries, nextEntry);
      if (!hit) { ctx.openItem?.(nextEntry.Item.Id); return; }
      if (entryKey(hit) !== current) { choose(entryKey(hit)); await new Promise((r) => setTimeout(r, 50)); }
      root.scrollIntoView({ block: 'nearest', behavior: reduce() ? 'auto' : 'smooth' });
      for (let i = 0; i < 40 && !row.querySelector('.foNextUp'); i++) { await new Promise((r) => setTimeout(r, 100)); }
      row.querySelector('.foNextUp .foEpLink')?.focus({ preventScroll: false });
    },
    destroy() { destroyed = true; generation++; observer?.disconnect(); observer = null; lazy?.disconnect(); lazy = null; },
  };
}
export { TICKS };
