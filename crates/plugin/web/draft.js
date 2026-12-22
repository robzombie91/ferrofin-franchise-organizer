// The draft of a franchise's viewing orders (Phase 9.2). A draft is an ordered list of operations (steps, each one undo/redo unit) over the franchise as the
// server stored it. Nothing about ordering or validity is decided here: every change is checked, applied and rendered by the server's own engine through the
// draft Preview endpoint, and Save sends the same operations in one atomic request. This module holds no DOM and is tested on its own (tests/web/draft.test.mjs).

// IDs are written the way the server writes them (32 hex digits, no dashes), so an ID chosen here is the same string when the server sends it back.
export const uuid = () => (globalThis.crypto?.randomUUID ? globalThis.crypto.randomUUID()
  : 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, (c) => { const r = (Math.random() * 16) | 0; return (c === 'x' ? r : (r & 3) | 8).toString(16); })).replace(/-/g, '');

// ---- reading the document model (the shape the Admin API returns)
export const flatten = (view) => (view?.Nodes || []).flatMap((n) => (n.type === 'group' ? [n, ...n.Children] : [n]));
export const findNode = (view, id) => flatten(view).find((n) => n.Id === id) || null;
export const parentOf = (view, id) => (view?.Nodes || []).find((n) => n.type === 'group' && n.Children.some((c) => c.Id === id)) || null;
export const indexOf = (view, id) => { const p = parentOf(view, id); return (p ? p.Children : view.Nodes).findIndex((n) => n.Id === id); };
export const sectionOverride = (view, nodeId, season = null) => view.SectionOverrides.find((o) => o.Key.NodeId === nodeId && (o.Key.SeasonNumber ?? null) === season) || null;
export const entryOverrides = (view, nodeId) => view.EntryOverrides.filter((o) => o.Key.NodeId === nodeId);
export const sourceOf = (franchise, sourceId) => franchise.Sources.find((s) => s.SourceId === sourceId) || null;
export const sourceItemOf = (franchise, node) => sourceOf(franchise, node.SourceId)?.ItemId || null;

// ---- episode ranges of season entries (FirstEpisode / LastEpisode; either end may be open). Mirrors ViewBrowser.RangeLabel and SeasonNode.Includes on the server.
const end = (v) => (v === null || v === undefined ? null : v);
export const isRanged = (node) => node?.type === 'season' && (end(node.FirstEpisode) !== null || end(node.LastEpisode) !== null);
export function rangeLabel(node) {
  const a = end(node?.FirstEpisode); const b = end(node?.LastEpisode);
  if (a === null && b === null) { return null; }
  if (a !== null && b !== null) { return a === b ? `Episode ${a}` : `Episodes ${a}\u2013${b}`; }
  return a !== null ? `Episodes ${a} onwards` : `Episodes up to ${b}`;
}
// Whether an episode number belongs to a season entry: the whole season holds everything; a range holds only numbered episodes inside it.
export const inRange = (node, episode) => !isRanged(node) || (episode !== null && episode !== undefined && (end(node.FirstEpisode) === null || episode >= node.FirstEpisode) && (end(node.LastEpisode) === null || episode <= node.LastEpisode));

// Why a split point cannot be used for a season entry, or null when it can. "after" is the last episode of the first part.
export function splitProblem(node, after) {
  if (node?.type !== 'season') { return 'Only a season entry can be split. Add the season on its own first.'; }
  if (!Number.isInteger(after) || after < 0) { return 'Enter the number of the last episode of the first part.'; }
  if (end(node.FirstEpisode) !== null && after < node.FirstEpisode) { return `This entry starts at episode ${node.FirstEpisode}; split after an episode from there on.`; }
  if (end(node.LastEpisode) !== null && after >= node.LastEpisode) { return `This entry ends at episode ${node.LastEpisode}; split before its last episode.`; }
  return null;
}

