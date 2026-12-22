// Date diagnostics and corrections (Phase 9.4.2): the Dates tab of the administration workspace. Diagnostics come from the server (Admin/Franchises/{id}/Dates), which
// builds the chronological timeline with the same engine users get and reports Jellyfin's dates, the date in use, file-name suggestions and advisory warnings.
// Corrections are ordinary entry date overrides (setEntryOverride), held in a draft (draft.js) with undo and redo, checked by the server, and written only by Save,
// atomically and with If-Match. Nothing here touches media, NFO files or Jellyfin's metadata. Dates are calendar days: never converted through a time zone.
import { h, plural, trapTab, icon as glyph } from './dom.js';
import { createDraft } from './draft.js';

const ADMIN = 'Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Admin/Franchises/';
const PAGE = 50;
const MAX_OPS = 1000;
const fill = (el, ...kids) => el.replaceChildren(...kids.flat().filter((k) => k !== null && k !== undefined && k !== false));
const icon = (name) => glyph(name, 'foWsIcon');

export const FILTERS = [
  ['all', 'All entries'], ['suspicious', 'Suspicious'], ['missing', 'Missing or invalid date'], ['inherited', 'Inherited date'], ['overridden', 'Your dates'],
  ['suggested', 'File-name suggestion'], ['review', 'File name needs review'], ['changed', 'Changed in this draft'], ['moved', 'Moves in Release Order'], ['uncorrectable', 'Cannot be corrected']
];
const SOURCE = { Jellyfin: 'Jellyfin', Override: 'your date', Inherited: 'inherited', None: 'no date' };

// ---- pure helpers (tests/web/dates.test.mjs)

// A calendar day typed as YYYY-MM-DD, checked as a real date without any time zone (2001-02-29 is refused).
export function isDay(text) {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text || '');
  if (!m) { return false; }
  const [y, mo, d] = [+m[1], +m[2], +m[3]];
  const t = new Date(Date.UTC(y, mo - 1, d));
  return y >= 1900 && y <= 2099 && t.getUTCFullYear() === y && t.getUTCMonth() === mo - 1 && t.getUTCDate() === d;
}

// The server's dates arrive as YYYY-MM-DD (DateOnly); an override is stored as that day at midnight, written like the viewing-order editor writes it.
export const day = (value) => (value ? String(value).slice(0, 10) : null);
export const dateOp = (viewId, m, date) => ({ Op: 'setEntryOverride', ViewId: viewId, NodeId: m.NodeId, Season: m.Season ?? null, Episode: m.Episode ?? null, Date: date ? `${date}T00:00:00.000Z` : null, Hidden: false });

// The operations of a bulk action over chosen entries, and what was left out and why. An entry that already has the administrator's own date is replaced only when
// `replace` is true (the caller asks first). action: 'suggest' (file-name dates), 'set' (one date for all), 'revert' (back to Jellyfin's date).
// `current(m)` is the entry's own date in the draft as it is now; by default the one the report gave, but the editor passes the draft document's, because a chosen
// entry kept across filters may have been changed by a later step.
export function plan(action, viewId, matches, { date = null, replace = false, current: currentOf = (m) => day(m.Override) } = {}) {
  const ops = []; const skipped = { uncorrectable: 0, overridden: 0, noSuggestion: 0, unchanged: 0 };
  for (const m of matches) {
    if (!m.Correctable) { skipped.uncorrectable++; continue; }
    const current = currentOf(m);
    if (action === 'revert') {
      if (current) { ops.push(dateOp(viewId, m, null)); } else { skipped.unchanged++; }
      continue;
    }
    const target = action === 'suggest' ? day(m.Suggested) : date;
    if (!target) { skipped.noSuggestion++; continue; }
    if (current === target) { skipped.unchanged++; continue; }
    if (current && !replace) { skipped.overridden++; continue; }
    ops.push(dateOp(viewId, m, target));
  }
  return { ops, skipped };
}

export function skippedText(s) {
  const parts = [];
  if (s.uncorrectable) { parts.push(`${plural(s.uncorrectable, 'entry', 'entries')} cannot be corrected`); }
  if (s.overridden) { parts.push(`${plural(s.overridden, 'entry', 'entries')} kept your own date`); }
  if (s.noSuggestion) { parts.push(`${plural(s.noSuggestion, 'entry', 'entries')} had no usable file-name date`); }
  if (s.unchanged) { parts.push(`${plural(s.unchanged, 'entry', 'entries')} already had that date`); }
  return parts.join('; ');
}

