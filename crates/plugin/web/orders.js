// The visual viewing-order editor (Phase 9.2), drawn into the administration workspace's "Viewing orders" tab.
// Everything is a draft until Save: each change is one step of a list of operations (draft.js) that the SERVER checks and applies in memory (Draft/Preview), and Save
// sends the same list in one atomic request with the franchise's ETag. This module draws what the server returns and asks the server before anything is accepted; it
// holds no ordering rules of its own. Drag and drop (dnd.js), buttons and keys all produce the same operations.
import { h, plural, trapTab, icon as glyph } from './dom.js';
import { createDraft, uuid, flatten, findNode, parentOf, indexOf, sectionOverride, entryOverrides, sourceOf, sourceItemOf, overrideOp, moveOps, removalEffects, dissolveOps, isRanged, rangeLabel, inRange, splitOps, splitProblem, seriesToSeasonsOps } from './draft.js';
import { createPicker, fetchSeasons, same } from './picker.js';
import { openAnchorDialog } from './anchors.js';
import { enableDrag } from './dnd.js';

const ADMIN = 'Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Admin/Franchises/';
const FIELDS = 'PremiereDate,ProductionYear,ParentIndexNumber,IndexNumber,SeriesName';
const CATEGORIES = ['Movie', 'Special', 'Ova', 'Short', 'Featurette', 'Other'];
const KINDS = ['Category', 'Arc', 'Era', 'VirtualSeason'];
const SHOWN = 100;
const dash = (id) => (id || '').replace(/-/g, '').toLowerCase();
// replaceChildren writes the text "null" for a null child: conditional children are dropped here.
const fill = (el, ...kids) => el.replaceChildren(...kids.flat().filter((k) => k !== null && k !== undefined && k !== false));
const icon = (name) => glyph(name, 'foWsIcon');

// What a row says about its entry. Pure: tested in tests/web/orders.test.mjs.
export function describeNode(doc, view, node, names) {
  const src = node.SourceId ? sourceOf(doc, node.SourceId) : null;
  const item = src?.ItemId ? names[dash(src.ItemId)] : null;
  const name = item?.Name || src?.Reference?.Title || (node.type === 'group' ? node.Name : '(not in the library)');
  const year = item?.ProductionYear ? String(item.ProductionYear) : item?.PremiereDate ? item.PremiereDate.slice(0, 4) : '';
  const chips = [];
  const section = view.SectionOverrides.filter((o) => o.Key.NodeId === node.Id);
  const hidden = section.some((o) => o.Hidden && (o.Key.SeasonNumber ?? null) === null);
  if (hidden) { chips.push({ text: 'Hidden', tone: 'warn' }); }
  const hiddenSeasons = section.filter((o) => o.Hidden && o.Key.SeasonNumber !== null && o.Key.SeasonNumber !== undefined).length;
  if (hiddenSeasons) { chips.push({ text: `${plural(hiddenSeasons, 'season')} hidden`, tone: 'warn' }); }
  const custom = section.filter((o) => o.DisplayName || o.DisplayNumber !== null && o.DisplayNumber !== undefined || o.Position !== null && o.Position !== undefined).length;
  if (custom) { chips.push({ text: 'Custom name, number or position', tone: 'manual' }); }
  const dates = entryOverrides(view, node.Id);
  const corrections = dates.filter((o) => o.Date).length;
  if (corrections) { chips.push({ text: plural(corrections, 'date correction'), tone: 'manual' }); }
  const hiddenEps = dates.filter((o) => o.Hidden).length;
  if (hiddenEps) { chips.push({ text: plural(hiddenEps, 'episode') + ' hidden', tone: 'warn' }); }
  let title = name; let sub = '';
  if (node.type === 'series') { sub = ['Series, all seasons', year].filter(Boolean).join(' · '); }
  else if (node.type === 'season') {
    const o = sectionOverride(view, node.Id, null); title = name; sub = [`Season ${node.SeasonNumber}`, rangeLabel(node), o?.DisplayName, year].filter(Boolean).join(' · ');
    if (isRanged(node)) { chips.push({ text: 'Part of the season', tone: 'manual' }); }
  }
  else if (node.type === 'item') {
    sub = [node.Category, item?.Type === 'Episode' ? `S${item.ParentIndexNumber ?? '?'}E${item.IndexNumber ?? '?'}${item.SeriesName ? ' · ' + item.SeriesName : ''}` : '', year].filter(Boolean).join(' · ');
    if (node.Anchor) {
      const host = sourceOf(doc, node.Anchor.SourceId);
      const hostName = (host?.ItemId && names[dash(host.ItemId)]?.Name) || host?.Reference?.Title || 'a series';
      chips.push({ text: `${node.Anchor.Placement} S${node.Anchor.Season}E${node.Anchor.Episode} of ${hostName}`, tone: 'anchor' });
    } else { chips.push({ text: 'Own place', tone: 'auto' }); }
  } else if (node.type === 'group') { title = node.Name; sub = `${node.Kind} · ${plural(node.Children.length, 'entry', 'entries')}`; }
  if (node.type !== 'item' && node.type !== 'group' && !custom && !hiddenSeasons && !hidden && !isRanged(node)) { chips.push({ text: 'Automatic', tone: 'auto' }); }
  if (src && src.Status !== 'Resolved') { chips.push({ text: src.Status === 'Missing' ? 'Missing from library' : 'Needs approval', tone: 'bad' }); }
  return { title, sub, chips, hidden, itemId: src?.ItemId || null, kind: node.type };
}

// The operation a details dialog sends for a date correction or an episode's visibility, or null when the user changed neither. An existing override of the same
// episode keeps what was not touched: typing a date never un-hides an episode, clicking "hide episode" never erases a date correction (L5). Pure.
export function entryOverrideOp(view, node, form) {
  const item = node.type === 'item';
  const season = item ? null : form.season; const episode = item ? null : form.episode;
  if (!item && (season === null || season === undefined || episode === null || episode === undefined)) { return null; }
  const existing = entryOverrides(view, node.Id).find((o) => (o.Key.Season ?? null) === season && (o.Key.Episode ?? null) === episode) || null;
  const dateGiven = !!form.date;
  const hideGiven = !item && !!form.hideTouched;
  if (!dateGiven && !hideGiven) { return null; }
  return { Op: 'setEntryOverride', ViewId: view.Id, NodeId: node.Id, Season: season, Episode: episode,
    Date: dateGiven ? `${form.date}T00:00:00.000Z` : existing?.Date ?? null,   // a date-only value is a calendar day: it is never converted through the local time zone
    Hidden: hideGiven ? !!form.hidden : !!existing?.Hidden };
}

// Whether a drop is allowed, and if not, why. Pure.
export function dropVerdict(view, ids, parentId, index) {
  const nodes = ids.map((id) => findNode(view, id)).filter(Boolean);
  if (!nodes.length) { return { ok: false, reason: 'Nothing to move.' }; }
  if (parentId) {
    const group = findNode(view, parentId);
    if (!group || group.type !== 'group') { return { ok: false, reason: 'That is not a group.' }; }
    if (nodes.some((n) => n.type === 'group')) { return { ok: false, reason: 'Groups cannot be placed inside groups.' }; }
    if (nodes.some((n) => n.type !== 'item')) { return { ok: false, reason: 'Only single items (movies, specials, OVAs, shorts) can go inside a group. Series and seasons stay at the top level.' }; }
    if (nodes.some((n) => n.Anchor)) { return { ok: false, reason: 'An item placed between episodes only takes that place at the top level of the order. Remove its placement first, or keep it outside the group.' }; }
  }
  return { ok: true, index };
}