// The operations that split a season entry after an episode: the entry keeps the first part (and its name, number, position and visibility), a new entry for the rest
// goes right after it (seriesItemId: the library series the entry shows), and the date corrections and hidden episodes of the second part move with their episodes. One undo step. Pure: tested in tests/web/ranges.test.mjs.
export function splitOps(view, node, after, newId, seriesItemId) {
  const parent = parentOf(view, node.Id);
  const at = (parent ? parent.Children : view.Nodes).findIndex((n) => n.Id === node.Id);
  const moved = entryOverrides(view, node.Id).filter((o) => o.Key.Season === node.SeasonNumber && o.Key.Episode > after);
  return [
    { Op: 'setEpisodeRange', ViewId: view.Id, NodeId: node.Id, FirstEpisode: end(node.FirstEpisode), LastEpisode: after },
    { Op: 'addNode', ViewId: view.Id, NodeId: newId, Type: 'season', ItemId: seriesItemId, SeasonNumber: node.SeasonNumber, FirstEpisode: after + 1, LastEpisode: end(node.LastEpisode), Index: at + 1 },
    ...moved.flatMap((o) => [
      { Op: 'setEntryOverride', ViewId: view.Id, NodeId: newId, Season: o.Key.Season, Episode: o.Key.Episode, Date: o.Date ?? null, Hidden: !!o.Hidden },
      { Op: 'setEntryOverride', ViewId: view.Id, NodeId: node.Id, Season: o.Key.Season, Episode: o.Key.Episode, Date: null, Hidden: false }])
  ];
}

// The operations that replace a whole-series entry with one entry per season, in season order, where the series stood, so a season can then be split, moved or
// interleaved on its own. Each season keeps what the series entry said about it: its name, number, position and hidden flag, and its date corrections and hidden
// episodes. If the whole series was hidden, every season is. seasons: the numbered seasons, in order; ids: one new entry ID per season. One undo step. Pure.
export function seriesToSeasonsOps(view, node, seasons, ids, seriesItemId) {
  const parent = parentOf(view, node.Id);
  const at = (parent ? parent.Children : view.Nodes).findIndex((n) => n.Id === node.Id);
  const whole = sectionOverride(view, node.Id, null);
  const adds = []; const settings = [];
  seasons.forEach((number, i) => {
    const id = ids[i];
    adds.push({ Op: 'addNode', ViewId: view.Id, NodeId: id, Type: 'season', ItemId: seriesItemId, SeasonNumber: number, Index: at + i });
    const o = sectionOverride(view, node.Id, number);
    if (o || whole?.Hidden) {
      settings.push({ Op: 'setOverride', ViewId: view.Id, NodeId: id, SeasonNumber: null, DisplayName: o?.DisplayName ?? null, DisplayNumber: o?.DisplayNumber ?? null, Position: o?.Position ?? null, Hidden: !!o?.Hidden || !!whole?.Hidden });
    }
    for (const e of entryOverrides(view, node.Id).filter((x) => x.Key.Season === number)) {
      settings.push({ Op: 'setEntryOverride', ViewId: view.Id, NodeId: id, Season: number, Episode: e.Key.Episode, Date: e.Date ?? null, Hidden: !!e.Hidden });
    }
  });
  return [...adds, ...settings, { Op: 'removeNode', ViewId: view.Id, NodeId: node.Id }];
}

// "Hide" and friends replace a whole section override, so the other fields travel with it.
export const overrideOp = (view, nodeId, season, change) => {
  const o = sectionOverride(view, nodeId, season);
  return { Op: 'setOverride', ViewId: view.Id, NodeId: nodeId, SeasonNumber: season, DisplayName: o?.DisplayName ?? null, DisplayNumber: o?.DisplayNumber ?? null, Position: o?.Position ?? null, Hidden: !!o?.Hidden, ...change };
};

