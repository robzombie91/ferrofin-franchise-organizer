// Franchise workspace (1.0.0.5): the franchise list, one franchise's header, its tabs and their cards. Settings, order drafts and date corrections have separate
// versioned saves. The layout follows the page's size tier (layout.js, admin.css): compact shows the list or the franchise with a Back button; medium shows the
// franchise with a switcher for the list; wide puts the list beside it; extra wide adds a side column with a preview, the franchise at a glance and quick links.
import { shrink } from './ferrofin.js';
import { BROWSE_MODES as MODE_LIST, h, toast, plural, artworkImage } from './dom.js';
import { ADMIN, api, explain, dash, btn, chip, svg, switchRow, pills, field, card, sheet, confirmDialog, thumb, timeText } from './adminkit.js';
import { contentTab } from './content.js';
import { changedText, libraryPills, VIEWERS } from './settings.js';

const FR = ADMIN + 'Franchises';
const TABS = [['overview', 'General'], ['members', 'Content'], ['orders', 'Viewing orders'], ['appearance', 'Appearance'], ['advanced', 'Maintenance']];
const STATUS = { ok: 'In sync', warn: 'Needs attention', bad: 'Source missing' };
const KEY = 'foWorkspace';
const TYPES = ['image/jpeg', 'image/png', 'image/webp'];
const MAX_BYTES = 20 * 1024 * 1024; // of the original: what is sent is made smaller
const RATIO = { poster: 2 / 3, backdrop: 16 / 9 };
const megabytes = (n) => (n >= 1024 * 1024 ? `${(n / 1024 / 1024).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1024))} KB`);
export const SORTS = [['name', 'A–Z'], ['size', 'Most sources'], ['attention', 'Needs attention first']];

// Build the complete membership list expected by PUT. Never resolve an unchanged member again by item ID.
export function definitionUpdate(doc, { name = doc.Name, sourceId, itemId }) {
  const Sources = doc.Sources.map((s) => ({ SourceId: s.SourceId }));
  if (itemId && doc.Sources.some((s) => s.ItemId && dash(s.ItemId) === dash(itemId))) { return null; }
  if (sourceId) {
    const index = Sources.findIndex((s) => s.SourceId === sourceId);
    if (index < 0) { return null; }
    if (itemId) { Sources[index].ItemId = itemId; } else { Sources.splice(index, 1); }
  } else if (itemId) { Sources.push({ ItemId: itemId }); }
  return Sources.length && Sources.length <= 100 ? { Name: name, Sources } : null;
}

// Whether a click on a link takes the administrator away from this page (a plain left click on a link to another page). A link that opens elsewhere (new tab or
// window, download, modified click) or only moves within the page does not. Pure: tested in tests/web/workspace.test.mjs.
export function leavesPage(event, link, here) {
  if (!link || event.defaultPrevented || event.button !== 0 || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) { return false; }
  const target = link.getAttribute('target');
  if ((target && target !== '_self') || link.hasAttribute('download')) { return false; }
  const href = link.getAttribute('href');
  if (!href || href === '#' || href.startsWith('javascript:')) { return false; }
  return href !== here;
}

// The franchises the list shows: matching the search, the filter (all, or only those that need attention) and in the chosen order. Pure.
export function visibleFranchises(list, { text = '', filter = 'all', sort = 'name' } = {}) {
  const t = text.trim().toLowerCase();
  const rank = { bad: 0, warn: 1, ok: 2 };
  const shown = list.filter((f) => (!t || f.Name.toLowerCase().includes(t)) && (filter !== 'attention' || f.Status !== 'ok'));
  const byName = (a, b) => a.Name.localeCompare(b.Name, undefined, { sensitivity: 'base' });
  if (sort === 'size') { return shown.sort((a, b) => b.Sources - a.Sources || byName(a, b)); }
  if (sort === 'attention') { return shown.sort((a, b) => (rank[a.Status] ?? 3) - (rank[b.Status] ?? 3) || byName(a, b)); }
  return shown.sort(byName);
}

// Which parts of the settings draft changed, in words, for the save bar. Pure.
export function presentationChanges(d, base) {
  const parts = [['description', ['description']], ['library card', ['showInLibrary']], ['hidden originals', ['hideOriginals']], ['card libraries', ['libs']],
    ['sort name', ['sortName']], ['poster', ['posterMode', 'poster', 'posterUpload']], ['backdrop', ['backdropMode', 'backdrop', 'backdropUpload']],
    ['viewing modes', ['hiddenModes']], ['default mode', ['defaultMode']], ['inline viewer', ['inlineViewer']]];
  return parts.filter(([, keys]) => keys.some((k) => JSON.stringify(d[k]) !== JSON.stringify(base[k]))).map(([label]) => label);
}

// The line under a franchise in the list. Pure.
export function franchiseLine(f) {
  const bits = [plural(f.Sources, 'source')];
  if (f.Unresolved) { bits.push(`${f.Unresolved} to review`); } else if (f.Views) { bits.push(plural(f.Views, 'order')); }
  return bits.join(' · ');
}

