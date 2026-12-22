// The signed-in user's saved view of a franchise (Phase 9.2): which viewing order and which presentation mode. Since 0.6.1.0 also, per viewing mode, the layout (list or grid)
// and the entry the inline episode browser showed (both optional maps keyed by mode; a server or file without them reads as none). Kept on the server (per user, per franchise), so it follows
// the user across sessions and devices. Saved only when the user chooses something; what the page picks by itself (a default, a fallback) is never written.
//
// Concurrency is the server's. Every saved choice carries a revision counted by the server; a write or a reset names the revision it is based on (ifRev) and is refused with
// 409 and the current state when that is not the current one. No clock is compared, so tabs and devices with different clocks behave the same. Within a page, writes of one
// franchise go out one at a time and a change made while one is on its way is merged into the next. After a 409 the client adopts the server's state, drops what it still
// had waiting and does NOT retry: the choice that was accepted first stays, and the user can choose again (that write then carries the current revision).
// One exception (0.6.1.0), which keeps that rule: a refused write that holds only per-mode layouts and entries is sent once more on top of the current revision when the
// server's values for exactly those modes are still the ones this page last knew. Then nobody has chosen otherwise for them, and the refusal was caused by an unrelated
// field (another tab remembering its season, say); a newer choice of the same field is never overwritten.
// Tested on its own (tests/web/prefs.test.mjs).

export function createPrefs(request, hooks = {}) {
  const state = new Map(); // franchise -> { flying: Promise|null, pending: {viewId?, mode?, layouts?, entries?}|null, rev: number|null, known: {layouts, entries}, retries }
  const of = (id) => { let s = state.get(id); if (!s) { s = { flying: null, pending: null, rev: null, known: { layouts: {}, entries: {} }, retries: 0 }; state.set(id, s); } return s; };
  const path = (id) => `Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Preferences/${id}`;
  const shape = (p) => (p ? { viewId: p.ViewId || null, mode: p.Mode || null, stale: !!p.Stale, rev: p.Rev || 0, ...(p.Layouts ? { layouts: p.Layouts } : {}), ...(p.Entries ? { entries: p.Entries } : {}) } : null);
  const adopt = (s, p) => { if (p && typeof p.Rev === 'number') { s.rev = p.Rev; s.known = { layouts: { ...(p.Layouts || {}) }, entries: { ...(p.Entries || {}) } }; } };
  const MAPS = ['layouts', 'entries'];
  const mapsOnly = (c) => !c.viewId && !c.mode && MAPS.some((k) => c[k] && Object.keys(c[k]).length);
  // Nobody changed the modes this write touches since this page last knew them.
  const untouched = (c, known, current) => MAPS.every((k) => Object.keys(c[k] || {}).every((m) => (known[k][m] ?? null) === ((current?.[k === 'layouts' ? 'Layouts' : 'Entries'] || {})[m] ?? null)));
  const merge = (older, newer) => { const out = { ...(older || {}) }; for (const [k, v] of Object.entries(newer || {})) { out[k] = MAPS.includes(k) ? { ...(out[k] || {}), ...v } : v; } return out; };
  // The server's current state after a refusal (it is in the 409 body; if that could not be read, ask).
  const authoritative = async (id, e) => e?.state ?? await request('GET', path(id)).catch(() => null);

  const flush = (id, s) => {
    if (s.flying || !s.pending) { return s.flying; }
    const change = s.pending; s.pending = null;
    s.flying = (async () => {
      try {
        const r = await request('PUT', path(id), { ViewId: change.viewId ?? null, Mode: change.mode ?? null, Layouts: change.layouts ?? null, Entries: change.entries ?? null, IfRev: s.rev ?? 0 });
        adopt(s, r);
        s.retries = 0;
        return r;
      } catch (e) {
        if (e?.status === 409) {
          const current = await authoritative(id, e);
          const known = s.known;
          adopt(s, current);
          if (current && mapsOnly(change) && untouched(change, known, current) && s.retries < 2) {
            s.retries++;
            s.pending = merge(change, s.pending); // what the user chose after this write is newer and wins
            return null;
          }
          s.retries = 0;
          s.pending = null;   // what was still waiting was chosen against a revision that is gone: it is not applied on top of someone else's newer choice
          hooks.onConflict?.(id, shape(current));
        }
        return null;          // any other failure: the choice is just not remembered
      } finally { s.flying = null; if (s.pending) { flush(id, s); } }
    })();
    return s.flying;
  };

  return {
    // { viewId, mode, stale, rev } or null (nothing saved, or the server could not be asked). The revision is remembered for the writes that follow.
    async load(id) {
      const s = of(id);
      try {
        const p = await request('GET', path(id));
        if (!s.flying) { adopt(s, p); }
        if (!p || (!p.ViewId && !p.Mode && !p.Stale && !p.Layouts && !p.Entries)) { return null; }
        return shape(p);
      } catch { return null; }
    },
    revision: (id) => of(id).rev,
    // Remembers a choice. Any field may be given; the others keep their saved value. layouts and entries are maps by mode and merge with what is waiting (the newest value of a mode wins).
    save(id, change) {
      const s = of(id);
      const next = { ...(s.pending || {}) };
      for (const [k, v] of Object.entries(change)) { if (v) { next[k] = k === 'layouts' || k === 'entries' ? { ...(next[k] || {}), ...v } : v; } }
      s.pending = next;
      return (s.flying || Promise.resolve()).then(() => flush(id, s));
    },
    // "Reset saved view": forgets both. Anything still waiting to be written is dropped first. { ok, conflict, state }: after a conflict nothing was reset and state is what is saved now.
    async reset(id) {
      const s = of(id); s.pending = null;
      await s.flying;
      try {
        const r = await request('DELETE', `${path(id)}?ifRev=${s.rev ?? 0}`);
        adopt(s, r);
        return { ok: true };
      } catch (e) {
        if (e?.status === 409) {
          const current = await authoritative(id, e);
          adopt(s, current);   // the caller of reset says what happened (it has the user's attention); onConflict is for writes
          return { ok: false, conflict: true, state: shape(current) };
        }
        return { ok: false };
      }
    },
    idle: (id) => of(id).flying ?? Promise.resolve()
  };
}