// The operations that move several entries together, keeping their document order, so that they end up as one block at `index` counted among the entries of the
// target parent that are NOT being moved. The server applies each operation to the list as it is at that moment (the entries not yet moved are still in it), so every
// index is worked out on a model of that list: the first entry goes right before the entry that should follow the block (or to the end), each later one right after
// the one before it. This is exact for any selection, direction and target (tests/web/moves.test.mjs checks every selection of a six-entry list at every position).
export function moveOps(view, ids, parentId, index) {
  const order = flatten(view).filter((n) => ids.includes(n.Id)).map((n) => n.Id); // document order
  const parent = parentId ? view.Nodes.find((n) => n.Id === parentId) : null;
  let list = (parent ? parent.Children : view.Nodes).map((n) => n.Id);
  const rest = list.filter((id) => !order.includes(id));
  const follower = index === null || index === undefined || index >= rest.length ? null : rest[Math.max(0, index)];
  const ops = [];
  let previous = null;
  for (const id of order) {
    list = list.filter((x) => x !== id);
    const at = previous !== null ? list.indexOf(previous) + 1 : follower !== null ? list.indexOf(follower) : list.length;
    list.splice(at, 0, id);
    ops.push({ Op: 'moveNode', ViewId: view.Id, NodeId: id, ParentGroupId: parentId ?? null, Index: at });
    previous = id;
  }
  return ops;
}

// What removing entries from a viewing order does. Mirrors the server (ViewEditor.RemoveNode, then WithoutUnusedSources): removing a group removes its entries too;
// a member (source) leaves the franchise only when no remaining entry of ANY order refers to it, as an entry or as the series an item is anchored to.
export function removalEffects(doc, viewId, ids) {
  const view = doc.Views.find((v) => v.Id === viewId);
  const removedIds = new Set(); const groups = [];
  for (const id of ids) {
    const n = findNode(view, id);
    if (!n) { continue; }
    removedIds.add(n.Id);
    if (n.type === 'group') { groups.push(n); n.Children.forEach((c) => removedIds.add(c.Id)); }
  }
  const gone = flatten(view).filter((n) => removedIds.has(n.Id));
  const sourcesOf = (n) => [n.SourceId, n.Anchor?.SourceId].filter(Boolean);
  const used = new Set();
  for (const v of doc.Views) { for (const n of flatten(v)) { if (v === view && removedIds.has(n.Id)) { continue; } sourcesOf(n).forEach((x) => used.add(x)); } }
  const leaving = [...new Set(gone.flatMap(sourcesOf))].filter((x) => !used.has(x));
  const customisations = view.SectionOverrides.filter((o) => removedIds.has(o.Key.NodeId)).length + view.EntryOverrides.filter((o) => removedIds.has(o.Key.NodeId)).length;
  return { removed: gone, entries: gone.filter((n) => n.type !== 'group'), groups, leaving, customisations };
}

// The operations that dissolve groups: their entries go to the top level, in their existing relative order, where the group stood; then the empty group is removed.
export function dissolveOps(view, groupIds) {
  let nodes = view.Nodes;
  const ops = [];
  for (const g of nodes.filter((n) => n.type === 'group' && groupIds.includes(n.Id))) {
    const kids = g.Children.map((c) => c.Id);
    const at = nodes.findIndex((n) => n.Id === g.Id);
    if (kids.length) { ops.push(...moveOps({ Id: view.Id, Nodes: nodes }, kids, null, at)); }
    ops.push({ Op: 'removeNode', ViewId: view.Id, NodeId: g.Id });
    nodes = [...nodes.slice(0, at), ...g.Children, ...nodes.slice(at + 1)];
  }
  return ops;
}