// The administrator's date for a match in a viewing order of a document (the draft's), by the override key the engine reads.
export function ownDate(view, m) {
  const o = (view?.EntryOverrides || []).find((x) => x.Key.NodeId === m.NodeId && (x.Key.Season ?? null) === (m.Season ?? null) && (x.Key.Episode ?? null) === (m.Episode ?? null));
  return o && o.Date ? day(o.Date) : null;
}

// A three-way question: replace existing dates, keep them, or cancel. Resolves 'replace', 'keep' or null.
function askReplace(count) {
  return new Promise((resolve) => {
    const opener = document.activeElement;
    const done = (v) => { bg.remove(); if (opener?.isConnected) { opener.focus(); } resolve(v); };
    const first = h('button', { type: 'button', class: 'emby-button raised', onclick: () => done('keep') }, 'Keep my dates');
    const bg = h('div', { class: 'foWsModal', role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Replace your own dates?', onkeydown: (e) => { if (e.key === 'Escape') { e.stopPropagation(); done(null); } else { trapTab(e, bg); } } },
      h('div', {}, h('h3', {}, 'Replace your own dates?'),
        h('p', {}, `${plural(count, 'of the chosen entries already has', 'of the chosen entries already have')} a date you set. Replace ${count === 1 ? 'it' : 'them'}, or change only the others?`),
        h('div', { class: 'foRowActions' }, first, h('button', { type: 'button', class: 'emby-button raised button-delete', onclick: () => done('replace') }, 'Replace them too'),
          h('button', { type: 'button', class: 'emby-button raised', onclick: () => done(null) }, 'Cancel'))));
    document.body.append(bg);
    first.focus();
  });
}

export function createDatesEditor({ franchiseId, detail, confirm, explain, notify, onSaved }) {
  const call = (method, path, body, etag) => ApiClient.ajax({ type: method, url: ApiClient.getUrl(path), dataType: 'json', contentType: 'application/json', headers: etag ? { 'If-Match': etag } : undefined, data: body === undefined ? undefined : JSON.stringify(body) });
  const draft = createDraft({
    preview: (b) => call('POST', `${ADMIN}${franchiseId}/Draft/Preview`, b),
    save: (b, etag) => call('POST', `${ADMIN}${franchiseId}/Draft`, b, etag)
  }, detail, { onChange: () => { paintBar(); load(); }, onError: () => { problem = 'The server could not check the draft. Your changes are kept; try again.'; paintBar(); } });

  let viewId = detail.Views[0]?.Id;
  const q = { filter: 'all', search: '', seriesId: null, season: null, start: 0 };
  let report = null;            // the last DateResponse
  let loading = false, error = null, problem = null, banner = null, busy = 0, seq = 0, destroyed = false;
  const selected = new Map();   // ItemId -> DateMatch (what a bulk action needs), kept across pages and filters

  const root = h('div', { class: 'foDates' });
  const live = h('div', { class: 'foWsSr', role: 'status', 'aria-live': 'polite' });
  const announce = (t) => { live.textContent = ''; setTimeout(() => { live.textContent = t; }, 30); };
  const bannerBox = h('div', {});
  const head = h('div', {});
  const cards = h('div', { class: 'foDtCards', role: 'group', 'aria-label': 'Date summary' });
  const controls = h('div', { class: 'foDtControls' });
  const bulk = h('div', { class: 'foDtBulk', role: 'toolbar', 'aria-label': 'Selected entries' });
  const state = h('div', { class: 'foDtState' });
  const table = h('div', { class: 'foDtTableWrap' });
  const pager = h('div', { class: 'foDtPager' });
  const bar = h('div', { class: 'foWsSavebar', role: 'region', 'aria-label': 'Unsaved date changes', hidden: true });
  // One date box for the editor's life: the bulk toolbar is repainted whenever a row is ticked, and a new box each time lost a date typed before the selection.
  const dateIn = h('input', { type: 'date', class: 'foInput foDtDate', 'aria-label': 'Date for the selected entries', min: '1900-01-01', max: '2099-12-31' });

  const view = () => draft.doc.Views.find((v) => v.Id === viewId) || draft.doc.Views[0];

  // ---- loading the report (the newest request wins)
  let timer = 0;
  function load(delay = 120) {
    clearTimeout(timer);
    timer = setTimeout(async () => {
      if (destroyed) { return; }
      const mine = ++seq; loading = true; error = null; paintState();
      try {
        const r = await call('POST', `${ADMIN}${franchiseId}/Dates`, { Operations: draft.ops(), ViewId: view().Id, Filter: q.filter, Search: q.search || null, SeriesId: q.seriesId, Season: q.season,
          StartIndex: q.start, Limit: PAGE, BaseETag: draft.base.ETag });
        if (mine !== seq || destroyed) { return; }
        report = r; loading = false;
        for (const m of r.Report.Matches) { if (selected.has(m.ItemId)) { selected.set(m.ItemId, m); } }   // keep what is known about chosen entries current
        if (r.Stale && draft.isDirty() && !banner) { banner = conflictBanner('Someone else saved this franchise while you were editing. You can keep editing; before saving, reapply your changes on the latest version.'); }
        paintAll();
      } catch (e) {
        if (mine !== seq || destroyed) { return; }
        loading = false; error = await explain(e); paintState();
      }
    }, delay);
  }

  // ---- a bulk action becomes one draft step
  async function act(action, date) {
    const chosen = [...selected.values()];
    if (!chosen.length) { return; }
    if (action === 'set' && !isDay(date)) { problem = 'Enter a real date (YYYY-MM-DD) first.'; paintBar(); return; }
    const current = (m) => ownDate(view(), m);
    let replace = false;
    if (action !== 'revert') {
      const target = (m) => (action === 'suggest' ? day(m.Suggested) : date);
      const own = chosen.filter((m) => m.Correctable && current(m) && target(m) && current(m) !== target(m)).length;
      if (own) { const answer = await askReplace(own); if (!answer) { return; } replace = answer === 'replace'; }
    }
    const { ops, skipped } = plan(action, view().Id, chosen, { date, replace, current });
    const note = skippedText(skipped);
    if (!ops.length) { problem = `Nothing to change${note ? `: ${note}` : ''}.`; paintBar(); announce(problem); return; }
    const waiting = draft.ops().length;
    if (waiting + ops.length > MAX_OPS) {
      problem = waiting
        ? `This would make ${ops.length} changes, but a draft holds at most ${MAX_OPS} and ${waiting} are waiting. Save first, then continue. Nothing was changed.`
        : `This would make ${ops.length} changes, but one Save holds at most ${MAX_OPS}. Choose fewer entries (for example one series or season at a time). Nothing was changed.`;
      paintBar(); announce(problem); return;
    }
    const label = action === 'suggest' ? `Use file-name dates (${plural(ops.length, 'entry', 'entries')})` : action === 'set' ? `Set ${date} (${plural(ops.length, 'entry', 'entries')})` : `Back to Jellyfin's date (${plural(ops.length, 'entry', 'entries')})`;
    busy++; paintBar();
    const r = await draft.push(label, ops).finally(() => { busy--; });
    problem = r.ok ? (note ? `Done. ${note}.` : null) : r.message;
    paintBar(); announce(r.ok ? `${label}. Not saved yet.` : r.message);
  }

  const save = async () => {
    busy++; paintBar();
    const r = await draft.save().finally(() => { busy--; });
    if (r.ok && r.empty) { paintAll(); return; }
    if (r.ok) { banner = { kind: 'ok', done: true, text: 'Dates saved. Release Order now uses these dates.' }; problem = null; selected.clear(); onSaved?.(r.saved); announce('Saved.'); }
    else if (r.conflict) { banner = conflictBanner(); announce('The franchise was changed by someone else. Your changes are kept.'); }
    else { problem = r.error ? await explain(r.error) : 'Saving failed. Your changes are kept.'; announce(problem); }
    paintAll(); load(0);
  };
  const cancel = async () => {
    if (!(await confirm({ title: 'Discard these date changes?', text: `${plural(draft.steps.length, 'change')} will be discarded. The saved dates stay as they are.`, ok: 'Discard changes' }))) { return; }
    await draft.discard(); banner = null; problem = null; announce('Changes discarded.'); paintAll();
  };
  const conflictBanner = (text) => ({ kind: 'conflict', text: text || 'This franchise was changed by someone else since you started. Nothing was saved and your changes are kept.', actions: [['Reapply my changes on the latest version', reapply], ['Discard my changes and reload', reload]] });
  const reapply = async () => {
    try {
      const latest = await call('GET', ADMIN + franchiseId);
      const r = await draft.rebase(latest);
      banner = r.steps.length
        ? { kind: 'conflict', text: `Loaded the latest version. ${plural(r.steps.length, 'of your changes', 'of your changes')} no longer apply:`, list: r.steps.map((s) => `${s.label} — ${s.message}`), actions: [['Drop those changes and keep the rest', async () => { await draft.dropFailed(); banner = { kind: 'ok', text: 'Dropped. Review the rest, then Save.' }; paintAll(); }]] }
        : { kind: 'ok', text: 'Loaded the latest version and reapplied your changes on top. Review them, then Save.' };
    } catch (e) { problem = await explain(e); }
    paintAll(); load(0);
  };
  const reload = async () => {
    try { const latest = await call('GET', ADMIN + franchiseId); await draft.discard(); await draft.rebase(latest); banner = { kind: 'ok', done: true, text: 'Loaded the latest version.' }; } catch (e) { problem = await explain(e); }
    paintAll(); load(0);
  };

  const setQuery = (change) => { Object.assign(q, change); if (!('start' in change)) { q.start = 0; } load(change.search !== undefined ? 300 : 0); paintControls(); paintCards(); };

  // ---- painting
  function paintHead() {
    const views = draft.doc.Views;
    fill(head, h('p', { class: 'foHint' }, 'Review dates for ', h('b', {}, 'Release Order'), ' in the selected view. Warnings are advisory: Jellyfin’s date may well be right. ',
      'A correction is your own sort date, kept in this franchise only. Jellyfin’s metadata, media and NFO files are never changed, and nothing is saved until you press Save.'),
    views.length > 1 ? h('label', { class: 'foDtView' }, 'Viewing order ', h('select', { class: 'foInput', 'aria-label': 'Viewing order', onchange: (e) => { viewId = e.target.value; selected.clear(); setQuery({ seriesId: null, season: null }); } },
      views.map((v) => h('option', { value: v.Id, selected: v.Id === view().Id }, v.Name + (v.Hidden ? ' (hidden from users)' : ''))))) : null);
  }
  function paintCards() {
    const s = report?.Report.Summary;
    const card = (filter, n, label, tone) => h('button', { type: 'button', class: `foDtCard ${tone || ''} ${q.filter === filter ? 'on' : ''}`, 'aria-pressed': String(q.filter === filter), onclick: () => setQuery({ filter }) },
      h('b', {}, s ? String(n) : '–'), h('span', {}, label));
    fill(cards, card('all', s?.Total, 'entries'), h('div', { class: 'foDtCard static' }, h('b', {}, s ? String(s.WithDate) : '–'), h('span', {}, 'with a Jellyfin date')),
      card('missing', (s?.Missing ?? 0) + (s?.Invalid ?? 0), 'missing or invalid', s && s.Missing + s.Invalid ? 'warn' : ''), card('inherited', s?.Inherited, 'inherited'),
      card('overridden', s?.Overridden, 'your dates'), card('suspicious', s?.Suspicious, 'suspicious', s?.Suspicious ? 'warn' : ''),
      card('suggested', s?.Suggestions, 'file-name suggestions', s?.Suggestions ? 'accent' : ''), card('review', s?.Review, 'file names to review'),
      draft.isDirty() ? card('changed', s?.Changed, 'changed in draft', 'accent') : null, draft.isDirty() ? card('moved', s?.Moved, 'move in Release Order', 'accent') : null);
  }
  function paintControls() {
    const series = report?.Report.Series || [];
    const chosen = series.find((x) => x.SeriesId === q.seriesId);
    const search = h('input', { type: 'search', class: 'foInput', placeholder: 'Search title, series, file name, S01E05', 'aria-label': 'Search entries', value: q.search,
      oninput: (e) => setQuery({ search: e.target.value }) });
    const keepFocus = document.activeElement?.closest?.('.foDtControls') ? document.activeElement.getAttribute('aria-label') : null;
    fill(controls, search,
      h('select', { class: 'foInput', 'aria-label': 'Filter', onchange: (e) => setQuery({ filter: e.target.value }) }, FILTERS.map(([k, t]) => h('option', { value: k, selected: q.filter === k }, t))),
      h('select', { class: 'foInput', 'aria-label': 'Series', onchange: (e) => setQuery({ seriesId: e.target.value || null, season: null }) }, h('option', { value: '' }, 'Every series'),
        series.map((x) => h('option', { value: x.SeriesId, selected: x.SeriesId === q.seriesId }, x.Name))),
      chosen ? h('select', { class: 'foInput', 'aria-label': 'Season', onchange: (e) => setQuery({ season: e.target.value === '' ? null : +e.target.value }) }, h('option', { value: '' }, 'Every season'),
        chosen.Seasons.map((n) => h('option', { value: n, selected: n === q.season }, n === 0 ? 'Specials' : n < 0 ? 'Unnumbered season' : `Season ${n}`))) : null);
    if (keepFocus) { const el = controls.querySelector(`[aria-label="${keepFocus}"]`); el?.focus(); if (el?.type === 'search') { el.setSelectionRange(el.value.length, el.value.length); } }
  }
  function paintBulk() {
    const r = report?.Report;
    const n = selected.size;
    const pageRows = r?.Rows || [];
    fill(bulk, h('span', { class: 'foWsChip', role: 'status' }, n ? `${plural(n, 'entry', 'entries')} selected` : 'Nothing selected'),
      h('button', { type: 'button', class: 'emby-button raised', disabled: !pageRows.length, onclick: () => { for (const x of pageRows) { selected.set(x.ItemId, match(x)); } paintAll(); } }, 'Select page'),
      h('button', { type: 'button', class: 'emby-button raised', disabled: !r?.Matches.length || loading, onclick: () => { for (const m of r.Matches) { selected.set(m.ItemId, m); } announce(`${plural(r.Matches.length, 'entry', 'entries')} selected.`); paintAll(); } },
        r ? `Select all ${r.Total} matching` : 'Select all matching'),
      h('button', { type: 'button', class: 'emby-button raised', disabled: !n, onclick: () => { selected.clear(); paintAll(); } }, 'Clear'),
      h('span', { class: 'foDtSep', 'aria-hidden': 'true' }),
      h('button', { type: 'button', class: 'emby-button raised button-submit', disabled: !n || busy > 0, onclick: () => act('suggest') }, icon('auto_fix_high'), ' Use file-name dates'),
      h('span', { class: 'foDtSet' }, dateIn, h('button', { type: 'button', class: 'emby-button raised', disabled: !n || busy > 0, onclick: () => act('set', dateIn.value) }, 'Set date')),
      h('button', { type: 'button', class: 'emby-button raised', disabled: !n || busy > 0, onclick: () => act('revert') }, icon('undo'), ' Back to Jellyfin’s date'),
      h('span', { class: 'foDtSep', 'aria-hidden': 'true' }),
      h('button', { type: 'button', class: 'emby-button raised', disabled: !draft.canUndo(), title: draft.undoLabel(), 'aria-label': `Undo${draft.canUndo() ? ': ' + draft.undoLabel() : ''}`, onclick: () => draft.undo().then(() => announce('Undone.')) }, icon('undo'), ' Undo'),
      h('button', { type: 'button', class: 'emby-button raised', disabled: !draft.canRedo(), title: draft.redoLabel(), 'aria-label': `Redo${draft.canRedo() ? ': ' + draft.redoLabel() : ''}`, onclick: () => draft.redo().then(() => announce('Redone.')) }, icon('redo'), ' Redo'));
  }
  const match = (x) => ({ ItemId: x.ItemId, NodeId: x.NodeId, Season: x.Kind === 'Episode' ? x.Season : null, Episode: x.Kind === 'Episode' ? x.OverrideEpisode : null, Suggested: x.Suggested, Override: x.Override, Correctable: x.Correctable });
  function paintState() {
    if (error) { fill(state, h('p', { class: 'foWarn', role: 'alert' }, error, ' ', h('button', { type: 'button', class: 'emby-button raised', onclick: () => load(0) }, 'Try again'))); return; }
    if (loading && !report) { fill(state, h('p', { class: 'foHint', role: 'status' }, 'Building the diagnostics…')); return; }
    fill(state, loading ? h('p', { class: 'foHint', role: 'status' }, 'Updating…') : null);
  }
  function paintTable() {
    const r = report?.Report;
    if (!r) { fill(table); return; }
    if (!r.Rows.length) { fill(table, h('p', { class: 'foHint foDtEmpty' }, r.Summary.Total ? 'No entry matches these filters.' : 'This view has no entries in Release Order.')); return; }
    const dirty = draft.isDirty();
    const allOnPage = r.Rows.every((x) => selected.has(x.ItemId));
    const row = (x) => {
      const on = selected.has(x.ItemId);
      const code = x.Kind === 'Episode' && x.Episode !== null && x.Episode !== undefined ? `S${x.Season}E${x.Episode}` : x.Type;
      const warn = x.Warnings.filter((w) => w.Level === 'warning'); const review = x.Warnings.filter((w) => w.Level !== 'warning');
      const was = dirty && (x.Changed || x.Moved);
      return h('tr', { class: `${on ? 'on' : ''} ${x.Changed ? 'foDtChanged' : ''}` },
        h('td', { class: 'foDtPick' }, h('input', { type: 'checkbox', checked: on, 'aria-label': `Select ${x.Name}`, onchange: (e) => { if (e.target.checked) { selected.set(x.ItemId, match(x)); } else { selected.delete(x.ItemId); } paintBulk(); e.target.closest('tr').classList.toggle('on', e.target.checked); } })),
        h('td', { class: 'foDtPos', 'data-label': 'Position' }, x.Moved && x.StoredPosition !== null && x.StoredPosition !== undefined ? h('span', { title: 'Saved position → position after Save' }, `${x.StoredPosition + 1} → `, h('b', {}, String(x.Position + 1))) : String(x.Position + 1)),
        h('td', { class: 'foDtEntry', 'data-label': 'Entry' }, h('b', {}, x.Name), h('small', {}, [x.Series, code].filter(Boolean).join(' · '))),
        h('td', { 'data-label': 'Jellyfin' }, x.Original ? h('span', { class: x.OriginalValid ? '' : 'foDtBad' }, day(x.Original)) : h('span', { class: 'foDtNone' }, 'none')),
        h('td', { 'data-label': 'In use' }, h('span', {}, day(x.Effective) || '—'), ' ', h('span', { class: `foWsChip ${x.Source === 'Override' ? 'ok' : x.Source === 'None' ? 'bad' : x.Source === 'Inherited' ? 'warn' : ''}` }, SOURCE[x.Source] || x.Source),
          was ? h('small', { class: 'foDtWas' }, `saved: ${day(x.StoredEffective) || 'no date'} (${SOURCE[x.StoredSource] || x.StoredSource})`) : null,
          !x.Correctable ? h('small', { class: 'foDtWas' }, `Cannot be corrected: ${x.NotCorrectable}`) : null),
        h('td', { class: 'foDtFile', 'data-label': 'File name' }, x.Suggested ? h('span', { class: x.Suggested !== x.Effective ? 'foDtSuggest' : '' }, day(x.Suggested)) : x.FileDate !== 'None' ? h('span', { class: 'foWsChip warn' }, x.FileDate.toLowerCase()) : h('span', { class: 'foDtNone' }, '—'),
          x.FileName ? h('small', { title: x.FileName }, x.FileName) : null),
        h('td', { class: 'foDtNotes', 'data-label': 'Notes' }, x.Warnings.length ? h('details', {}, h('summary', { 'aria-label': `${plural(warn.length, 'warning')}, ${plural(review.length, 'note')}` },
          warn.length ? h('span', { class: 'foDtWarn' }, icon('warning'), String(warn.length)) : null, review.length ? h('span', { class: 'foDtReview' }, icon('help_outline'), String(review.length)) : null),
          h('ul', {}, x.Warnings.map((w) => h('li', { class: w.Level }, w.Message)))) : h('span', { class: 'foDtNone' }, '—')));
    };
    fill(table, h('table', { class: 'foDtTable' },
      h('caption', { class: 'foWsSr' }, 'Entries in Release Order'),
      h('thead', {}, h('tr', {}, h('th', { scope: 'col' }, h('input', { type: 'checkbox', checked: allOnPage, 'aria-label': 'Select every entry on this page', onchange: (e) => { for (const x of r.Rows) { if (e.target.checked) { selected.set(x.ItemId, match(x)); } else { selected.delete(x.ItemId); } } paintAll(); } })),
        ['#', 'Entry', 'Jellyfin date', 'Date in use', 'File name', 'Notes'].map((t) => h('th', { scope: 'col' }, t)))),
      h('tbody', {}, r.Rows.map(row))));
  }
  function paintPager() {
    const r = report?.Report;
    if (!r || r.Total <= PAGE) { fill(pager, r && r.Total ? h('span', { class: 'foHint' }, plural(r.Total, 'entry', 'entries')) : null); return; }
    const end = Math.min(r.Total, q.start + PAGE);
    fill(pager, h('button', { type: 'button', class: 'emby-button raised', disabled: q.start === 0, onclick: () => setQuery({ start: Math.max(0, q.start - PAGE) }) }, icon('chevron_left'), ' Previous'),
      h('span', { class: 'foHint', role: 'status' }, `${q.start + 1}–${end} of ${r.Total}`),
      h('button', { type: 'button', class: 'emby-button raised', disabled: end >= r.Total, onclick: () => setQuery({ start: q.start + PAGE }) }, 'Next ', icon('chevron_right')));
  }
  function paintBar() {
    const dirty = draft.isDirty();
    const s = report?.Report.Summary;
    bar.hidden = !dirty && !problem;
    fill(bar, dirty ? h('span', { class: 'foWsChip warn' }, icon('edit'), ` Unsaved: ${plural(draft.steps.length, 'change')}`) : null,
      dirty && s ? h('span', { class: 'foHint' }, `${plural(s.Changed, 'entry', 'entries')} change date, ${plural(s.Moved, 'entry', 'entries')} move.`) : null,
      dirty ? h('button', { type: 'button', class: 'emby-button raised', onclick: () => setQuery({ filter: 'changed' }) }, 'Review changes') : null,
      h('span', { class: 'foHint foWsNeeds', role: 'status' }, problem || (busy ? 'Checking…' : '')), h('span', { style: 'flex:1' }),
      dirty ? h('button', { type: 'button', class: 'emby-button raised', onclick: cancel }, 'Cancel') : null,
      dirty ? h('button', { type: 'button', class: 'emby-button raised button-submit', disabled: busy > 0, onclick: save }, 'Save dates') : null);
    notify?.();
  }
  const paintBanner = () => {
    const b = banner;
    fill(bannerBox, b ? h('div', { class: `foWsBanner ${b.kind}`, role: b.kind === 'conflict' ? 'alert' : 'status' }, b.text, b.list ? h('ul', {}, b.list.map((t) => h('li', {}, t))) : null,
      ...(b.actions || []).flatMap(([t, fn]) => [' ', h('button', { type: 'button', class: 'emby-button raised', onclick: fn }, t)])) : null);
  };
  function paintAll() {
    if (banner?.done && draft.isDirty()) { banner = null; }
    paintHead(); paintBanner(); paintCards(); paintControls(); paintBulk(); paintState(); paintTable(); paintPager(); paintBar();
  }

  root.addEventListener('keydown', (e) => {
    const typing = /^(INPUT|TEXTAREA|SELECT)$/.test(e.target.tagName) && e.target.type !== 'checkbox';
    if ((e.ctrlKey || e.metaKey) && !typing) {
      const k = e.key.toLowerCase();
      if (k === 'z' && !e.shiftKey) { e.preventDefault(); draft.undo().then(() => announce('Undone.')); }
      else if ((k === 'z' && e.shiftKey) || k === 'y') { e.preventDefault(); draft.redo().then(() => announce('Redone.')); }
      else if (k === 's' && draft.isDirty()) { e.preventDefault(); save(); }
    }
  });
  root.append(head, bannerBox, cards, controls, bulk, state, table, pager, live, bar);
  paintAll();
  load(0);

  return { el: root, isDirty: () => draft.isDirty(), destroy: () => { destroyed = true; clearTimeout(timer); } };
}