export async function open(ctx) {
  const { container } = ctx;
  const shell = ctx.shell || { size: () => 'wide', onSize: () => () => {}, say: () => {}, notice: () => {}, setView: () => {}, libs: async () => [], status: () => null, refreshStatus: () => {} };
  let list = [], libs = [], selected = null, tab = 'overview', filter = { text: '', filter: 'all', sort: 'name' }, banner = null, view = 'detail';
  let detail = null, presentation = null, draft = null, base = null, names = {};
  // Pending (unsaved) uploads: a local preview and the server's staging token per slot. Nothing changes server-side until Save.
  let previews = {}, uploading = null;
  const dropPreviews = () => { for (const p of Object.values(previews)) { URL.revokeObjectURL(p.url); } previews = {}; };
  const saved = (() => { try { return JSON.parse(sessionStorage.getItem(KEY) || '{}'); } catch { return {}; } })();
  selected = saved.id || null;
  tab = TABS.some((t) => t[0] === saved.tab) ? saved.tab : 'overview';
  filter.sort = SORTS.some(([k]) => k === saved.sort) ? saved.sort : 'name';
  let showDates = saved.tab === 'dates' || !!saved.showDates;
  if (saved.tab === 'dates') { tab = 'orders'; }
  // On a phone the page opens on the list unless the administrator was in a franchise a moment ago.
  view = saved.view === 'list' || !saved.id ? 'list' : 'detail';
  const isDirty = () => !!draft && JSON.stringify(draft) !== base;
  // General and Appearance share a settings draft. Orders and dates each have their own Save.
  const anyDirty = () => isDirty() || !!ordersEd?.isDirty() || !!datesEd?.isDirty();
  let ordersEd = null, ordersFor = null, ordersLoading = null;
  const dropOrders = () => { ordersEd?.destroy(); ordersEd = null; ordersFor = null; };
  let datesEd = null, datesFor = null, datesLoading = null;
  const dropDates = () => { datesEd?.destroy(); datesEd = null; datesFor = null; };
  // The collection metadata card acts at once and has no draft; it is kept per franchise so tab switches do not reload it.
  let metaEd = null, metaFor = null, metaLoading = null;
  const dropMeta = () => { metaEd?.destroy(); metaEd = null; metaFor = null; };
  const remember = () => { try { sessionStorage.setItem(KEY, JSON.stringify({ id: selected, tab, showDates, sort: filter.sort, view })); } catch { /* private mode */ } };
  const say = shell.say;
  const size = () => shell.size();
  const setView = (v) => { view = v; shell.setView(v); remember(); };
  // A drawing failure must not leave an empty page: show the franchise names on their own, with the reason.
  const safeDraw = () => {
    try { draw(); } catch (e) {
      console.error('Franchise Organizer: the workspace could not be drawn', e);
      container.replaceChildren(h('p', { class: 'foWarning' }, `The franchise could not be shown: ${e.message}`), h('ul', {}, list.map((f) => h('li', {}, f.Name))));
    }
  };
  const fail = async (e) => { banner = { kind: 'fail', text: await explain(e) }; safeDraw(); };

  const loadList = async () => {
    list = await api('GET', FR + '/Summaries');
    if (!list.some((f) => f.Id === selected)) { selected = list[0]?.Id || null; }
  };
  const loadOne = async () => {
    detail = presentation = draft = base = null; dropPreviews();
    if (ordersEd && (ordersFor !== selected || !ordersEd.isDirty())) { dropOrders(); }
    if (datesEd && (datesFor !== selected || !datesEd.isDirty())) { dropDates(); }
    dropMeta();
    if (!selected) { return; }
    [detail, presentation] = await Promise.all([api('GET', `${FR}/${selected}`), api('GET', `${FR}/${selected}/Presentation`)]);
    const ids = [...new Set(detail.Sources.map((s) => s.ItemId).filter(Boolean))];
    names = {};
    if (ids.length) {
      const r = await ApiClient.getItems(ApiClient.getCurrentUserId(), { Ids: ids.join(','), Fields: 'ProductionYear' });
      for (const i of r.Items) { names[dash(i.Id)] = i; }
    }
    draft = draftOf(presentation);
    base = JSON.stringify(draft);
  };
  const draftOf = (p) => ({
    showInLibrary: p.ShowInLibrary, hideOriginals: p.HideOriginals, description: p.Description || '', sortName: p.SortName || '',
    posterMode: p.PosterMode || 'auto', poster: p.PosterItemId ? dash(p.PosterItemId) : '', posterUpload: '',
    backdropMode: p.BackdropMode || 'auto', backdrop: p.BackdropItemId ? dash(p.BackdropItemId) : '', backdropUpload: '',
    libs: (p.DisplayLibraryIds || []).map(dash), hiddenModes: [...(p.HiddenModes || [])], defaultMode: p.DefaultMode || '', inlineViewer: p.InlineViewer || 'all' });
  // Another administrator (or tab) changed the presentation settings first: fetch the latest, keep every field I changed, take the server's value for the rest.
  const reapply = async () => {
    try {
      const fresh = await api('GET', `${FR}/${selected}/Presentation`);
      const old = JSON.parse(base); const server = draftOf(fresh);
      const merged = {};
      for (const k of Object.keys(server)) { merged[k] = JSON.stringify(draft[k]) !== JSON.stringify(old[k]) ? draft[k] : server[k]; }
      presentation = fresh; draft = merged; base = JSON.stringify(server);
      banner = { kind: 'ok', text: 'Loaded the latest settings and kept your changes on top. Review them, then Save.' };
    } catch (e) { await fail(e); return; }
    draw();
  };
  const recheck = async () => {
    try { const r = await api('POST', ADMIN + 'Franchises/Settings/Recheck'); banner = r.Problem ? { kind: 'fail', text: r.Problem } : { kind: 'ok', text: 'The settings file is readable again.' }; await loadOne(); } catch (e) { await fail(e); return; }
    draw();
  };
  const reload = async () => {
    try {
      const [found] = await Promise.all([libs.length ? libs : shell.libs(), loadList()]);
      if (!libs.length) { libs = found || []; }
      await loadOne();
    } catch (e) { fail(e); return; }
    safeDraw();
  };

  const choose = async (id) => {
    if (id === selected) { setView('detail'); draw(); return; }
    if (anyDirty() && !(await confirmDialog({ title: 'Discard unsaved changes?', text: `You have unsaved changes in “${detail.Name}”. Leave without saving?`, ok: 'Discard and switch' }))) { return; }
    selected = id; banner = null; view = 'detail'; remember(); shell.setView('detail');
    dropOrders(); dropDates();
    await reload();
    container.querySelector('.foAdmHead h2')?.focus({ preventScroll: true });
  };

  const save = async () => {
    // A save always carries the version it was based on (If-Match). Without one the settings were never read, so reload instead of guessing.
    if (!presentation?.Version) { banner = { kind: 'fail', text: 'These settings were not loaded completely. Reload and try again.' }; draw(); return; }
    const d = draft; const was = JSON.parse(base); const changed = (k) => JSON.stringify(d[k]) !== JSON.stringify(was[k]);
    // Only what changed travels (the two switches are always sent: they are required, and the version check protects against overwriting others).
    const body = { ShowInLibrary: d.showInLibrary, HideOriginals: d.hideOriginals && d.showInLibrary };
    if (changed('description')) { body.Description = d.description.trim(); }
    if (changed('sortName')) { body.SortName = d.sortName.trim(); }
    if (changed('hiddenModes') || changed('defaultMode')) { body.HiddenModes = d.hiddenModes; body.DefaultMode = d.defaultMode; }
    if (changed('inlineViewer')) { body.InlineViewer = d.inlineViewer; }
    if (changed('libs')) { body.DisplayLibraryIds = libs.filter((l) => d.libs.includes(dash(l.ItemId))).map((l) => l.ItemId); }
    // Each slot is its own choice: automatic, a franchise member, or an uploaded image (the staging token, or "custom" alone to keep the stored one).
    for (const slot of ['poster', 'backdrop']) {
      if (!(changed(slot + 'Mode') || changed(slot) || d[slot + 'Upload'])) { continue; }
      const name = slot[0].toUpperCase() + slot.slice(1);
      body[name + 'Mode'] = d[slot + 'Mode'];
      if (d[slot + 'Mode'] === 'member') { body[name + 'ItemId'] = d[slot]; }
      if (d[slot + 'Mode'] === 'custom' && d[slot + 'Upload']) { body[name + 'Upload'] = d[slot + 'Upload']; }
    }
    try {
      const result = await api('PUT', `${FR}/${selected}/Presentation`, body, presentation.Version);
      banner = { kind: 'ok', text: result.Warning ? `Saved. ${result.Warning}` : 'Saved.' };
      say('Saved.');
      await loadList(); await loadOne();
    } catch (e) {
      if (e && e.status === 412) {
        banner = { kind: 'conflict', text: 'These settings were changed elsewhere since you opened them. Nothing was saved and your changes are kept.',
          actions: [['Load latest and keep my changes', reapply], ['Discard my changes and reload', async () => { banner = null; await loadOne(); draw(); }]] };
        say('Save refused: the settings changed elsewhere.'); draw();
      } else {
        // A refused write (409) can mean the settings file became unreadable while this page was open: learn that now, keep the draft, disable Save and show the banner.
        let known = false;
        if (e && e.status === 409) { try { const latest = await api('GET', `${FR}/${selected}/Presentation`); if (latest?.SettingsProblem) { presentation.SettingsProblem = latest.SettingsProblem; known = true; } } catch { /* the message below still explains */ } }
        if (known) { banner = null; draw(); } else { await fail(e); } // the settings-problem banner already says it; never the same text twice
      }
      return;
    }
    draw();
  };

  // ---- helpers shared by the tabs
  const sources = () => detail.Sources;
  const nameOf = (s) => (s.ItemId && names[dash(s.ItemId)]?.Name) || s.Reference?.Title || '(missing item)';
  const summary = () => list.find((f) => f.Id === selected);
  const libName = (id) => libs.find((l) => dash(l.ItemId) === dash(id))?.Name || 'a library that no longer exists';
  const canEdit = () => {
    if (!anyDirty() && !uploading) { return true; }
    banner = { kind: 'fail', text: 'Save or cancel pending changes before editing the franchise name or sources.' };
    draw(); return false;
  };
  const commitDefinition = async (doc, change, message) => {
    if (doc !== detail) { banner = { kind: 'fail', text: 'Franchise changed. Review the current members before retrying.' }; draw(); return; }
    if (!canEdit()) { return; }
    const body = definitionUpdate(doc, change);
    if (!body || !doc.ETag) { banner = { kind: 'fail', text: 'Invalid or duplicate source. Check the current members and try again.' }; draw(); return; }
    container.inert = true;
    try {
      const result = await api('PUT', `${FR}/${doc.Id}`, body, doc.ETag);
      const projection = result.Projection;
      banner = projection && projection.Status !== 'InSync'
        ? { kind: 'warn', text: `${message} Collection status: ${projection.Status}. ${projection.Detail || ''}` }
        : { kind: 'ok', text: message };
      say(message); await reload();
    } catch (e) {
      if (e?.status === 412) {
        banner = { kind: 'fail', text: 'Another administrator saved first. The latest version has been loaded. Review it before retrying.' };
        await reload();
      } else { await fail(e); }
    } finally { container.inert = false; }
  };
  const rename = () => {
    if (!canEdit()) { return; }
    const doc = detail;
    const input = h('input', { type: 'text', value: doc.Name, class: 'foAdmInput', 'aria-label': 'Franchise name', required: true, maxlength: 200 });
    const s = sheet('Rename franchise', (close) => [h('form', { onsubmit: (e) => {
      e.preventDefault();
      const name = input.value.trim();
      if (!name) { input.focus(); return; }
      close();
      if (name !== doc.Name) { commitDefinition(doc, { name }, 'Franchise renamed.'); }
    } }, field('Name', input), h('div', { class: 'foAdmActions' }, btn('Cancel', () => close()), btn('Save name', null, { kind: 'primary', type: 'submit' })))]);
    input.focus(); input.select();
    return s;
  };
  const syncOne = async () => {
    if (!canEdit()) { return; }
    try { await api('POST', `${FR}/${selected}/Sync`, undefined, undefined, 'text'); banner = { kind: 'ok', text: 'Collection sync requested.' }; await loadList(); await loadOne(); shell.refreshStatus(); draw(); } catch (e) { fail(e); }
  };

  // ---- tabs
  // The visual viewing-order editor (orders.js). One editor per franchise, kept while the user visits other tabs, so its draft, its search and its picker survive.
  const orders = () => {
    const host = h('div', { class: 'foOrdersHost' });
    const id = selected;
    if (ordersEd && ordersFor === id) { host.append(ordersEd.el); return host; }
    host.append(h('p', {}, 'Loading the editor…'));
    (ordersLoading ||= import('./orders.js')).then((m) => {
      if (selected !== id) { return; }
      if (!ordersEd || ordersFor !== id) {
        ordersFor = id;
        ordersEd = m.createOrdersEditor({ franchiseId: id, detail, names, confirm: confirmDialog, say, explain,
          notify: () => bar(),
          onSaved: (saved) => { detail = saved.Franchise; if (datesEd && !datesEd.isDirty()) { dropDates(); } loadList().then(() => draw(true)).catch(() => {}); } });
      }
      host.replaceChildren(ordersEd.el);
    }).catch(() => { ordersLoading = null; host.replaceChildren(h('p', { class: 'foWarn' }, 'The editor could not be loaded.')); });
    return host;
  };
  const dates = () => {
    const host = h('div', { class: 'foOrdersHost' });
    const id = selected;
    if (datesEd && datesFor === id) { host.append(datesEd.el); return host; }
    host.append(h('p', { role: 'status' }, 'Loading the date diagnostics…'));
    (datesLoading ||= import('./dates.js')).then((m) => {
      if (selected !== id) { return; }
      if (!datesEd || datesFor !== id) {
        datesFor = id;
        datesEd = m.createDatesEditor({ franchiseId: id, detail, confirm: confirmDialog, explain,
          notify: () => bar(),
          onSaved: (saved) => { detail = saved.Franchise; if (ordersEd && !ordersEd.isDirty()) { dropOrders(); } loadList().then(() => draw(true)).catch(() => {}); } });
      }
      host.replaceChildren(datesEd.el);
    }).catch(() => { datesLoading = null; host.replaceChildren(h('p', { class: 'foWarn', role: 'alert' }, 'The date diagnostics could not be loaded.')); });
    return host;
  };
  // Loaded only when used, like the date editor, so it can never stop the workspace from drawing.
  const collectionMeta = () => {
    const host = h('div', { class: 'foCmHost span' });
    const id = selected;
    if (metaEd && metaFor === id) { metaEd.refresh(); host.append(metaEd.el); return host; }
    host.append(card('Collection metadata', 'Loading…'));
    (metaLoading ||= import('./collection.js')).then((m) => {
      if (selected !== id) { return; }
      if (!metaEd || metaFor !== id) {
        metaFor = id;
        metaEd = m.createCollectionMetadata({ franchiseId: id, api, explain, confirm: confirmDialog, presentation: () => presentation,
          onChanged: (text) => { say(text); loadList().then(() => draw(true)).catch(() => {}); } });
      }
      host.replaceChildren(metaEd.el);
    }).catch(() => { metaLoading = null; host.replaceChildren(h('p', { class: 'foWarn', role: 'alert' }, 'The collection metadata tools could not be loaded.')); });
    return host;
  };
  const orderTools = () => {
    const switchTo = (datesMode) => { showDates = datesMode; remember(); draw(); };
    return h('div', { class: 'foOrderTools' },
      h('div', { class: 'foAdmPills', role: 'group', 'aria-label': 'Order tools' },
        h('button', { type: 'button', class: 'foAdmPill', 'aria-pressed': String(!showDates), onclick: () => switchTo(false) }, 'Order editor', ordersEd?.isDirty() ? ' • Unsaved' : ''),
        h('button', { type: 'button', class: 'foAdmPill', 'aria-pressed': String(showDates), onclick: () => switchTo(true) }, 'Date diagnostics', datesEd?.isDirty() ? ' • Unsaved' : '')),
      showDates ? dates() : orders());
  };

  // At a glance: counts, sync state, the collection's match. Shown in the side column on a large monitor, else at the end of General.
  const glance = () => {
    const s = summary();
    const report = shell.status()?.Report;
    const counts = [[s.Series, 'series', 'series'], [s.Movies, 'movie', 'movies'], [s.Episodes, 'episode', 'episodes'], [s.Views, 'order', 'orders'], [s.Unresolved, 'to review', 'to review']]
      .filter(([n, one]) => n > 0 || one === 'order');
    return card('At a glance', null,
      h('div', { class: 'foAdmStats' }, counts.map(([n, one, many]) => h('div', {}, h('b', {}, String(n)), h('span', {}, n === 1 ? one : many)))),
      h('p', { class: 'foAdmHint' }, s.Unresolved ? `${plural(s.Unresolved, 'source')} missing or awaiting approval (Content tab).` : 'Every source is in the library.'),
      h('p', { class: 'foAdmHint' }, report?.CompletedAt ? `Last synced ${timeText(report.CompletedAt)}.` : 'Not synced yet.'),
      h('p', { class: 'foAdmHint' }, 'Card ', s.ShowInLibrary ? (s.DisplayLibraryIds.length ? `in ${s.DisplayLibraryIds.map(libName).join(', ')}` : 'shown automatically') : 'not shown', '; originals ', s.HideOriginals ? 'hidden.' : 'visible.'),
      presentation.Warning ? h('p', { class: 'foWarning' }, presentation.Warning) : null);
  };
  const quickLinks = (vertical = false) => h('div', { class: `foAdmLinks ${vertical ? 'vertical' : ''}`.trim() },
    h('a', { class: 'foAdmBtn', is: 'emby-linkbutton', href: `#/franchise?id=${detail.Id}` }, svg('open'), h('span', {}, 'Open franchise')),
    detail.CollectionId ? h('a', { class: 'foAdmBtn', is: 'emby-linkbutton', href: `#/details?id=${detail.CollectionId}&fo=native` }, h('span', {}, 'Collection')) : null,
    vertical ? btn('Sync this franchise', syncOne, { icon: 'sync' }) : null);

  const general = () => {
    const d = draft;
    const touch = () => draw(true);
    const enabled = MODE_LIST.filter(([m]) => !d.hiddenModes.includes(m));
    const setModes = (on) => {
      if (!on.length) { return; }
      d.hiddenModes = MODE_LIST.map(([m]) => m).filter((m) => !on.includes(m));
      if (d.defaultMode && d.hiddenModes.includes(d.defaultMode)) { d.defaultMode = ''; }
      touch();
    };
    return h('div', { class: 'foAdmCards' },
      h('section', { class: 'foAdmCard span' }, h('h3', {}, 'Description'),
        h('p', { class: 'foAdmSub' }, 'Shown on the franchise page. Left empty, the collection’s description is shown when it is matched on TMDB (Appearance tab), otherwise the first member’s own.'),
        h('textarea', { class: 'foAdmInput foDescription', rows: 4, maxlength: 4000, 'aria-label': 'Description', oninput: (e) => { d.description = e.target.value; bar(); } }, d.description)),
      card('Library listings', 'Where the franchise card appears. The media itself is not moved.',
        switchRow('Show the franchise card', 'In library listings', d.showInLibrary, (v) => { d.showInLibrary = v; if (!v) { d.hideOriginals = false; } touch(); }),
        switchRow('Hide the original entries', 'Presentation only; shown again if the franchise page cannot be reached', d.hideOriginals, (v) => { d.hideOriginals = v; touch(); }, { disabled: !d.showInLibrary }),
        h('div', { class: 'foAdmField' }, h('span', { class: 'foAdmLabel' }, 'Show the card in'), libraryPills(libs, d.libs, (next) => { d.libs = next; touch(); }, !d.showInLibrary),
          h('p', { class: 'foAdmHint' }, 'Automatic: every library that holds a member.'), presentation.Warning ? h('p', { class: 'foWarning' }, presentation.Warning) : null),
        field('Sort name', h('input', { class: 'foAdmInput', type: 'text', maxlength: 200, placeholder: detail.Name, value: d.sortName, oninput: (e) => { d.sortName = e.target.value; bar(); } }),
          'The card’s place in a library sorted by name. Empty: the franchise name.')),
      card('Viewing modes', 'Which ways of browsing users see on the franchise page. Hiding one deletes nothing; this is not an access setting.',
        h('div', { class: 'foAdmField' }, h('span', { class: 'foAdmLabel' }, 'Shown'), pills('Viewing modes shown to users', MODE_LIST, enabled.map(([m]) => m), setModes),
          enabled.length === 1 ? h('p', { class: 'foAdmHint' }, 'At least one mode stays shown.') : null),
        field('Default mode', h('select', { class: 'foAdmInput', onchange: (e) => { d.defaultMode = e.target.value; touch(); } },
          h('option', { value: '', selected: !d.defaultMode }, 'Automatic (Seasons when shown)'), enabled.map(([m, label]) => h('option', { value: m, selected: d.defaultMode === m }, label))),
        'For users who have not chosen a mode yet, or whose remembered mode is hidden.'),
        field('Inline episode viewer', h('select', { class: 'foAdmInput', onchange: (e) => { d.inlineViewer = e.target.value; touch(); } }, VIEWERS.map(([v, label]) => h('option', { value: v, selected: d.inlineViewer === v }, label))),
          'Where users can browse episodes inline on the franchise page; elsewhere episodes open on their own page.')),
      size() === 'xwide' ? null : h('div', { class: 'span' }, glance()));
  };

  const appearance = () => {
    const d = draft;
    const touch = () => draw(true);
    const eligible = () => sources().filter((s) => s.ItemId && s.Status === 'Resolved' && String(s.Reference?.Kind) !== 'Episode' && names[dash(s.ItemId)]);
    const picks = (field, kind) => h('div', { class: 'foWsPicks', role: 'radiogroup', 'aria-label': `${kind} member` }, eligible().map((s) => [dash(s.ItemId), nameOf(s)]).map(([v, t]) =>
      h('label', { class: `foWsPick ${d[field] === v ? 'on' : ''}` }, thumb(v, t, kind === 'Poster' ? 60 : 110, kind === 'Poster' ? 90 : 62, kind === 'Poster' ? 'Primary' : 'Backdrop'),
        h('span', {}, t), h('input', { class: 'foWsSr', type: 'radio', name: field, checked: d[field] === v, onchange: () => { d[field] = v; touch(); } }))));
    // Choose, preview and stage an uploaded image. Nothing is saved or displayed anywhere else until Save; a failed upload leaves the draft as it was.
    const upload = async (slot, file) => {
      const note = (text) => { banner = { kind: 'fail', text }; draw(true); };
      if (!TYPES.includes(file.type)) { note(`“${file.name}” is not a JPEG, PNG or WebP image.`); return; }
      if (file.size > MAX_BYTES) { note(`“${file.name}” is ${megabytes(file.size)}; at most ${megabytes(MAX_BYTES)} is accepted.`); return; }
      uploading = slot; banner = null; draw(true);
      try {
        file = await shrink(file, slot); // the server takes at most 1 MB per request
        // fetch, not ApiClient.ajax: the raw file must travel as the body untouched.
        const res = await fetch(ApiClient.getUrl(`${FR}/${selected}/Artwork/Staging`, { fileName: file.name }), { method: 'POST', body: file,
          headers: { Authorization: `MediaBrowser Token="${ApiClient.accessToken()}"`, 'Content-Type': file.type } });
        if (!res.ok) { throw res; }
        const result = await res.json();
        previews[slot]?.url && URL.revokeObjectURL(previews[slot].url);
        const off = Math.abs(result.Width / result.Height / RATIO[slot] - 1) > 0.15;
        previews[slot] = { url: URL.createObjectURL(file), name: file.name, w: result.Width, h: result.Height, bytes: result.Bytes,
          warn: off ? `This image is ${result.Width} × ${result.Height}; ${slot === 'poster' ? 'posters are 2:3' : 'backdrops are 16:9'}, so it will be cropped to fit.` : null };
        d[slot + 'Upload'] = result.Token; d[slot + 'Mode'] = 'custom';
      } catch (e) { banner = { kind: 'fail', text: await explain(e) }; }
      uploading = null; draw(true);
    };
    const slotUi = (slot, kind) => {
      const mode = d[slot + 'Mode'];
      const Slot = slot[0].toUpperCase() + slot.slice(1);
      const stored = presentation[Slot + 'Custom'];
      const pending = previews[slot];
      const wide = slot === 'backdrop';
      const choose = (v) => {
        d[slot + 'Mode'] = v;
        if (v === 'member' && !d[slot]) { d[slot] = eligible().length ? dash(eligible()[0].ItemId) : ''; }
        touch();
        container.querySelector(`input[name="${slot}Mode"][value="${v}"]`)?.focus();
      };
      const input = h('input', { type: 'file', accept: TYPES.join(','), class: 'foWsSr', tabindex: '-1', 'aria-hidden': 'true', 'data-slot': slot, onchange: (e) => { const f = e.target.files[0]; e.target.value = ''; if (f) { upload(slot, f); } } });
      const has = !!(pending || stored);
      const meta = pending ? `${pending.name} · ${pending.w} × ${pending.h} · ${megabytes(pending.bytes)} · not saved yet`
        : stored ? `${stored.Width} × ${stored.Height} · ${megabytes(stored.Bytes)}${stored.Available ? '' : ' · the file is missing or unreadable (automatic artwork is shown)'}` : 'No image chosen yet.';
      const previewImg = (src) => h('img', { class: `foWsPreview ${wide ? 'wide' : 'tall'}`, src, alt: `${kind} preview`, onerror: (e) => e.target.replaceWith(h('div', { class: `foWsPreview empty ${wide ? 'wide' : 'tall'}` }, 'The image could not be loaded')) });
      const storedImg = () => {
        const slotBox = h('div', { class: `foWsPreview empty ${wide ? 'wide' : 'tall'}` }, 'Loading…');
        artworkImage(detail.Id, slot, stored.Version).then((u) => slotBox.replaceWith(u ? previewImg(u) : h('div', { class: `foWsPreview empty ${wide ? 'wide' : 'tall'}` }, 'The image could not be loaded')));
        return slotBox;
      };
      const stop = (e) => { e.preventDefault(); e.stopPropagation(); };
      const zone = h('div', { class: 'foWsDrop', 'data-slot': slot,
        ondragenter: (e) => { stop(e); zone.classList.add('over'); }, ondragover: (e) => { stop(e); zone.classList.add('over'); }, ondragleave: (e) => { stop(e); zone.classList.remove('over'); },
        ondrop: (e) => { stop(e); zone.classList.remove('over'); const f = e.dataTransfer?.files?.[0]; if (f) { upload(slot, f); } } },
        pending ? previewImg(pending.url) : (stored?.Available ? storedImg() : h('div', { class: `foWsPreview empty ${wide ? 'wide' : 'tall'}` }, 'No image')),
        h('div', { class: 'foWsDropText' },
          h('p', {}, uploading === slot ? 'Uploading…' : 'Drag an image here, or'),
          h('div', { class: 'foAdmActions start' },
            btn(has ? 'Replace…' : 'Choose file…', () => input.click(), { disabled: uploading === slot, aria: `${has ? 'Replace' : 'Choose'} ${kind.toLowerCase()} image` }),
            has ? btn('Remove', () => { if (previews[slot]) { URL.revokeObjectURL(previews[slot].url); delete previews[slot]; } d[slot + 'Upload'] = ''; d[slot + 'Mode'] = 'auto'; touch(); },
              { kind: 'ghost', disabled: uploading === slot, aria: `Remove ${kind.toLowerCase()} image` }) : null),
          h('p', { class: 'foAdmHint', 'aria-live': 'polite' }, meta),
          h('p', { class: 'foAdmHint' }, `Recommended ${wide ? '16:9 (for example 1920 × 1080)' : '2:3 (for example 1000 × 1500)'}. JPEG, PNG or WebP, up to ${megabytes(MAX_BYTES)}.`),
          pending?.warn ? h('p', { class: 'foWarning' }, pending.warn) : null, input));
      return h('fieldset', { class: 'foWsSlot' }, h('legend', {}, kind),
        h('div', { class: 'foWsModes', role: 'radiogroup', 'aria-label': `${kind} source` },
          [['auto', 'Automatic'], ['member', 'From a franchise member'], ['custom', 'Custom image']].map(([v, t]) =>
            h('label', { class: 'foWsMode' }, h('input', { type: 'radio', name: `${slot}Mode`, value: v, checked: mode === v, onchange: () => choose(v) }), ` ${t}`))),
        mode === 'member' ? picks(slot, kind) : null,
        mode === 'custom' ? zone : null);
    };
    return h('div', { class: 'foAdmCards' },
      h('section', { class: 'foAdmCard span' }, h('h3', {}, 'Artwork'),
        h('p', { class: 'foAdmSub' }, 'Automatic: the collection’s own artwork when it is matched below, otherwise one of this franchise’s series or movies. Or a member you choose, or an image you upload (kept by this plugin only; no media or library artwork is written).'),
        slotUi('poster', 'Poster'), slotUi('backdrop', 'Backdrop')),
      collectionMeta());
  };

  const advanced = () => {
    const s = summary();
    return h('div', { class: 'foAdmCards' },
      card('Template', 'Save this franchise’s titles and viewing orders as a template file, to reuse on another server or share with the community. Saved changes only.',
        h('div', { class: 'foAdmActions start' }, btn('Save as template…', () => {
          if (anyDirty()) { banner = { kind: 'fail', text: 'Save or discard your changes first: a template is made from the saved franchise.' }; draw(); return; }
          // Loaded only when used, so the template tools can never stop the franchise list from loading.
          import('./templates.js').then((t) => t.openShare({ franchiseId: selected, name: s.Name })).catch(fail);
        }, { icon: 'templates' }))),
      card('This franchise', 'Sync recreates the collection from the franchise definition now, instead of waiting for the next library change.',
        h('div', { class: 'foAdmActions start' }, btn('Sync this franchise', syncOne, { icon: 'sync' })),
        h('details', { class: 'foAdmDetails' }, h('summary', {}, 'Troubleshooting details'),
          h('p', { class: 'foAdmHint' }, 'Franchise id ', h('code', {}, detail.Id), ' · revision ', String(detail.Revision), ' · collection id ', h('code', {}, detail.CollectionId || 'none')))),
      h('section', { class: 'foAdmCard danger span' }, h('h3', {}, 'Danger zone'),
        h('p', { class: 'foAdmSub' }, 'Deleting removes this franchise and its collection. Series, movies, watched state and resume positions are not touched.'),
        h('div', { class: 'foAdmActions start' }, btn('Delete franchise…', async () => {
          if (!canEdit()) { return; }
          if (!(await confirmDialog({ title: `Delete “${s.Name}”?`, text: 'Type the franchise name to confirm. A backup of the franchise definition is kept by the plugin.', ok: 'Delete franchise', typed: s.Name }))) { return; }
          try { await api('DELETE', `${FR}/${selected}?deleteCollection=true`, undefined, detail.ETag, 'text'); banner = { kind: 'ok', text: `“${s.Name}” deleted.` }; selected = null; setView('list'); await reload(); } catch (e) { fail(e); }
        }, { kind: 'danger', icon: 'trash' }))));
  };

  // ---- shell
  const bannerEl = (b, role) => b ? h('div', { class: `foWsBanner ${b.kind}`, role: role || (b.kind === 'fail' || b.kind === 'conflict' ? 'alert' : 'status') }, b.text, ...(b.actions || []).flatMap(([t, fn]) => [' ', btn(t, fn)])) : null;
  const problemEl = () => presentation?.SettingsProblem ? h('div', { class: 'foWsBanner fail', role: 'alert' }, h('b', {}, 'Settings file problem. '), presentation.SettingsProblem, ' ', btn('Recheck', recheck)) : null;
  // What still has to be chosen before the draft can be saved (an artwork slot set to a member or an upload that has none yet), or null.
  const missing = () => {
    if (!draft || !presentation) { return null; }
    for (const slot of ['poster', 'backdrop']) {
      if (draft[slot + 'Mode'] === 'custom' && !draft[slot + 'Upload'] && !presentation[slot[0].toUpperCase() + slot.slice(1) + 'Custom']) { return `Choose a ${slot} image, or pick another source for it.`; }
      if (draft[slot + 'Mode'] === 'member' && !draft[slot]) { return `Choose the member the ${slot} comes from.`; }
    }
    return uploading ? 'Uploading…' : null;
  };
  // Updates the save bar and the unsaved markers without drawing the page again (typing in a text field must not lose focus).
  const bar = () => {
    if (isDirty() && banner?.kind === 'ok') { banner = null; container.querySelector('.foWsBanner.ok')?.remove(); }
    const el = container.querySelector('.foAdmSave');
    if (el) {
      el.hidden = !isDirty();
      el.querySelector('.foAdmSaveWhat').textContent = isDirty() ? (missing() || changedText(presentationChanges(draft, JSON.parse(base)))) : '';
      el.querySelector('.foAdmSaveGo').disabled = !!presentation?.SettingsProblem || !!missing();
    }
    for (const t of container.querySelectorAll('.foAdmUnsaved')) { t.hidden = !anyDirty(); }
  };

  const listItems = (onPick) => {
    const shown = visibleFranchises([...list], filter);
    const ul = h('ul', { class: 'foAdmItems', role: 'listbox', 'aria-label': 'Franchises' }, shown.map((f) => h('li', { role: 'option', tabindex: f.Id === selected ? 0 : -1, class: 'foAdmItem', 'aria-selected': String(f.Id === selected), 'data-id': f.Id,
      onclick: () => onPick(f.Id),
      onkeydown: (e) => {
        if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); onPick(f.Id); return; }
        const all = [...ul.querySelectorAll('[role=option]')]; const i = all.indexOf(e.currentTarget);
        const to = e.key === 'ArrowDown' ? i + 1 : e.key === 'ArrowUp' ? i - 1 : e.key === 'Home' ? 0 : e.key === 'End' ? all.length - 1 : -1;
        if (to >= 0 && all[to]) { e.preventDefault(); all[to].focus(); }
      } },
    thumb(f.ImageItemId, f.Name, 40, 60, 'Primary', f.CustomPoster ? [f.Id, 'poster', f.CustomPoster] : null), h('div', { class: 'foAdmItemText' }, h('b', {}, f.Name), h('small', {}, franchiseLine(f))),
    h('span', { class: `foAdmDot ${f.Status}`, role: 'img', 'aria-label': STATUS[f.Status], title: STATUS[f.Status] }))));
    if (!shown.length) { ul.append(h('li', { class: 'foAdmHint' }, list.length ? 'No franchise matches.' : 'No franchises yet. Choose New franchise to make one.')); }
    return ul;
  };
  const listPane = (onPick, inSheet = false) => {
    const attention = list.filter((f) => f.Status !== 'ok').length;
    const holder = h('div', { class: 'foAdmItemsHost' }, listItems(onPick));
    const refresh = () => holder.replaceChildren(listItems(onPick));
    const setFilter = (k) => { filter.filter = k; remember(); for (const b of pane.querySelectorAll('.foAdmFilters button')) { b.setAttribute('aria-pressed', String(b.dataset.f === k)); } refresh(); };
    const pane = h('nav', { class: `foAdmList ${inSheet ? 'inSheet' : ''}`.trim(), 'aria-label': 'Franchises' },
      h('label', { class: 'foAdmSearch' }, svg('search'), h('input', { type: 'search', placeholder: `Search ${plural(list.length, 'franchise')}`, 'aria-label': 'Search franchises', value: filter.text,
        oninput: (e) => { filter.text = e.target.value; refresh(); } })),
      h('div', { class: 'foAdmFilters' },
        h('div', { class: 'foAdmPills', role: 'group', 'aria-label': 'Show' },
          h('button', { type: 'button', class: 'foAdmPill', 'data-f': 'all', 'aria-pressed': String(filter.filter === 'all'), onclick: () => setFilter('all') }, `All ${list.length}`),
          attention ? h('button', { type: 'button', class: 'foAdmPill warn', 'data-f': 'attention', 'aria-pressed': String(filter.filter === 'attention'), onclick: () => setFilter('attention') }, `Needs attention ${attention}`) : null),
        h('select', { class: 'foAdmInput foAdmSort', 'aria-label': 'Sort franchises', onchange: (e) => { filter.sort = e.target.value; remember(); refresh(); } }, SORTS.map(([k, t]) => h('option', { value: k, selected: filter.sort === k }, t)))),
      holder);
    return pane;
  };
  const switcher = () => {
    const s = summary();
    const index = visibleFranchises([...list], { sort: filter.sort }).findIndex((f) => f.Id === selected);
    const open = () => {
      const sh = sheet('Franchises', (close) => [listPane((id) => { close(); choose(id); }, true)], { wide: true });
      sh.el.querySelector('[aria-selected=true]')?.scrollIntoView({ block: 'center' });
    };
    return h('button', { type: 'button', class: 'foAdmBtn foAdmSwitcher', 'aria-haspopup': 'dialog', onclick: open },
      thumb(s.ImageItemId, s.Name, 22, 33, 'Primary', s.CustomPoster ? [s.Id, 'poster', s.CustomPoster] : null), h('span', { class: 'foAdmSwitcherName' }, s.Name), h('span', { class: 'grow' }),
      chip(`${index + 1} of ${list.length}`), svg('down'));
  };
  const head = () => {
    const s = summary();
    const placement = s.ShowInLibrary ? (s.DisplayLibraryIds.length ? `Card in ${s.DisplayLibraryIds.map(libName).join(', ')}` : 'Card shown automatically') : 'No library card';
    const counts = [s.Movies ? plural(s.Movies, 'movie') : null, s.Series ? `${s.Series} series` : null, s.Episodes ? plural(s.Episodes, 'episode') : null].filter(Boolean).join(' · ');
    return h('header', { class: 'foAdmHead' },
      thumb(s.ImageItemId, s.Name, 66, 99, 'Primary', s.CustomPoster ? [s.Id, 'poster', s.CustomPoster] : null, 'foWsThumb foAdmPoster'),
      h('div', { class: 'foAdmHeadText' },
        h('h2', { tabindex: '-1' }, h('span', {}, s.Name), btn(null, rename, { icon: 'edit', kind: 'ghost', aria: 'Rename franchise' }), chip('Unsaved', 'warn foAdmUnsaved')),
        h('div', { class: 'foAdmChipList' },
          s.Unresolved ? h('button', { type: 'button', class: `foAdmChip ${s.Status} asButton`, onclick: () => { tab = 'members'; remember(); draw(); } }, h('span', { class: 'foAdmDot', 'aria-hidden': 'true' }), `${s.Unresolved} to review`)
            : chip(STATUS[s.Status], s.Status, true),
          counts ? chip(counts) : null, chip(plural(s.Views, 'viewing order')), chip(placement))),
      size() === 'xwide' ? null : quickLinks());
  };
  const side = () => {
    const s = summary();
    const backdrop = presentation?.BackdropItemId || detail.CollectionId || s.ImageItemId;
    return h('aside', { class: 'foAdmSide', 'aria-label': 'Franchise preview' },
      h('div', { class: 'foAdmPreview' },
        backdrop ? h('img', { class: 'foAdmPreviewBd', alt: '', loading: 'lazy', src: ApiClient.getUrl(`Items/${backdrop}/Images/Backdrop`, { maxWidth: 720 }), onerror: (e) => { e.target.style.visibility = 'hidden'; } }) : h('div', { class: 'foAdmPreviewBd' }),
        thumb(s.ImageItemId, s.Name, 80, 120, 'Primary', s.CustomPoster ? [s.Id, 'poster', s.CustomPoster] : null, 'foWsThumb foAdmPreviewPoster'),
        h('span', { class: 'foAdmPreviewTitle' }, s.Name)),
      glance(), card('Quick links', null, quickLinks(true)));
  };

  function draw(keepScroll) {
    if (isDirty() && banner?.kind === 'ok') { banner = null; } // an old "Saved." must never sit beside "Unsaved changes"
    const y = keepScroll ? window.scrollY : null;
    const tier = size();
    if (tier !== 'compact' && view === 'list') { view = 'detail'; }
    if (!list.length || !detail) { view = tier === 'compact' && list.length ? view : 'detail'; }
    shell.setView(view);
    let work;
    if (!detail) {
      work = h('main', { class: 'foAdmDetail' }, bannerEl(banner, 'status'),
        h('div', { class: 'foAdmEmpty' }, h('p', {}, list.length ? 'Select a franchise.' : 'No franchises yet.'), list.length ? null : btn('New franchise', () => shell.newFranchise?.(), { kind: 'primary', icon: 'plus' })));
    } else {
      const s = summary();
      const counts = { members: s.Unresolved ? [s.Unresolved, 'warn'] : [s.Sources, ''], orders: [s.Views, ''] };
      const body = { overview: general, members: () => contentTab({ doc: () => detail, names, nameOf, canEdit, commit: commitDefinition, confirm: confirmDialog }),
        orders: orderTools, appearance, advanced }[tab]();
      work = h('main', { class: 'foAdmDetail' },
        tier === 'medium' ? switcher() : null,
        tier === 'compact' ? btn('All franchises', () => { setView('list'); draw(); container.querySelector(`.foAdmItem[data-id="${selected}"]`)?.focus(); }, { kind: 'ghost', icon: 'back', cls: 'foAdmBack' }) : null,
        head(),
        h('div', { class: 'foAdmTabs', role: 'tablist', 'aria-label': 'Franchise settings' }, TABS.map(([k, t]) => h('button', { type: 'button', class: 'foAdmTab', role: 'tab', id: `foWsTab-${k}`, 'aria-selected': String(k === tab), 'aria-controls': 'foWsPanel', tabindex: k === tab ? 0 : -1,
          onclick: () => { tab = k; if (banner?.kind === 'ok') { banner = null; } remember(); draw(); },
          onkeydown: (e) => {
            // Arrow keys move between tabs (wrapping); Home and End go to the first and last, as in any tab list.
            const i = TABS.findIndex((x) => x[0] === tab);
            const to = e.key === 'ArrowRight' ? (i + 1) % TABS.length : e.key === 'ArrowLeft' ? (i - 1 + TABS.length) % TABS.length : e.key === 'Home' ? 0 : e.key === 'End' ? TABS.length - 1 : -1;
            if (to >= 0) { e.preventDefault(); tab = TABS[to][0]; remember(); draw(); container.querySelector(`#foWsTab-${tab}`).focus(); }
          } }, t, counts[k] ? h('span', { class: `foAdmCount ${counts[k][1]}`.trim() }, String(counts[k][0])) : null))),
        h('div', { class: 'foAdmPanel', id: 'foWsPanel', role: 'tabpanel', 'aria-labelledby': `foWsTab-${tab}` }, problemEl(), bannerEl(banner), body),
        h('div', { class: 'foAdmSave', role: 'region', 'aria-label': 'Unsaved changes', hidden: !isDirty() }, chip('Unsaved', 'warn'),
          h('span', { class: 'foAdmHint foAdmSaveWhat', role: 'status' }, isDirty() ? (missing() || changedText(presentationChanges(draft, JSON.parse(base)))) : ''), h('span', { class: 'grow' }),
          btn('Cancel', () => { draft = JSON.parse(base); dropPreviews(); banner = null; draw(); }),
          btn('Save', save, { kind: 'primary', cls: 'foAdmSaveGo', disabled: !!presentation?.SettingsProblem || !!missing() })));
    }
    container.replaceChildren(h('div', { class: 'foAdmBody' }, listPane(choose), work, detail && tier === 'xwide' ? side() : null));
    bar();
    if (y !== null) { window.scrollTo({ top: y }); }
  }

  // Unsaved changes are protected when the tab closes (beforeunload) and when a link moves to another dashboard page, which happens without unloading anything.
  // Both guards stop on their own once this workspace is no longer on the page, so a workspace left behind never asks about changes nobody can see.
  const detach = () => { window.removeEventListener('beforeunload', leave); document.removeEventListener('click', guard, true); stopSize(); };
  const leave = (e) => { if (!container.isConnected) { return; } if (anyDirty()) { e.preventDefault(); e.returnValue = ''; } };
  const guard = async (e) => {
    if (!container.isConnected) { return; }
    const link = e.target?.closest?.('a[href]');
    if (!anyDirty() || !leavesPage(e, link, location.hash) || link.closest('.foWsModal, dialog') || link.getAttribute('href').startsWith('#foSet')) { return; }
    e.preventDefault(); e.stopImmediatePropagation();
    const name = detail?.Name ? `“${detail.Name}”` : 'this franchise';
    if (await confirmDialog({ title: 'Leave without saving?', text: `You have unsaved changes in ${name}. They are lost if you leave this page.`, ok: 'Leave without saving' })) {
      detach(); link.click();
    }
  };
  window.addEventListener('beforeunload', leave);
  document.addEventListener('click', guard, true);
  // A new tier changes the layout itself (switcher, Back button, side column), so it is drawn again; the drafts are kept.
  const stopSize = shell.onSize(() => { if (detail || list.length) { draw(true); } });
  container.textContent = 'Loading…';
  await reload();
  return {
    reload: async () => { if (!anyDirty()) { await reload(); } },
    select: async (id) => { if (id && list.some((f) => f.Id === id) && id === selected) { setView('detail'); draw(); return; } await loadList(); if (list.some((f) => f.Id === id)) { await choose(id); } else { await reload(); } },
    // Draws again with what is loaded (for example the sync status arrived); drafts and editors are kept.
    refresh: () => { if (detail && container.isConnected && !container.contains(document.activeElement)) { draw(true); } },
    isDirty: anyDirty,
    close: () => { detach(); dropOrders(); dropDates(); dropMeta(); },
    toast,
  };
}