export function createDraft(api, initial, hooks = {}) {
  let base = initial;
  let steps = [];
  let cursor = 0;
  let result = null;            // the last structure preview: { Draft, Problems, Failures, Valid, ETag, Stale }
  let seq = 0;                  // answers older than the newest request are dropped
  let tseq = 0;
  // Everything that changes the draft (a change, undo, redo, discard, save, rebase) runs through this one queue, in the order it was asked for. A change is validated by the server
  // before it is accepted, so without it an undo, or a save, issued while a change is still being checked could be overtaken, and the late answer would put back a state
  // that had been undone or saved (L1). Saving waits for the changes made before it; changes made while it runs start from the saved version.
  let queue = Promise.resolve();
  const enqueue = (fn) => { const next = queue.then(fn, fn); queue = next.catch(() => {}); return next; };
  const changed = () => hooks.onChange?.();
  const ops = () => steps.slice(0, cursor).flatMap((s) => s.ops);
  const body = (extra) => ({ Operations: ops(), BaseETag: base.ETag, SkipInvalid: false, IncludeTimeline: false, ...extra });

  const refresh = async (extra) => {
    const mine = ++seq;
    let r;
    try { r = await api.preview(body(extra)); } catch (e) { if (mine === seq) { hooks.onError?.(e); } return null; }
    if (mine !== seq) { return null; }
    result = r;
    changed();
    return r;
  };

  const self = {
    get base() { return base; },
    get result() { return result; },
    get steps() { return steps.slice(0, cursor); },
    get doc() { return result?.Draft || base; },
    ops,
    isDirty: () => cursor > 0,
    canUndo: () => cursor > 0,
    canRedo: () => cursor < steps.length,
    undoLabel: () => (cursor > 0 ? steps[cursor - 1].label : ''),
    redoLabel: () => (cursor < steps.length ? steps[cursor].label : ''),
    // A step is accepted only if the server can apply it on top of everything before it; otherwise nothing changes and the reason is returned.
    push(label, newOps) {
      const run = async () => {
        const before = ops().length;
        const trial = [...steps.slice(0, cursor), { label, ops: newOps }];
        const mine = ++seq;
        let r;
        try { r = await api.preview({ ...body(), Operations: trial.flatMap((s) => s.ops) }); } catch (e) { hooks.onError?.(e); return { ok: false, message: 'The change could not be checked. Try again.' }; }
        const bad = r.Failures.find((f) => f.Index >= before) || r.Failures[0];
        if (bad || r.Problems.some((p) => p.Code === 'DocumentInvalid')) {
          return { ok: false, message: bad ? bad.Message : r.Problems.find((p) => p.Code === 'DocumentInvalid').Message };
        }
        steps = trial; cursor = trial.length;
        if (mine === seq) { result = r; changed(); } else { await refresh(); }
        return { ok: true };
      };
      return enqueue(run);
    },
    undo: () => enqueue(async () => { if (cursor > 0) { cursor--; changed(); await refresh(); } }),
    redo: () => enqueue(async () => { if (cursor < steps.length) { cursor++; changed(); await refresh(); } }),
    discard: () => enqueue(async () => { steps = []; cursor = 0; result = null; changed(); await refresh(); }),
    refresh: () => refresh(),
    // A page of the timeline of the draft, by the server's own engine. Only the newest request's answer is returned.
    async timeline({ viewId, order, startIndex = 0, limit = 50 }) {
      const mine = ++tseq;
      const r = await api.preview(body({ ViewId: viewId, Order: order || null, StartIndex: startIndex, Limit: limit, IncludeTimeline: true }));
      return mine === tseq ? r : null;
    },
    // Writes every step in one request. The result says whether it was saved, or why not (412: someone saved first, the draft is kept).
    save: () => enqueue(async () => {
      if (!cursor) { return { ok: true, empty: true }; }
      try {
        const saved = await api.save({ Operations: ops(), BaseETag: base.ETag }, base.ETag);
        base = saved.Franchise; steps = []; cursor = 0; result = null; changed();
        return { ok: true, saved };
      } catch (e) {
        if (e?.status === 412) { return { ok: false, conflict: true }; }
        return { ok: false, error: e };
      }
    }),
    // After a conflict: the franchise as it is stored now, with my steps replayed on top. Steps that no longer apply are reported, never dropped silently.
    rebase: (latest) => enqueue(async () => {
      base = latest;
      const r = await refresh({ SkipInvalid: true });
      return r ? { failures: r.Failures, steps: failedSteps(r.Failures) } : { failures: [], steps: [] };
    }),
    // Removes the steps that cannot be applied any more (after the administrator has seen them listed).
    dropFailed: () => enqueue(async () => {
      const bad = failedSteps(result?.Failures || []);
      steps = steps.filter((_, i) => !bad.some((b) => b.index === i)); cursor = Math.min(cursor, steps.length);
      changed();
      await refresh();
    })
  };

  function failedSteps(failures) {
    const out = [];
    let at = 0;
    steps.slice(0, cursor).forEach((s, index) => {
      const range = [at, at + s.ops.length - 1];
      at += s.ops.length;
      const hit = failures.filter((f) => f.Index >= range[0] && f.Index <= range[1]);
      if (hit.length) { out.push({ index, label: s.label, message: hit[0].Message }); }
    });
    return out;
  }
  return self;
}