export function createOrdersEditor({ franchiseId, detail, names: seedNames, confirm, say, notify, onSaved, explain }) {
  const names = { ...seedNames };
  const call = (method, path, body, etag) => ApiClient.ajax({ type: method, url: ApiClient.getUrl(path), dataType: 'json', contentType: 'application/json', headers: etag ? { 'If-Match': etag } : undefined, data: body === undefined ? undefined : JSON.stringify(body) });
  const draft = createDraft({
    preview: (b) => call('POST', `${ADMIN}${franchiseId}/Draft/Preview`, b),
    save: (b, etag) => call('POST', `${ADMIN}${franchiseId}/Draft`, b, etag)
  }, detail, { onChange: () => changed(), onError: (e) => { problem = 'The server could not check the draft. Your changes are kept; try again.'; paintBar(); } });

  let viewId = detail.Views[0]?.Id;
  let selected = new Set();
  let shown = SHOWN;
  let problem = null;          // a message from the last refused change or failed check
  let banner = null;           // conflict and stale notices: { kind, text, actions, list }
  let inflight = 0; // changes, saves and undo or redo that have been asked for and are not finished
  const isBusy = () => inflight > 0;
  let timeline = { open: false, order: null, items: [], total: 0, loading: false, error: null };
  const rows = new Map();      // entry ID -> { sig, el }: rows that did not change are reused, not rebuilt
  let destroyed = false;

  const doc = () => draft.doc;
  const view = () => doc().Views.find((v) => v.Id === viewId) || doc().Views[0];
  const nameOf = (itemId) => names[dash(itemId)]?.Name || '';

  // ---- names and artwork of the entries (the library's own data, as the administrator sees it)
  let fetching = false;
  const ensureNames = async () => {
    if (fetching) { return; }
    const missing = [...new Set(doc().Sources.map((s) => s.ItemId).filter((id) => id && !names[dash(id)]))];
    if (!missing.length) { return; }
    fetching = true;
    try {
      for (let i = 0; i < missing.length; i += 50) {
        const r = await ApiClient.getItems(ApiClient.getCurrentUserId(), { Ids: missing.slice(i, i + 50).join(','), Fields: FIELDS });
        for (const it of r.Items) { names[dash(it.Id)] = it; }
      }
    } catch { /* names stay as the stored titles */ } finally { fetching = false; }
    paintList();
  };
  const thumb = (itemId, title) => {
    const box = h('div', { class: 'foWsThumb foSeqThumb' });
    const letter = () => h('span', { 'aria-hidden': 'true' }, (title || '?')[0]);
    if (!itemId) { box.append(letter()); return box; }
    box.append(h('img', { alt: '', loading: 'lazy', width: 40, height: 60, src: ApiClient.getUrl(`Items/${itemId}/Images/Primary`, { maxWidth: 96 }), onerror: (e) => e.target.replaceWith(letter()) }));
    return box;
  };

  // ---- the page
  const live = h('div', { class: 'foWsSr', role: 'status', 'aria-live': 'polite' });
  const announce = (t) => { live.textContent = ''; setTimeout(() => { live.textContent = t; }, 30); say?.(t); };
  const root = h('section', { class: 'foOrders', 'aria-label': 'Viewing orders' });
  const toolbar = h('div', { class: 'foSeqBar' });
  const bulk = h('div', { class: 'foSeqBulk', role: 'toolbar', 'aria-label': 'Selected entries' });
  const bannerBox = h('div', {});
  const list = h('ul', { class: 'foSeqList', 'data-list': '', 'aria-label': 'Entries in this viewing order' });
  const moreBtn = h('button', { type: 'button', class: 'emby-button raised foSeqMore', onclick: () => { shown += SHOWN; paintList(); } }, 'Show more entries');
  const empty = h('p', { class: 'foSeqEmpty' }, 'This viewing order has no entries yet. Use Add to this order to search the library and add series, seasons, movies or specials.');
  const problems = h('div', { class: 'foSeqProblems' });
  const bar = h('div', { class: 'foWsSavebar foOrdersBar', role: 'region', 'aria-label': 'Unsaved viewing-order changes' });
  const pickerHost = h('div', { class: 'foSeqPickerHost' });
  const previewHost = h('details', { class: 'foSeqPreview' });
  let target = '';             // where single items are added: '' = top level, or a group's ID
  const targetSel = h('select', { class: 'foInput', 'aria-label': 'Add single items to', onchange: (e) => { target = e.target.value; } });

  const picker = createPicker({
    seriesOptions: () => doc().Sources.filter((s) => s.Reference?.Kind === 'Series' && s.ItemId).map((s) => ({ id: s.ItemId, name: nameOf(s.ItemId) || s.Reference.Title || 'Series' })),
    status: (i) => {
      const v = view(); const nodes = v ? flatten(v) : [];
      const itemOf = (n) => doc().Sources.find((s) => s.SourceId === n.SourceId)?.ItemId;
      if (i.Type === 'Series') { const seasons = [...new Set(nodes.filter((n) => n.type === 'season' && same(itemOf(n), i.Id)).map((n) => n.SeasonNumber))]; const all = nodes.some((n) => n.type === 'series' && same(itemOf(n), i.Id)); return { series: all, added: all, note: all ? 'In this order' : seasons.length ? `Seasons ${seasons.join(', ')} in this order` : '' }; }
      if (i.Type === 'Season') {
        const parts = nodes.filter((n) => n.type === 'season' && same(itemOf(n), i.SeriesId) && n.SeasonNumber === i.IndexNumber);
        const a = parts.some((n) => !isRanged(n)) || nodes.some((n) => n.type === 'series' && same(itemOf(n), i.SeriesId));
        return { added: a, note: a ? 'In this order' : parts.length ? `${parts.map(rangeLabel).join(', ')} in this order` : '' };
      }
      const a = nodes.some((n) => n.type === 'item' && same(itemOf(n), i.Id)); return { added: a, note: a ? 'In this order' : '' };
    },
    onAdd: (i, how) => add(i, how),
    onPlace: (i) => placeNew(i)
  });
  pickerHost.append(h('h3', {}, 'Add to this order'), h('div', { class: 'foPickTarget' }, h('label', {}, h('span', {}, 'Single items go to '), targetSel)), picker.el);

  // ---- running a change
  // One change = one step. The server decides; a refusal changes nothing and is explained next to the work.
  const act = async (label, ops, doneText) => {
    if (!ops.length) { return false; }
    inflight++; root.setAttribute('aria-busy', 'true');
    const r = await draft.push(label, ops).finally(() => { inflight--; if (!inflight) { root.removeAttribute('aria-busy'); } });
    problem = r.ok ? null : r.message;
    if (!r.ok) { announce(r.message); } else if (doneText) { announce(doneText); }
    paintBar();
    return r.ok;
  };

  const add = async (item, { as }) => {
    const v = view();
    if (as === 'season') { chooseSeason(item); return; }
    const body = { Op: 'addNode', ViewId: v.Id, NodeId: uuid(), ItemId: item.Type === 'Season' ? item.SeriesId : item.Id };
    if (as === 'series') { body.Type = 'series'; }
    else if (as === 'seasonItem') { if (item.IndexNumber === null || item.IndexNumber === undefined) { problem = 'An unnumbered season cannot be added: its place in the list changes when seasons change.'; paintBar(); announce(problem); return; } Object.assign(body, { Type: 'season', SeasonNumber: item.IndexNumber }); }
    else { Object.assign(body, { Type: 'item', Category: item.Type === 'Movie' ? 'Movie' : 'Special', ParentGroupId: target || null }); }
    names[dash(item.Id)] = item;
    const ok = await act(`Add ${item.Name}`, [body], `${item.Name} added.`);
    if (ok) { focusRow(body.NodeId); }
  };

  const chooseSeason = async (series) => {
    let seasons = [];
    try { seasons = (await fetchSeasons(series.Id)).filter((s) => s.IndexNumber !== null && s.IndexNumber !== undefined); } catch { problem = 'The seasons could not be loaded.'; paintBar(); return; }
    const sel = h('select', { class: 'foInput', 'aria-label': 'Season' }, seasons.map((s) => h('option', { value: s.IndexNumber }, `${s.IndexNumber === 0 ? 'Specials' : 'Season ' + s.IndexNumber}${s.ChildCount ? ` · ${s.ChildCount} episodes` : ''}${s.Name && !/^season \d+$|^specials$/i.test(s.Name) ? ` · ${s.Name}` : ''}`)));
    const [from, to] = rangeFields(null); const err = h('p', { class: 'foWarn', role: 'alert' });
    const d = dialog(`Add a season of ${series.Name}`, seasons.length ? [sel, h('h4', {}, 'Episodes (optional)'), h('div', { class: 'foFormRow' }, from.label, to.label),
      h('p', { class: 'foHint' }, 'Leave both empty for the whole season. Give a range, such as 1 to 12, to add part of the season, so a film or another series can sit between its parts.'), err]
      : [h('p', {}, 'This series has no numbered seasons.')], [['Add season', async () => {
      const range = readRange(from.input, to.input); if (range.problem) { err.textContent = range.problem; return; }
      d.close(); names[dash(series.Id)] = series;
      const label = rangeLabel(range) ? `${series.Name} season ${sel.value}, ${rangeLabel(range).toLowerCase()}` : `${series.Name} season ${sel.value}`;
      const id = uuid(); const ok = await act(`Add ${label}`, [{ Op: 'addNode', ViewId: view().Id, NodeId: id, Type: 'season', ItemId: series.Id, SeasonNumber: Number(sel.value), FirstEpisode: range.FirstEpisode, LastEpisode: range.LastEpisode }], `${label} added.`);
      if (ok) { focusRow(id); }
    }, seasons.length]]);
  };

  // A new item that is placed between episodes straight away: pick the place first, then add.
  const placeNew = (item) => {
    const hosts = hostSeries();
    names[dash(item.Id)] = item;
    openAnchorDialog({ title: `Place “${item.Name}” between episodes`, itemName: item.Name, series: hosts, current: null, opener: null, onApply: async (a) => {
      const id = uuid();
      const ok = await act(`Add ${item.Name} ${String(a.Placement || 'After').toLowerCase()} ${a.Season}x${a.Episode}`, [{ Op: 'addNode', ViewId: view().Id, NodeId: id, Type: 'item', ItemId: item.Id, Category: item.Type === 'Movie' ? 'Movie' : 'Special', AnchorSeriesItemId: a.SeriesItemId, AnchorSeason: a.Season, AnchorEpisode: a.Episode, AnchorPlacement: a.Placement }], `${item.Name} added and placed.`);
      if (ok) { focusRow(id); }
    } });
  };
  const hostSeries = () => {
    const ids = new Set(); const out = [];
    for (const s of doc().Sources) { if (s.Reference?.Kind === 'Series' && s.ItemId && !ids.has(dash(s.ItemId))) { ids.add(dash(s.ItemId)); out.push({ id: s.ItemId, name: nameOf(s.ItemId) || s.Reference.Title || 'Series' }); } }
    return out;
  };

  const editAnchor = (node) => {
    const a = node.Anchor; const host = a ? sourceOf(doc(), a.SourceId) : null;
    const valid = !!(a && host?.ItemId && host.Status === 'Resolved');
    const d = describeNode(doc(), view(), node, names);
    openAnchorDialog({ title: a ? 'Change where this item sits' : 'Place between episodes', itemName: d.title, series: hostSeries(), opener: root.querySelector(`[data-row="${node.Id}"] .foSeqActions button`),
      current: a ? { seriesItemId: host?.ItemId, season: a.Season, episode: a.Episode, placement: a.Placement, valid, text: `${a.Placement.toLowerCase()} S${a.Season}E${a.Episode}` } : null,
      onApply: (x) => act(`Place ${d.title}`, [{ Op: 'setAnchor', ViewId: view().Id, NodeId: node.Id, SeriesItemId: x.SeriesItemId, Season: x.Season, Episode: x.Episode, Placement: x.Placement }], `${d.title} placed ${x.Placement.toLowerCase()} season ${x.Season} episode ${x.Episode}.`),
      onRemove: () => act(`Remove placement of ${d.title}`, [{ Op: 'clearAnchor', ViewId: view().Id, NodeId: node.Id }], `Placement of ${d.title} removed. It keeps its own place.`) });
  };

  // ---- episode ranges of season entries
  // Two optional number fields for a range; empty means "from the start" / "to the end".
  function rangeFields(node) {
    const mk = (label, value) => { const input = h('input', { class: 'foInput', type: 'number', min: 0, step: 1, size: 6, value: value ?? '', 'aria-label': label, placeholder: label.startsWith('First') ? 'start' : 'end' }); return { input, label: h('label', { class: 'foField' }, h('span', {}, label), input) }; };
    return [mk('First episode', node?.FirstEpisode), mk('Last episode', node?.LastEpisode)];
  }
  function readRange(fromInput, toInput) {
    const read = (el) => (el.value.trim() === '' ? null : Number(el.value));
    const FirstEpisode = read(fromInput); const LastEpisode = read(toInput);
    if ([FirstEpisode, LastEpisode].some((v) => v !== null && (!Number.isInteger(v) || v < 0 || v > 99999))) { return { problem: 'Episode numbers are whole numbers from 0 to 99999.' }; }
    if (FirstEpisode !== null && LastEpisode !== null && FirstEpisode > LastEpisode) { return { problem: 'The first episode cannot come after the last.' }; }
    return { FirstEpisode, LastEpisode };
  }
  // Split a season entry in two after an episode: the first part stays where it is, the rest becomes a new entry right after it, ready to be moved
  // (for example, to put a film or another series between the two parts).
  const splitDialog = async (node) => {
    const v = view(); const d = describeNode(doc(), v, node, names); const seriesId = sourceItemOf(doc(), node);
    if (!seriesId) { problem = 'This series is not in the library right now, so its season cannot be split.'; paintBar(); announce(problem); return; }
    const holder = h('div', {}, h('p', { class: 'foHint' }, 'Loading episodes…')); const err = h('p', { class: 'foWarn', role: 'alert' });
    let pick = null; // a select of episodes, or a number field when they cannot be listed
    const x = dialog(`Split ${d.title} · Season ${node.SeasonNumber}${rangeLabel(node) ? ` · ${rangeLabel(node)}` : ''}`, [
      h('p', {}, 'The first part keeps this entry’s place and settings. The rest becomes a new entry right after it, which you can move anywhere in the order. Nothing in the library changes.'),
      holder, err], [['Split', () => {
      const after = pick && pick.value !== '' ? Number(pick.value) : NaN; const why = splitProblem(node, after);
      if (why) { err.textContent = why; return; }
      x.close();
      const id = uuid();
      act(`Split ${d.title} season ${node.SeasonNumber} after episode ${after}`, splitOps(v, node, after, id, seriesId), `Split after episode ${after}. The second part is the next entry.`).then((ok) => ok && focusRow(id));
    }]]);
    try {
      const season = (await fetchSeasons(seriesId)).find((s) => s.IndexNumber === node.SeasonNumber);
      const r = season ? await ApiClient.getItems(ApiClient.getCurrentUserId(), { ParentId: season.Id, IncludeItemTypes: 'Episode', SortBy: 'IndexNumber', SortOrder: 'Ascending', Limit: 1000, Fields: 'IndexNumber,IndexNumberEnd' }) : { Items: [] };
      // The last number of each file in this entry, except the entry's last file: splitting after it would leave nothing for the second part.
      const files = r.Items.filter((e) => e.IndexNumber !== null && e.IndexNumber !== undefined && inRange(node, e.IndexNumber));
      const options = files.slice(0, -1).map((e) => h('option', { value: e.IndexNumberEnd ?? e.IndexNumber }, `After E${e.IndexNumber}${e.IndexNumberEnd && e.IndexNumberEnd !== e.IndexNumber ? `–E${e.IndexNumberEnd}` : ''} · ${e.Name || ''}`));
      if (!options.length) { throw new Error('no episodes'); }
      pick = h('select', { class: 'foInput', 'aria-label': 'Split after episode' }, options);
      pick.value = String(files[Math.floor((files.length - 1) / 2)].IndexNumberEnd ?? files[Math.floor((files.length - 1) / 2)].IndexNumber);
      holder.replaceChildren(h('label', { class: 'foField' }, h('span', {}, 'Split after'), pick));
    } catch {
      pick = h('input', { class: 'foInput', type: 'number', min: 0, step: 1, size: 6, 'aria-label': 'Last episode of the first part' });
      holder.replaceChildren(h('p', { class: 'foHint' }, 'The episodes could not be listed. Enter the number of the last episode of the first part.'), h('label', { class: 'foField' }, h('span', {}, 'Split after episode'), pick));
    }
    pick.focus();
  };

  // A whole-series entry becomes one entry per season, so seasons can be split and interleaved one by one.
  const seasonsDialog = async (node) => {
    const v = view(); const d = describeNode(doc(), v, node, names); const seriesId = sourceItemOf(doc(), node);
    if (!seriesId) { problem = 'This series is not in the library right now, so it cannot be split into seasons.'; paintBar(); announce(problem); return; }
    let seasons;
    try { seasons = await fetchSeasons(seriesId); } catch { problem = 'The seasons could not be loaded.'; paintBar(); announce(problem); return; }
    // A season that already has a whole-season entry of its own in this order keeps it; a second one would be refused as a repeat.
    const own = new Set(flatten(v).filter((n) => n.type === 'season' && !isRanged(n) && same(sourceItemOf(doc(), n), seriesId)).map((n) => n.SeasonNumber));
    const numbered = seasons.filter((s) => s.IndexNumber !== null && s.IndexNumber !== undefined && !own.has(s.IndexNumber));
    const unnumbered = seasons.filter((s) => s.IndexNumber === null || s.IndexNumber === undefined).length;
    const whole = sectionOverride(v, node.Id, null);
    if (!numbered.length && !own.size) { problem = 'This series has no numbered seasons to split into.'; paintBar(); announce(problem); return; }
    const x = dialog(`Split ${d.title} into seasons`, [
      h('p', {}, numbered.length ? `The series entry is replaced by ${plural(numbered.length, 'season entry', 'season entries')} in its place: ${numbered.map((s) => (s.IndexNumber === 0 ? 'Specials' : `Season ${s.IndexNumber}`)).join(', ')}.` : 'The series entry is removed: every season already has its own entry.', ` Each season keeps its name, hidden state, date corrections and hidden episodes. You can then split, move or interleave seasons one by one.`),
      own.size ? h('p', { class: 'foHint' }, `${[...own].map((n) => (n === 0 ? 'Specials' : `Season ${n}`)).join(', ')} already ${own.size === 1 ? 'has its own entry' : 'have their own entries'} in this order and ${own.size === 1 ? 'is' : 'are'} left as ${own.size === 1 ? 'it is' : 'they are'}.`) : null,
      unnumbered ? h('p', { class: 'foWarn' }, `${plural(unnumbered, 'unnumbered season')} cannot have an entry of its own and will no longer be shown in this order.`) : null,
      whole?.DisplayName ? h('p', { class: 'foWarn' }, `The series entry’s own name (“${whole.DisplayName}”) is not carried over: each season keeps its own name.`) : null,
      h('p', { class: 'foHint' }, 'Placed films and specials stay between the same episodes. Nothing in the library changes, and you can undo this before saving.')].filter(Boolean),
    [['Split into seasons', () => {
      x.close();
      const ids = numbered.map(() => uuid());
      act(`Split ${d.title} into seasons`, seriesToSeasonsOps(v, node, numbered.map((s) => s.IndexNumber), ids, seriesId), `${d.title} is now ${plural(numbered.length, 'season entry', 'season entries')}.`).then((ok) => ok && focusRow(ids[0]));
    }]]);
  };

  // ---- small dialogs
  // onCancel runs when the dialog is dismissed without an action (Cancel, Escape, or a click outside it), so a caller waiting for an answer always gets one.
  function dialog(title, body, actions, { wide, onCancel } = {}) {
    const opener = document.activeElement;
    const close = () => { bg.remove(); if (opener?.isConnected) { opener.focus(); } };
    const cancel = () => { close(); onCancel?.(); };
    const bg = h('div', { class: 'foWsModal', role: 'dialog', 'aria-modal': 'true', 'aria-label': title, onkeydown: (e) => { if (e.key === 'Escape') { e.stopPropagation(); cancel(); } else { trapTab(e, bg); } },
      onclick: (e) => { if (onCancel && e.target === bg) { cancel(); } } }, // only a question dialog closes on an outside click: a form would lose what was typed
      h('div', { class: wide ? 'foDialogWide' : '' }, h('h3', {}, title), ...body, h('div', { class: 'foRowActions' },
        ...actions.map(([t, fn, enabled = true, cls = 'button-submit']) => h('button', { type: 'button', class: `emby-button raised ${cls}`, disabled: !enabled, onclick: fn }, t)), h('button', { type: 'button', class: 'emby-button raised', onclick: cancel }, 'Cancel'))));
    document.body.append(bg);
    (bg.querySelector('input, select, textarea') || bg.querySelector('button')).focus();
    return { close, el: bg };
  }
  const ask = (title, label, value, ok) => new Promise((resolve) => {
    const input = h('input', { type: 'text', class: 'foInput', 'aria-label': label, value, maxlength: 100 });
    const go = () => { if (input.value.trim()) { d.close(); resolve(input.value.trim()); } };
    input.addEventListener('keydown', (e) => { if (e.key === 'Enter') { go(); } });
    const d = dialog(title, [h('label', { class: 'foField' }, h('span', {}, label), input)], [[ok, go]], { onCancel: () => resolve(null) });
    input.select();
  });

  // ---- moving
  const moveTo = (ids, parentId, index) => {
    const v = view(); const verdict = dropVerdict(v, ids, parentId, index);
    if (!verdict.ok) { problem = verdict.reason; announce(verdict.reason); paintBar(); return Promise.resolve(false); }
    const first = findNode(v, ids[0]); const t = describeNode(doc(), v, first, names).title;
    return act(ids.length > 1 ? `Move ${ids.length} entries` : `Move ${t}`, moveOps(v, ids, parentId, index), ids.length > 1 ? `${ids.length} entries moved.` : `${t} moved.`);
  };
  const step = (id, delta) => {
    const v = view(); const p = parentOf(v, id); const lst = p ? p.Children : v.Nodes; const i = lst.findIndex((n) => n.Id === id);
    const j = i + delta; if (j < 0 || j >= lst.length) { announce(delta < 0 ? 'Already first.' : 'Already last.'); return; }
    moveTo([id], p?.Id ?? null, j).then(() => focusRow(id));
  };
  const stepMany = (delta) => {
    const v = view(); const ids = [...selected].filter((id) => findNode(v, id));
    // the selection moves as one block inside the list of its first entry
    const p = parentOf(v, ids[0]); const lst = p ? p.Children : v.Nodes;
    if (ids.some((id) => (parentOf(v, id)?.Id ?? null) !== (p?.Id ?? null))) { problem = 'Selected entries in different lists move one list at a time. Use “Move to…”.'; paintBar(); return; }
    const rest = lst.filter((n) => !ids.includes(n.Id)); const firstAt = lst.findIndex((n) => ids.includes(n.Id));
    const at = Math.max(0, Math.min(rest.length, firstAt + delta));
    moveTo(ids, p?.Id ?? null, at);
  };
  const moveDialog = (ids) => {
    const v = view(); const groups = v.Nodes.filter((n) => n.type === 'group' && !ids.includes(n.Id));
    const where = h('select', { class: 'foInput', 'aria-label': 'Move to' }, [h('option', { value: '' }, 'Top level of the order'), ...groups.map((g) => h('option', { value: g.Id }, `Group: ${g.Name}`))]);
    const pos = h('select', { class: 'foInput', 'aria-label': 'Position' });
    const fill = () => {
      const p = where.value; const lst = (p ? findNode(v, p).Children : v.Nodes).filter((n) => !ids.includes(n.Id));
      pos.replaceChildren(h('option', { value: 0 }, 'At the start'), ...lst.map((n, i) => h('option', { value: i + 1 }, `After ${describeNode(doc(), v, n, names).title}`)));
      pos.value = String(lst.length);
    };
    where.addEventListener('change', fill); fill();
    const d = dialog(ids.length > 1 ? `Move ${ids.length} entries` : 'Move entry', [h('label', { class: 'foField' }, h('span', {}, 'Where'), where), h('label', { class: 'foField' }, h('span', {}, 'Position'), pos)], [['Move', () => { d.close(); moveTo(ids, where.value || null, Number(pos.value)); }]]);
  };

  // ---- hide, remove, labels, reset
  const hideOps = (ids, hide) => ids.flatMap((id) => { const n = findNode(view(), id); return n ? [overrideOp(view(), id, null, { Hidden: hide })] : []; });
  const sourceTitle = (sid) => { const src = sourceOf(doc(), sid); return (src?.ItemId && names[dash(src.ItemId)]?.Name) || src?.Reference?.Title || 'an item'; };
  // Dissolving a group keeps its entries, in their order, where the group stood. Nothing leaves the order or the franchise.
  const dissolve = (ids) => {
    const v = view(); const gids = ids.filter((id) => findNode(v, id)?.type === 'group');
    if (!gids.length) { return Promise.resolve(false); }
    selected = new Set([...selected].filter((id) => !gids.includes(id)));
    const name = gids.length === 1 ? `“${findNode(v, gids[0]).Name}”` : `${gids.length} groups`;
    return act(`Dissolve ${name}`, dissolveOps(v, gids), `${gids.length === 1 ? 'Group' : 'Groups'} dissolved; the entries stay in the order.`);
  };
  // Removing from an order is not removing from the franchise: the dialog says which of the two happens, using the server's own retention rule (removalEffects).
  const removeEntries = async (ids) => {
    const v = view(); const fx = removalEffects(doc(), v.Id, ids);
    if (!fx.removed.length) { return; }
    const gids = fx.groups.map((g) => g.Id);
    const leaving = fx.leaving.map(sourceTitle);
    const body = [
      h('p', {}, h('b', {}, 'In this viewing order: '), `${plural(fx.entries.length, 'entry', 'entries')}${fx.groups.length ? ` (${plural(fx.groups.length, 'group')} and everything in ${fx.groups.length === 1 ? 'it' : 'them'})` : ''} will be removed from “${v.Name}”. Other viewing orders are not changed.`),
      fx.customisations ? h('p', {}, `${plural(fx.customisations, 'customisation')} of these entries (hidden, renamed or date-corrected) go with them.`) : null,
      leaving.length
        ? h('p', { class: 'foWarn' }, h('b', {}, 'In the franchise: '), `${plural(leaving.length, 'member')} would no longer be used by any viewing order or placement and would leave the franchise: ${leaving.slice(0, 5).join(', ')}${leaving.length > 5 ? ` and ${leaving.length - 5} more` : ''}. They can be added again later.`)
        : h('p', {}, h('b', {}, 'In the franchise: '), 'nothing changes. Every member is still used by another entry, viewing order or placement.'),
      h('p', { class: 'foHint' }, `Library items, media files, metadata, artwork and watched state are never touched. ${gids.length ? 'To keep a group’s entries, dissolve the group instead. ' : ''}You can undo this before saving.`)
    ];
    const go = async () => {
      d.close();
      // entries before their group: a group's children are removed with it
      const ordered = fx.removed.filter((n) => ids.includes(n.Id)).sort((a, b) => (a.type === 'group') - (b.type === 'group'));
      selected = new Set([...selected].filter((id) => !ids.includes(id)));
      await act(ordered.length > 1 ? `Remove ${ordered.length} entries` : `Remove ${describeNode(doc(), v, ordered[0], names).title}`, ordered.map((n) => ({ Op: 'removeNode', ViewId: v.Id, NodeId: n.Id })), `${plural(fx.entries.length, 'entry', 'entries')} removed from this order.`);
    };
    const d = dialog('Remove from this viewing order?', body, [['Remove from order', go, true, 'foDanger'], ...(gids.length ? [[gids.length === 1 ? 'Dissolve group, keep entries' : 'Dissolve groups, keep entries', () => { d.close(); dissolve(gids); }]] : [])]);
  };
  const labelDialog = (ids) => {
    const sel = h('select', { class: 'foInput', 'aria-label': 'Label' }, CATEGORIES.map((c) => h('option', { value: c }, c)));
    const items = ids.filter((id) => findNode(view(), id)?.type === 'item');
    const d = dialog('Label single items', [h('p', {}, `${plural(items.length, 'item')} will be labelled. Series, seasons and groups have no label and are left as they are.`), sel], [['Apply', () => { d.close(); act(`Label ${items.length} entries`, items.map((id) => ({ Op: 'updateNode', ViewId: view().Id, NodeId: id, Category: sel.value })), 'Labels changed.'); }, items.length > 0]]);
  };
  const resetOverrides = async (ids) => {
    const v = view();
    const ops = ids.flatMap((id) => [
      ...v.SectionOverrides.filter((o) => o.Key.NodeId === id).map((o) => ({ Op: 'setOverride', ViewId: v.Id, NodeId: id, SeasonNumber: o.Key.SeasonNumber ?? null, DisplayName: null, DisplayNumber: null, Position: null, Hidden: false })),
      ...v.EntryOverrides.filter((o) => o.Key.NodeId === id).map((o) => ({ Op: 'setEntryOverride', ViewId: v.Id, NodeId: id, Season: o.Key.Season ?? null, Episode: o.Key.Episode ?? null, Date: null, Hidden: false }))]);
    if (!ops.length) { announce('Nothing to reset: the selected entries have no custom names, numbers, positions, dates or hidden parts.'); return; }
    if (!(await confirm({ title: 'Reset customisations?', text: `${plural(ops.length, 'custom setting')} on ${plural(ids.length, 'entry', 'entries')} will be cleared (names, numbers, positions, hidden seasons or episodes, date corrections). The entries stay in the order. You can undo this before saving.`, ok: 'Reset' }))) { return; }
    await act(`Reset ${ids.length} entries`, ops, 'Customisations reset.');
  };

  // ---- details of one entry
  const num = (v) => (v === '' || v === null || v === undefined ? null : Number(v));
  const field = (label, props = {}) => h('input', { class: 'foInput', type: props.type || 'text', placeholder: props.placeholder || '', value: props.value ?? '', 'aria-label': label, title: label, min: props.min, size: props.size || 10 });
  const details = (node) => {
    const v = view(); const d = describeNode(doc(), v, node, names);
    const body = [];
    if (node.type === 'group') {
      const name = field('Group name', { value: node.Name, size: 24 }); const kind = h('select', { class: 'foInput', 'aria-label': 'Group kind' }, KINDS.map((k) => h('option', { value: k, selected: node.Kind === k }, k)));
      body.push(h('label', { class: 'foField' }, h('span', {}, 'Name'), name), h('label', { class: 'foField' }, h('span', {}, 'Kind'), kind));
      const x = dialog(`Edit group “${node.Name}”`, body, [['Apply', () => { x.close(); act(`Edit group ${name.value}`, [{ Op: 'updateNode', ViewId: v.Id, NodeId: node.Id, Name: name.value, GroupKind: kind.value }], 'Group updated.'); }]]);
      return;
    }
    const o = sectionOverride(v, node.Id, null);
    const dn = field('Name shown', { value: o?.DisplayName ?? '', size: 22 }); const dnum = field('Number shown', { type: 'number', value: o?.DisplayNumber ?? '', size: 6 });
    const pos = field('Position (the entry\'s index, with a fraction to sit between two)', { type: 'number', value: o?.Position ?? '', size: 6 });
    const hid = h('input', { type: 'checkbox', checked: o?.Hidden ? true : null });
    const ops = []; // collected on Apply
    let hideTouched = false; // only an explicit click on "hide episode" changes an episode's visibility
    body.push(h('p', { class: 'foHint' }, 'Nothing here changes the library. These settings only change how this viewing order shows the entry. Leave a field empty to use the library\'s own value.'),
      h('div', { class: 'foFormRow' }, h('label', { class: 'foField' }, h('span', {}, 'Name shown'), dn), h('label', { class: 'foField' }, h('span', {}, 'Number shown'), dnum), h('label', { class: 'foField' }, h('span', {}, 'Position'), pos), h('label', { class: 'foWsMode' }, hid, ' Hidden')));
    let rangeInputs = null;
    if (node.type === 'season') {
      rangeInputs = rangeFields(node); rangeInputs.err = h('p', { class: 'foWarn', role: 'alert' });
      body.push(h('h4', {}, 'Episodes'), h('div', { class: 'foFormRow' }, rangeInputs[0].label, rangeInputs[1].label), rangeInputs.err,
        h('p', { class: 'foHint' }, 'Leave both empty to show the whole season. A range shows part of it; add the season again with another range (or use Split) for the rest.'));
    }
    let label = null;
    if (node.type === 'item') { label = h('select', { class: 'foInput', 'aria-label': 'Label' }, CATEGORIES.map((c) => h('option', { value: c, selected: node.Category === c }, c))); body.push(h('label', { class: 'foField' }, h('span', {}, 'Label'), label)); }
    // season sections of a whole series: hide or rename each season
    const seasonRows = [];
    if (node.type === 'series') {
      const holder = h('div', { class: 'foDetailSeasons' }, h('p', { class: 'foHint' }, 'Loading seasons…')); body.push(h('h4', {}, 'Seasons of this series'), holder);
      const itemId = d.itemId;
      (itemId ? fetchSeasons(itemId) : Promise.resolve([])).then((seasons) => {
        holder.replaceChildren(...seasons.filter((s) => s.IndexNumber !== null && s.IndexNumber !== undefined).map((s) => {
          const so = sectionOverride(v, node.Id, s.IndexNumber); const nm = field(`Name of season ${s.IndexNumber}`, { value: so?.DisplayName ?? '', size: 14 }); const hd = h('input', { type: 'checkbox', checked: so?.Hidden ? true : null, 'aria-label': `Hide season ${s.IndexNumber}` });
          seasonRows.push({ n: s.IndexNumber, nm, hd, so }); return h('div', { class: 'foFormRow' }, h('b', {}, s.IndexNumber === 0 ? 'Specials' : `Season ${s.IndexNumber}`), h('small', {}, ` ${s.ChildCount ?? '?'} episodes`), nm, h('label', { class: 'foWsMode' }, hd, ' hidden'));
        }));
        if (!holder.children.length) { holder.replaceChildren(h('p', { class: 'foHint' }, 'No numbered seasons are available.')); }
      }).catch(() => holder.replaceChildren(h('p', { class: 'foWarn' }, 'The seasons could not be loaded.')));
    }
    // date corrections and hidden episodes
    const eo = entryOverrides(v, node.Id);
    const eSeason = field('Season', { type: 'number', value: node.type === 'season' ? node.SeasonNumber : '', size: 5 }); const eEp = field('Episode', { type: 'number', size: 5 }); const eDate = field('Sort date', { type: 'date', size: 12 }); const eHide = h('input', { type: 'checkbox', onchange: () => { hideTouched = true; }, 'aria-label': 'Hide this episode' });
    // the checkbox shows whether the episode being edited is hidden now; only a click on it changes visibility
    const syncHide = () => { const se = num(eSeason.value); const ep = num(eEp.value); const ex = se === null || ep === null ? null : entryOverrides(v, node.Id).find((o) => (o.Key.Season ?? null) === se && (o.Key.Episode ?? null) === ep); eHide.checked = !!ex?.Hidden; hideTouched = false; };
    eSeason.addEventListener('input', syncHide); eEp.addEventListener('input', syncHide);
    body.push(h('h4', {}, node.type === 'item' ? 'Sort date' : 'Date correction or hidden episode'),
      h('div', { class: 'foFormRow' }, node.type === 'item' ? null : [eSeason, eEp], eDate, node.type === 'item' ? null : h('label', { class: 'foWsMode' }, eHide, ' hide episode')),
      ...eo.map((x) => h('div', { class: 'foFormRow' }, h('span', {}, `${x.Key.Season != null ? `S${x.Key.Season}E${x.Key.Episode} ` : ''}${x.Date ? x.Date.slice(0, 10) : ''}${x.Hidden ? ' hidden' : ''}`),
        h('button', { type: 'button', class: 'emby-button raised', 'aria-label': 'Clear this correction', onclick: (e) => {
          // Queued once, and shown as queued: it is applied with the other changes when Apply is pressed.
          ops.push({ Op: 'setEntryOverride', ViewId: v.Id, NodeId: node.Id, Season: x.Key.Season ?? null, Episode: x.Key.Episode ?? null, Date: null, Hidden: false });
          e.currentTarget.disabled = true; e.currentTarget.textContent = 'Cleared on Apply';
        } }, 'Clear'))));
    const apply = () => {
      const all = [];
      if (o || dn.value || dnum.value !== '' || pos.value !== '' || hid.checked) { all.push(overrideOp(v, node.Id, null, { DisplayName: dn.value || null, DisplayNumber: num(dnum.value), Position: num(pos.value), Hidden: hid.checked })); }
      if (label && label.value !== node.Category) { all.push({ Op: 'updateNode', ViewId: v.Id, NodeId: node.Id, Category: label.value }); }
      if (rangeInputs) {
        const range = readRange(rangeInputs[0].input, rangeInputs[1].input);
        if (range.problem) { rangeInputs.err.textContent = range.problem; rangeInputs[0].input.focus(); return; }
        if (range.FirstEpisode !== (node.FirstEpisode ?? null) || range.LastEpisode !== (node.LastEpisode ?? null)) { all.push({ Op: 'setEpisodeRange', ViewId: v.Id, NodeId: node.Id, ...range }); }
      }
      for (const r of seasonRows) { if (r.nm.value !== (r.so?.DisplayName ?? '') || r.hd.checked !== !!r.so?.Hidden) { all.push(overrideOp(v, node.Id, r.n, { DisplayName: r.nm.value || null, Hidden: r.hd.checked })); } }
      const entryOp = entryOverrideOp(v, node, { season: num(eSeason.value), episode: num(eEp.value), date: eDate.value, hidden: eHide.checked, hideTouched });
      if (entryOp) { all.push(entryOp); }
      all.push(...ops);
      x.close();
      if (all.length) { act(`Edit ${d.title}`, all, `${d.title} updated.`); }
    };
    const x = dialog(`Settings for ${d.title}`, body, [['Apply', apply]], { wide: true });
  };

  // ---- rows
  const focusRow = (id) => setTimeout(() => { const el = root.querySelector(`[data-row="${CSS.escape(id)}"]`); if (el) { el.scrollIntoView({ block: 'nearest' }); el.querySelector('.foSeqText')?.focus(); } }, 60);
  const btn = (ic, label, fn, cls = '') => h('button', { type: 'button', class: `emby-button foSeqBtn ${cls}`, title: label, 'aria-label': label, onclick: (e) => { e.stopPropagation(); fn(); } }, icon(ic));

  const rowFor = (node, parent, index, count) => {
    const v = view(); const d = describeNode(doc(), v, node, names);
    const kids = node.type === 'group' ? node.Children.map((c) => [c.Id, describeNode(doc(), v, c, names), selected.has(c.Id), c.Category, c.Anchor]) : '';
    const sig = JSON.stringify([d, selected.has(node.Id), index, count, parent?.Id ?? '', kids, node.type === 'item' ? node.Category : '']);
    const hit = rows.get(node.Id);
    if (hit && hit.sig === sig) { return hit.el; }
    const text = h('div', { class: 'foSeqText', tabindex: 0, role: 'group', 'aria-label': `${d.title}. ${d.sub}.${d.hidden ? ' Hidden.' : ''} Position ${index + 1} of ${count}.`, onkeydown: (e) => keys(e, node) },
      h('b', {}, d.title), h('small', {}, d.sub), h('div', { class: 'foSeqChips' }, d.chips.map((c) => h('span', { class: `foWsChip foChip-${c.tone}` }, c.text))));
    const check = h('input', { type: 'checkbox', class: 'foSeqCheck', checked: selected.has(node.Id) ? true : null, 'aria-label': `Select ${d.title}`, onchange: (e) => { e.target.checked ? selected.add(node.Id) : selected.delete(node.Id); paintBulk(); rows.get(node.Id) && (rows.get(node.Id).sig = ''); paintList(); } });
    const actions = h('div', { class: 'foSeqActions' },
      btn('arrow_upward', `Move ${d.title} up`, () => step(node.Id, -1), index === 0 ? 'foDisabled' : ''), btn('arrow_downward', `Move ${d.title} down`, () => step(node.Id, 1), index === count - 1 ? 'foDisabled' : ''),
      btn('drive_file_move', `Move ${d.title} to…`, () => moveDialog([node.Id])),
      node.type === 'item' && !parent ? btn('place', node.Anchor ? `Change where ${d.title} sits between episodes` : `Place ${d.title} between episodes`, () => editAnchor(node)) : null,
      node.type === 'season' ? btn('call_split', `Split ${d.title} into two parts`, () => splitDialog(node)) : null,
      node.type === 'series' ? btn('call_split', `Split ${d.title} into seasons`, () => seasonsDialog(node)) : null,
      btn('tune', `Edit settings of ${d.title}`, () => details(node)),
      node.type !== 'group' ? btn(d.hidden ? 'visibility' : 'visibility_off', d.hidden ? `Show ${d.title}` : `Hide ${d.title}`, () => act(`${d.hidden ? 'Show' : 'Hide'} ${d.title}`, hideOps([node.Id], !d.hidden), `${d.title} ${d.hidden ? 'shown' : 'hidden'}.`)) : null,
      node.type === 'group' ? btn('folder_off', `Dissolve group ${d.title}, keeping its entries`, () => dissolve([node.Id])) : null,
      btn('delete', `Remove ${d.title} from this order`, () => removeEntries([node.Id]), 'foDanger'));
    const handle = h('button', { type: 'button', class: 'emby-button foHandle', 'data-handle': '', 'aria-label': `Drag ${d.title}. Or use the move buttons, or Alt and the arrow keys.`, title: 'Drag to reorder' }, icon('drag_indicator'));
    const head = h('div', { class: 'foSeqMain' }, check, handle, node.type === 'group' ? h('span', { class: 'foSeqGroupIcon', 'aria-hidden': 'true' }, icon('folder')) : thumb(d.itemId, d.title), text, actions);
    const el = h('li', { class: `foSeqRow foSeq-${node.type}${d.hidden ? ' foSeqHidden' : ''}${selected.has(node.Id) ? ' foSeqSel' : ''}`, 'data-row': node.Id, 'data-title': d.title }, head);
    if (node.type === 'group') {
      const inner = h('ul', { class: 'foSeqList foSeqChildren', 'data-list': node.Id, 'aria-label': `Entries in group ${node.Name}` }, node.Children.map((c, i) => rowFor(c, node, i, node.Children.length)));
      if (!node.Children.length) { inner.append(h('li', { class: 'foSeqEmptyGroup' }, 'Empty group: drop single items here.')); }
      el.append(inner);
    }
    rows.set(node.Id, { sig, el });
    return el;
  };

  const keys = (e, node) => {
    if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) { e.preventDefault(); step(node.Id, e.key === 'ArrowUp' ? -1 : 1); }
    else if (e.key === ' ' && e.target === e.currentTarget) { e.preventDefault(); const c = root.querySelector(`[data-row="${CSS.escape(node.Id)}"] .foSeqCheck`); c?.click(); }
    else if (e.key === 'Enter' && e.target === e.currentTarget) { details(node); }
  };

  function paintList() {
    if (destroyed) { return; }
    const v = view();
    if (!v) { return; }
    const top = v.Nodes.slice(0, shown);
    const keep = new Set(flatten(v).map((n) => n.Id)); for (const k of rows.keys()) { if (!keep.has(k)) { rows.delete(k); } }
    list.replaceChildren(...top.map((n, i) => rowFor(n, null, i, v.Nodes.length)));
    empty.hidden = v.Nodes.length > 0;
    moreBtn.hidden = v.Nodes.length <= shown;
    moreBtn.textContent = `Show ${Math.min(SHOWN, v.Nodes.length - shown)} more of ${v.Nodes.length - shown} remaining entries`;
    targetSel.replaceChildren(h('option', { value: '' }, 'the top level'), ...v.Nodes.filter((n) => n.type === 'group').map((g) => h('option', { value: g.Id, selected: g.Id === target }, `group: ${g.Name}`)));
    if (target && !v.Nodes.some((n) => n.Id === target)) { target = ''; }
    selected = new Set([...selected].filter((id) => keep.has(id)));
    paintBulk(); picker.repaint();
  }

  function paintBulk() {
    const n = selected.size;
    bulk.hidden = n === 0;
    if (!n) { bulk.replaceChildren(); return; }
    const ids = [...selected];
    bulk.replaceChildren(h('b', { class: 'foBulkCount' }, `${plural(n, 'entry', 'entries')} selected`),
      ...[['Move up', () => stepMany(-1)], ['Move down', () => stepMany(1)], ['Move to…', () => moveDialog(ids)], ['Hide', () => act(`Hide ${n} entries`, hideOps(ids.filter((id) => findNode(view(), id)?.type !== 'group'), true), `${n} entries hidden.`)],
        ['Show', () => act(`Show ${n} entries`, hideOps(ids, false), `${n} entries shown.`)], ['Label…', () => labelDialog(ids)], ['Reset customisations', () => resetOverrides(ids)], ...(ids.some((id) => findNode(view(), id)?.type === 'group') ? [['Dissolve group', () => dissolve(ids)]] : []), ['Remove from order', () => removeEntries(ids), 'foDanger']]
        .map(([t, fn, cls]) => h('button', { type: 'button', class: `emby-button raised foBtn ${cls || ''}`, onclick: fn }, t)),
      h('button', { type: 'button', class: 'emby-button raised foBtn', onclick: () => { selected = new Set(); rows.clear(); paintList(); } }, 'Clear selection'));
  }

  // ---- the order selector and its commands
  function paintToolbar() {
    const docu = doc(); const v = view();
    const had = toolbar.contains(document.activeElement) ? [...toolbar.querySelectorAll('button, select')].indexOf(document.activeElement) : -1;
    const sel = h('select', { class: 'foInput foOrderSel', 'aria-label': 'Viewing order', onchange: (e) => { viewId = e.target.value; shown = SHOWN; selected = new Set(); rows.clear(); timeline.items = []; paintToolbar(); paintList(); loadTimeline(true); announce(`Editing ${view().Name}.`); } },
      docu.Views.map((o, i) => h('option', { value: o.Id, selected: o.Id === v.Id }, `${o.Name}${i === 0 ? ' (default)' : ''}${o.Hidden ? ' (hidden)' : ''}`)));
    const pres = h('select', { class: 'foInput', 'aria-label': 'Default presentation of this order', onchange: (e) => act(`Presentation of ${v.Name}`, [{ Op: 'updateView', ViewId: v.Id, Presentation: e.target.value }], 'Presentation changed.') }, ['Grouped', 'Flat'].map((p) => h('option', { value: p, selected: v.Presentation === p }, p === 'Flat' ? 'Seasons' : 'Shows')));
    const ord = h('select', { class: 'foInput', 'aria-label': 'Default sort order', onchange: (e) => act(`Sort order for ${v.Name}`, [{ Op: 'updateView', ViewId: v.Id, Ordering: e.target.value }], 'Sort order changed.') }, ['Manual', 'Chronological'].map((p) => h('option', { value: p, selected: v.Ordering === p }, p === 'Manual' ? 'Viewing Order' : 'Release Order')));
    const b = (t, ic, fn, extra = {}) => h('button', { type: 'button', class: 'emby-button raised foBtn', onclick: fn, ...extra }, icon(ic), ' ', t);
    toolbar.replaceChildren(
      h('div', { class: 'foSeqRowBar' }, h('label', { class: 'foField foOrderField' }, h('span', {}, 'Viewing order'), sel),
        b('New order', 'add', () => newOrder(false)), b('Duplicate', 'content_copy', () => newOrder(true)), b('Rename', 'edit', renameOrder), b('Delete', 'delete', deleteOrder, { disabled: docu.Views.length < 2, title: docu.Views.length < 2 ? 'The last viewing order cannot be deleted' : undefined }),
        docu.Views[0].Id === v.Id ? h('span', { class: 'foWsChip ok' }, 'Default for users') : b('Make default', 'star', () => act(`Make ${v.Name} the default`, [{ Op: 'setDefaultView', ViewId: v.Id }], `${v.Name} is now the default viewing order.`),
          v.Hidden ? { disabled: true, title: 'A hidden order cannot be the default. Show it to users first.' } : {}),
        v.Hidden ? h('span', { class: 'foWsChip warn foHiddenChip', title: 'Users do not see this order in the viewing-order selector. You can still edit and preview it.' }, 'Hidden from users') : null,
        (() => {
          const isDefault = docu.Views[0].Id === v.Id; const lastVisible = !v.Hidden && docu.Views.filter((o) => !o.Hidden).length < 2;
          const why = v.Hidden ? undefined : isDefault ? 'This is the default order. Make another visible order the default first, then hide this one.' : lastVisible ? 'At least one viewing order must stay visible.' : undefined;
          return b(v.Hidden ? 'Show to users' : 'Hide from users', v.Hidden ? 'visibility' : 'visibility_off',
            () => act(`${v.Hidden ? 'Show' : 'Hide'} ${v.Name}`, [{ Op: 'updateView', ViewId: v.Id, Hidden: !v.Hidden }], v.Hidden ? `${v.Name} is shown to users again.` : `${v.Name} is hidden from users. It is kept, and you can still edit it.`),
            { disabled: !!why, title: why || (v.Hidden ? 'Offer this order to users again' : 'Leave this order out of the users’ viewing-order selector (nothing is deleted)') });
        })()),
      h('div', { class: 'foSeqRowBar' }, h('label', { class: 'foField' }, h('span', {}, 'Shown as'), pres), h('label', { class: 'foField' }, h('span', {}, 'Sort order'), ord), h('span', { style: 'flex:1' }),
        b('Undo', 'undo', () => draft.undo().then(() => announce(`Undone.`)), { disabled: !draft.canUndo(), title: draft.canUndo() ? `Undo: ${draft.undoLabel()} (Ctrl+Z)` : 'Nothing to undo' }),
        b('Redo', 'redo', () => draft.redo().then(() => announce('Redone.')), { disabled: !draft.canRedo(), title: draft.canRedo() ? `Redo: ${draft.redoLabel()} (Ctrl+Shift+Z)` : 'Nothing to redo' }),
        b('Add group', 'create_new_folder', async () => { const name = await ask('New group', 'Group name', '', 'Add group'); if (name) { const id = uuid(); (await act(`Add group ${name}`, [{ Op: 'addNode', ViewId: v.Id, NodeId: id, Type: 'group', Name: name, GroupKind: 'Category' }], `Group ${name} added.`)) && focusRow(id); } })));
    if (had >= 0) { const again = [...toolbar.querySelectorAll('button:not([disabled]), select')]; (again[Math.min(had, again.length - 1)])?.focus(); }
  }
  const newOrder = async (copy) => {
    const v = view(); const name = await ask(copy ? 'Duplicate this order' : 'New viewing order', 'Name', copy ? `${v.Name} (copy)` : '', copy ? 'Duplicate' : 'Create'); if (!name) { return; }
    const id = uuid();
    if (await act(`${copy ? 'Duplicate' : 'New'} order ${name}`, [{ Op: 'createView', ViewId: id, Name: name, CopyFromViewId: copy ? v.Id : null, Presentation: v.Presentation, Ordering: v.Ordering }], `Viewing order ${name} created.`)) { viewId = id; shown = SHOWN; selected = new Set(); rows.clear(); paintToolbar(); paintList(); loadTimeline(true); }
  };
  const renameOrder = async () => { const v = view(); const name = await ask('Rename viewing order', 'Name', v.Name, 'Rename'); if (name && name !== v.Name) { act(`Rename ${v.Name}`, [{ Op: 'updateView', ViewId: v.Id, Name: name }], `Renamed to ${name}.`); } };
  const deleteOrder = async () => {
    const v = view();
    if (!(await confirm({ title: 'Delete this viewing order?', text: `“${v.Name}” will be deleted when you save. The franchise, its other orders and all media stay as they are. Users who chose this order see the default one instead. You can undo this before saving.`, ok: 'Delete order' }))) { return; }
    const was = v.Id;
    if (await act(`Delete order ${v.Name}`, [{ Op: 'deleteView', ViewId: was }], `Viewing order ${v.Name} deleted.`)) { viewId = doc().Views[0].Id; shown = SHOWN; selected = new Set(); rows.clear(); paintToolbar(); paintList(); }
  };

  // ---- problems and the bar
  function paintBar() {
    if (destroyed) { return; }
    const r = draft.result; const list_ = r?.Problems || [];
    const errors = list_.filter((p) => p.Severity === 'error'); const warnings = list_.filter((p) => p.Severity !== 'error');
    const dirty = draft.isDirty();
    const blocked = errors.length > 0 || (r && r.Valid === false && dirty);
    fill(problems, 
      problem ? h('div', { class: 'foWsBanner fail', role: 'alert' }, h('b', {}, 'That change was not made. '), problem, ' ', h('button', { type: 'button', class: 'emby-button raised', onclick: () => { problem = null; paintBar(); } }, 'Dismiss')) : null,
      errors.length ? h('div', { class: 'foWsBanner fail', role: 'alert' }, h('b', {}, `${plural(errors.length, 'problem')} to fix before saving`), h('ul', {}, errors.map((p) => h('li', {}, p.Message)))) : null,
      warnings.length ? h('details', { class: 'foSeqWarnings' }, h('summary', {}, `${plural(warnings.length, 'warning')} (saving is still possible)`), h('ul', {}, warnings.slice(0, 50).map((p) => h('li', {}, p.NodeId ? h('button', { type: 'button', class: 'foLink emby-button', onclick: () => jump(p) }, p.Message) : p.Message)), warnings.length > 50 ? h('li', {}, `…and ${warnings.length - 50} more`) : null)) : null);
    const steps = draft.steps.length;
    bar.hidden = !dirty;
    bar.replaceChildren(h('span', { class: 'foWsChip warn' }, icon('edit'), ` Unsaved: ${plural(steps, 'change')}`),
      h('span', { class: 'foHint foWsNeeds', role: 'status' }, errors.length ? `Fix ${plural(errors.length, 'problem')} to save.` : isBusy() ? 'Checking…' : ''), h('span', { style: 'flex:1' }),
      h('button', { type: 'button', class: 'emby-button raised', onclick: cancel }, 'Cancel'),
      h('button', { type: 'button', class: 'emby-button raised button-submit', disabled: blocked || isBusy(), onclick: save }, 'Save viewing orders'));
    notify?.();
  }
  const jump = (p) => { if (p.ViewId && p.ViewId !== view().Id) { viewId = p.ViewId; rows.clear(); paintToolbar(); paintList(); } focusRow(p.NodeId); };

  const cancel = async () => {
    if (!(await confirm({ title: 'Discard these changes?', text: `${plural(draft.steps.length, 'change')} to the viewing orders will be discarded. The saved orders stay as they are.`, ok: 'Discard changes' }))) { return; }
    await draft.discard(); banner = null; problem = null; selected = new Set(); rows.clear(); viewId = doc().Views.some((o) => o.Id === viewId) ? viewId : doc().Views[0].Id; paintAll(); announce('Changes discarded.');
  };
  const save = async () => {
    inflight++; paintBar();
    const r = await draft.save().finally(() => { inflight--; });
    if (r.ok && r.empty) { paintAll(); return; }   // a second Save (a repeated Ctrl+S) after the first finished has nothing left to save
    if (r.ok) { banner = { kind: 'ok', done: true, text: 'Viewing orders saved.' }; problem = null; rows.clear(); viewId = doc().Views.some((o) => o.Id === viewId) ? viewId : doc().Views[0].Id; onSaved?.(r.saved); announce('Saved.'); }
    else if (r.conflict) { banner = conflictBanner(); announce('The franchise was changed by someone else. Your changes are kept.'); }
    else { problem = r.error ? await explain(r.error) : 'Saving failed. Your changes are kept.'; announce(problem); }
    paintAll();
  };

  // Another administrator saved first (found out by Save, or by a preview). Nothing is lost: the draft stays, and it can be replayed on the latest version.
  const conflictBanner = () => ({ kind: 'conflict', text: 'This franchise was changed by someone else since you started. Nothing was saved and your changes are kept.', actions: [['Reapply my changes on the latest version', reapply], ['Discard my changes and reload', reload]] });
  const reapply = async () => {
    try {
      const latest = await call('GET', ADMIN + franchiseId);
      const r = await draft.rebase(latest);
      if (r.steps.length) { banner = { kind: 'conflict', text: `Loaded the latest version. ${plural(r.steps.length, 'of your changes', 'of your changes')} no longer apply:`, list: r.steps.map((s) => `${s.label} — ${s.message}`), actions: [['Drop those changes and keep the rest', async () => { await draft.dropFailed(); banner = { kind: 'ok', text: 'Dropped. Review the rest, then Save.' }; paintAll(); }]] }; }
      else { banner = { kind: 'ok', text: 'Loaded the latest version and reapplied your changes on top. Review them, then Save.' }; }
      viewId = doc().Views.some((o) => o.Id === viewId) ? viewId : doc().Views[0].Id; rows.clear();
    } catch (e) { problem = await explain(e); }
    paintAll();
  };
  const reload = async () => {
    try { const latest = await call('GET', ADMIN + franchiseId); await draft.discard(); await draft.rebase(latest); banner = { kind: 'ok', done: true, text: 'Loaded the latest version.' }; } catch (e) { problem = await explain(e); }
    rows.clear(); viewId = doc().Views.some((o) => o.Id === viewId) ? viewId : doc().Views[0].Id; paintAll();
  };
  const paintBanner = () => {
    const b = banner;
    fill(bannerBox, b ? h('div', { class: `foWsBanner ${b.kind}`, role: b.kind === 'conflict' ? 'alert' : 'status' }, b.text, b.list ? h('ul', {}, b.list.map((t) => h('li', {}, t))) : null, ...(b.actions || []).flatMap(([t, fn]) => [' ', h('button', { type: 'button', class: 'emby-button raised', onclick: fn }, t)])) : null);
  };

  // ---- the preview of the draft's timeline: the server's own engine, as users will see it
  let tTimer = 0;
  const loadTimeline = (reset) => {
    clearTimeout(tTimer);
    if (!timeline.open) { return; }
    tTimer = setTimeout(async () => {
      if (reset) { timeline.items = []; timeline.total = 0; }
      timeline.loading = true; timeline.error = null; paintTimeline();
      try {
        const r = await draft.timeline({ viewId: view().Id, order: timeline.order || (view().Ordering === 'Chronological' ? 'chronological' : 'manual'), startIndex: timeline.items.length, limit: 50 });
        if (r) { timeline.items = [...timeline.items, ...(r.Timeline?.Items || [])]; timeline.total = r.Timeline?.TotalRecordCount ?? 0; }
      } catch { timeline.error = 'The preview could not be built.'; }
      timeline.loading = false; paintTimeline();
    }, reset ? 400 : 0);
  };
  function paintTimeline() {
    const t = timeline;
    const order = t.order || (view().Ordering === 'Chronological' ? 'chronological' : 'manual');
    const entry = (e) => { const it = e.Item; const anchored = e.SectionNodeId && e.SectionNodeId !== e.NodeId; return h('li', { class: `foTl${anchored ? ' foTlPlaced' : ''}${e.Kind !== 'Episode' ? ' foTlOther' : ''}` }, h('span', { class: 'foTlNum' }, e.Index + 1), h('span', { class: 'foTlName' }, h('b', {}, it?.Name || '(unavailable)'), h('small', {}, [e.Kind, e.SeasonNumber !== null && e.SeasonNumber !== undefined ? `S${e.SeasonNumber}${e.Episode ? 'E' + e.Episode : ''}` : '', e.Date ? e.Date.slice(0, 10) : '', anchored ? 'placed between episodes' : ''].filter(Boolean).join(' · ')))); };
    fill(previewHost, h('summary', {}, `Preview of this order as users see it${t.open && t.total ? ` · ${plural(t.total, 'entry', 'entries')}` : ''}`),
      h('div', { class: 'foWsModes' }, ['manual', 'chronological'].map((o) => h('label', { class: 'foWsMode' }, h('input', { type: 'radio', name: 'foTlOrder', value: o, checked: order === o, onchange: () => { t.order = o; loadTimeline(true); } }), o === 'manual' ? ' Viewing Order' : ' Release Order'))),
      h('p', { class: 'foHint' }, 'Built by the server from your unsaved changes, with the same rules as the saved order. Nothing is saved.'),
      t.error ? h('p', { class: 'foWarn', role: 'alert' }, t.error) : null, h('ol', { class: 'foTlList', tabindex: 0, 'aria-label': 'Preview entries' }, t.items.map(entry)),
      t.items.length < t.total ? h('button', { type: 'button', class: 'emby-button raised', disabled: t.loading, onclick: () => loadTimeline(false) }, t.loading ? 'Loading…' : `Show more (${t.total - t.items.length} left)`) : (t.loading ? h('p', { class: 'foHint' }, 'Building the preview…') : !t.items.length && t.open ? h('p', { class: 'foHint' }, 'Nothing to show: this order has no visible entries.') : null));
    previewHost.open = t.open;
  }
  previewHost.addEventListener('toggle', () => { if (previewHost.open !== timeline.open) { timeline.open = previewHost.open; if (timeline.open) { loadTimeline(true); } } });

  // ---- keys: undo, redo and save work anywhere in the editor except inside a text field (which keeps its own undo)
  root.addEventListener('keydown', (e) => {
    const typing = /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName) && e.target.type !== 'checkbox';
    if ((e.ctrlKey || e.metaKey) && !typing) {
      const k = e.key.toLowerCase();
      if (k === 'z' && !e.shiftKey) { e.preventDefault(); draft.undo().then(() => announce('Undone.')); }
      else if ((k === 'z' && e.shiftKey) || k === 'y') { e.preventDefault(); draft.redo().then(() => announce('Redone.')); }
      else if (k === 's' && draft.isDirty()) { e.preventDefault(); save(); }
    }
  });

  function changed() {
    if (destroyed) { return; }
    ensureNames();
    const v = view(); if (!v) { return; }
    const r = draft.result;
    if (banner?.done && draft.isDirty()) { banner = null; }   // "saved" is no longer true of what is on screen once there are new changes (L3)
    if (r?.Stale && !banner && draft.isDirty()) { banner = conflictBanner(); banner.text = 'Someone else saved this franchise while you were editing. You can keep editing; before saving, reapply your changes on the latest version.'; banner.actions = [['Reapply my changes on the latest version', reapply]]; paintBanner(); }
    paintToolbar(); paintList(); paintBar(); paintBanner(); loadTimeline(true);
  }
  function paintAll() { paintToolbar(); paintList(); paintBar(); paintBanner(); paintTimeline(); }

  // The order and the library picker side by side on a wide screen (the picker stays in view as the order grows, see .foOrdersSplit); stacked on a narrow one.
  root.append(bannerBox, toolbar, bulk, h('div', { class: 'foOrdersSplit' }, h('div', { class: 'foOrdersMain' }, h('p', { class: 'foHint foSeqHelp' }, 'Drag the handle, or use the arrow buttons, or Alt+↑/↓ on a focused entry, to reorder. Space selects an entry. Changes stay in this draft until you save.'), problems, list, empty, moreBtn), pickerHost), previewHost, live, bar);
  const stopDrag = enableDrag(list, { canDrop: ({ ids, parentId, index }) => dropVerdict(view(), ids, parentId, index), onDrop: ({ ids, parentId, index }) => moveTo(ids, parentId, index), say: (t) => { problem = t; announce(t); paintBar(); }, selected: () => [...selected] });
  paintAll();
  ensureNames();
  draft.refresh();

  return {
    el: root,
    isDirty: () => draft.isDirty(),
    // After a save of something else (another tab), the franchise was reloaded: this editor keeps working on its own draft.
    discard: async () => { await draft.discard(); },
    destroy: () => { destroyed = true; stopDrag(); clearTimeout(tTimer); },
    focusRow
  };
}