// The inline episode viewer of a mode, shown or hidden (9.4.4): kept under "viewer.<mode>" in the layouts map. Only "collapsed" hides it; no value is the default, shown.
export const viewerOpen = (layouts, mode) => layouts?.['viewer.' + mode] !== 'collapsed';
// The change that remembers the user's choice of showing or hiding a mode's viewer.
export const viewerChange = (mode, open) => ({ layouts: { ['viewer.' + mode]: open ? 'expanded' : 'collapsed' } });
// Whether a mode offers the inline episode viewer at all, from the franchise's InlineViewer setting (T18): "disabled" nowhere, "seasons" only in Seasons and
// By series (flat, grouped); anything else (absent, "all", unknown) everywhere.
export const viewerAvailable = (setting, mode) => (setting === 'disabled' ? false : setting === 'seasons' ? mode === 'flat' || mode === 'grouped' : true);

// The uniform 16:9 look is the only look (D-059): stored "art.*" and "poster.*" layout keys are left in the store, never read and never rewritten by this client.
// Item types whose own artwork is a poster (2:3); the landscape art replaces it in a 16:9 card.
export const ART_TYPES = new Set(['Movie', 'Series', 'BoxSet', 'Season', 'Trailer']);
// The landscape image of such an item: a movie's first Backdrop, else its Thumb (T53); other types Thumb, else Backdrop; else null (the card keeps the poster, shown whole in 16:9).
export function landscapeOf(item) {
  if (!item || !ART_TYPES.has(item.Type)) { return null; }
  const thumb = item.ImageTags?.Thumb ? { id: item.Id, type: 'Thumb', tag: item.ImageTags.Thumb } : null;
  const back = item.BackdropImageTags?.[0] ? { id: item.Id, type: 'Backdrop', tag: item.BackdropImageTags[0] } : null;
  return item.Type === 'Movie' ? back || thumb : thumb || back;
}

// What to show: the URL's explicit choice, else the saved one when it is still valid, else the franchise's default (its first order) and the safe default mode.
export function effective({ views, params, saved, modes, fallbackMode = 'flat' }) {
  const wantedView = params.get('view');
  const wantedMode = params.get('mode');
  const viewOk = (id) => id && views.find((v) => v.Id === id);
  const view = viewOk(wantedView) || (wantedView ? null : viewOk(saved?.viewId)) || viewOk(wantedView) || views[0];
  const mode = modes.includes(wantedMode) ? wantedMode : (!wantedMode && modes.includes(saved?.mode) ? saved.mode : fallbackMode);
  return { view: view || views[0], mode, fromSaved: { view: !wantedView && !!viewOk(saved?.viewId), mode: !wantedMode && modes.includes(saved?.mode) } };
}
