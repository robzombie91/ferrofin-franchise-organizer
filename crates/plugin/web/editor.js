// Franchise editor (administrators), drawn into a container of the plugin's dashboard page: open({ franchise: { Id }, container, onClose }).
// Franchise management panel (administrators). Every change is one call to the plugin's existing Admin API with the
// franchise's ETag; the server validates, orders and stores. Nothing about ordering is decided here.
import { h, toast } from './dom.js';
let panel;
const ADMIN = 'Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Admin/Franchises/';

function raw(method, path, body, etag) {
  return ApiClient.ajax({
    type: method, url: ApiClient.getUrl(ADMIN + path), dataType: method === 'GET' ? 'json' : 'text', contentType: 'application/json',
    headers: etag ? { 'If-Match': etag } : undefined, data: body === undefined ? undefined : JSON.stringify(body) });
}

export async function open(ctx) {
  panel?.remove();
  let detail, names = {}, viewId = ctx.view?.Id, busy = false, changed = false;

  const load = async () => {
    detail = await ApiClient.ajax({ type: 'GET', url: ApiClient.getUrl(ADMIN + ctx.franchise.Id), dataType: 'json' });
    if (!detail.Views.some((v) => v.Id === viewId)) { viewId = detail.Views[0]?.Id; }
    const ids = [...new Set(detail.Sources.map((s) => s.ItemId).filter(Boolean))];
    if (ids.length) {
      const r = await ApiClient.getItems(ApiClient.getCurrentUserId(), { Ids: ids.join(',') });
      for (const i of r.Items) { names[i.Id.replace(/-/g, '')] = i; }
    }
  };
  const nameOf = (sourceId) => {
    const s = detail.Sources.find((x) => x.SourceId === sourceId);
    const item = s?.ItemId ? names[s.ItemId.replace(/-/g, '')] : null;
    return item?.Name || s?.Reference?.Title || '(missing item)';
  };
  const currentView = () => detail.Views.find((v) => v.Id === viewId) || detail.Views[0];

  // One edit: send, then reload the franchise and redraw. A 412 means someone else changed it: reload and say so.
  let restore = null;
  const act = async (method, path, body) => {
    if (busy) { return; }
    busy = true;
    try {
      await raw(method, path, body, detail.ETag);
      await load();
    } catch (e) {
      const status = e?.status;
      let text = 'The change was not accepted.';
      try { text = (await e.json()).Message || (await e.text?.()) || text; } catch (_) { /* keep the generic text */ }
      if (status === 412) {
        // Keep what the administrator had typed: reload the franchise, redraw, then put the field values back.
        const typed = [...panel.querySelectorAll('input, select')].map((x) => (x.type === 'checkbox' ? x.checked : x.value));
        toast('The franchise was changed elsewhere. It has been reloaded; your entries are kept, please repeat the change.');
        await load();
        restore = typed;
      }
      else { toast(typeof text === 'string' ? text.slice(0, 300) : 'The change was not accepted.'); }
    } finally {
      busy = false; draw(); changed = true;
      if (restore) {
        const fields = [...panel.querySelectorAll('input, select')];
        if (fields.length === restore.length) { fields.forEach((x, i) => { if (x.type === 'checkbox') { x.checked = restore[i]; } else { x.value = restore[i]; } }); }
        restore = null;
      }
    }
  };
  const V = (p) => `${ctx.franchise.Id}/Views/${viewId}${p}`;
  const num = (v) => (v === '' || v === null || v === undefined ? null : Number(v));

  const input = (label, props = {}) => {
    const el = h('input', { class: 'foInput', type: props.type || 'text', placeholder: props.placeholder || '', value: props.value ?? '', size: props.size || 10, 'aria-label': label, title: label });
    return el;
  };
  const row = (...kids) => h('div', { class: 'foFormRow' }, ...kids);
  const btn = (text, run, cls = '') => h('button', { class: 'emby-button raised foBtn ' + cls, onclick: run }, text);

  // ---- entries of the current view
  const nodeRow = (node, index, parent) => {
    const view = currentView();
    const so = view.SectionOverrides.filter((o) => o.Key.NodeId === node.Id);
    const hidden = so.some((o) => o.Hidden && o.Key.SeasonNumber == null);
    const title = node.type === 'group' ? `Group: ${node.Name}` : node.type === 'season' ? `${nameOf(node.SourceId)} — season ${node.SeasonNumber}` : node.type === 'series' ? `${nameOf(node.SourceId)} (all seasons)` : `${nameOf(node.SourceId)} (${node.Category})`;
    const kids = node.type === 'group' ? node.Children.map((c, i) => nodeRow(c, i, node)) : [];
    const list = parent ? parent.Children : view.Nodes;
    return h('li', { class: 'foNode' + (hidden ? ' foHiddenNode' : '') },
      h('div', { class: 'foNodeHead' },
        h('span', { class: 'foNodeTitle' }, title, hidden ? ' (hidden)' : '', node.Anchor ? ` — after/before S${node.Anchor.Season}E${node.Anchor.Episode} of ${nameOf(node.Anchor.SourceId)} (${node.Anchor.Placement})` : ''),
        h('span', { class: 'foNodeActions' },
          btn('↑', () => act('POST', V(`/Nodes/${node.Id}/Move`), { ParentGroupId: parent?.Id ?? null, Index: Math.max(0, index - 1) }), index === 0 ? 'foDisabled' : ''),
          btn('↓', () => act('POST', V(`/Nodes/${node.Id}/Move`), { ParentGroupId: parent?.Id ?? null, Index: index + 1 })),
          btn(hidden ? 'Show' : 'Hide', () => act('PUT', V('/Overrides'), { NodeId: node.Id, SeasonNumber: null, Hidden: !hidden, DisplayName: so.find((o) => o.Key.SeasonNumber == null)?.DisplayName ?? null, DisplayNumber: so.find((o) => o.Key.SeasonNumber == null)?.DisplayNumber ?? null, Position: so.find((o) => o.Key.SeasonNumber == null)?.Position ?? null })),
          btn('Edit', () => details(node)),
          btn('Remove', () => confirm('Remove this entry from the view? The media is not affected.') && act('DELETE', V(`/Nodes/${node.Id}`))))),
      kids.length ? h('ul', { class: 'foNodes' }, kids) : null);
  };

  // ---- per-entry details: name, number, position, season overrides, anchor, date corrections
  let editing = null;
  const details = (node) => { editing = editing?.Id === node.Id ? null : node; draw(); };

  const detailForm = (node) => {
    const view = currentView();
    const seasons = node.type === 'series' ? [null, ...(view.SectionOverrides.filter((o) => o.Key.NodeId === node.Id && o.Key.SeasonNumber != null).map((o) => o.Key.SeasonNumber))] : [null];
    const wrap = h('div', { class: 'foDetail' }, h('h4', {}, 'Settings for this entry'));
    const sectionForm = (season) => {
      const o = view.SectionOverrides.find((x) => x.Key.NodeId === node.Id && (x.Key.SeasonNumber ?? null) === season);
      const seasonInput = season === null && node.type === 'series' ? input('Season (blank = whole series)', { type: 'number', placeholder: 'season', size: 6 }) : null;
      const name = input('Name shown', { placeholder: 'name', value: o?.DisplayName ?? '', size: 18 });
      const number = input('Number shown', { type: 'number', placeholder: 'number', value: o?.DisplayNumber ?? '', size: 5 });
      const pos = input('Position (node index + fraction)', { type: 'number', placeholder: 'position', value: o?.Position ?? '', size: 6 });
      const hid = h('input', { type: 'checkbox', checked: o?.Hidden ? true : null, id: 'h' + node.Id + season });
      return row(season !== null ? h('strong', {}, `Season ${season}`) : h('strong', {}, node.type === 'series' ? 'Series / season section' : 'Section'), seasonInput, name, number, pos, h('label', {}, hid, ' hidden'),
        btn('Save', () => {
          const s = seasonInput ? num(seasonInput.value) : season;
          if (s !== null && s < 0) { toast('Unnumbered seasons cannot be customised.'); return; }
          act('PUT', V('/Overrides'), { NodeId: node.Id, SeasonNumber: s, DisplayName: name.value || null, DisplayNumber: num(number.value), Position: num(pos.value), Hidden: hid.checked });
        }),
        o ? btn('Clear', () => act('PUT', V('/Overrides'), { NodeId: node.Id, SeasonNumber: season })) : null,
        season !== null && season < 0 ? h('span', { class: 'foWarn' }, ' unnumbered season: its position can change; remove it') : null);
    };
    if (node.type !== 'item') { wrap.append(...seasons.map(sectionForm)); }
    else { wrap.append(sectionForm(null)); }
    for (const o of view.SectionOverrides.filter((x) => x.Key.NodeId === node.Id && x.Key.SeasonNumber != null && !seasons.includes(x.Key.SeasonNumber))) { wrap.append(sectionForm(o.Key.SeasonNumber)); }

    if (node.type === 'item') {
      const a = node.Anchor;
      const series = h('select', { class: 'foInput' }, [h('option', { value: '' }, 'Series to anchor to…'), ...detail.Sources.filter((s) => s.Reference?.Kind === 'Series' && s.ItemId).map((s) => h('option', { value: s.ItemId, selected: a?.SourceId === s.SourceId }, nameOf(s.SourceId)))]);
      const season = input('Anchor season', { type: 'number', placeholder: 'season', value: a?.Season ?? '', size: 5 });
      const episode = input('Anchor episode', { type: 'number', placeholder: 'episode', value: a?.Episode ?? '', size: 5 });
      const place = h('select', { class: 'foInput' }, ['After', 'Before'].map((p) => h('option', { value: p, selected: a?.Placement === p }, p)));
      wrap.append(h('h4', {}, 'Place between episodes'), row(series, season, episode, place,
        btn('Set anchor', () => series.value && season.value !== '' && episode.value !== '' ? act('PUT', V(`/Nodes/${node.Id}/Anchor`), { SeriesItemId: series.value, Season: num(season.value), Episode: num(episode.value), Placement: place.value }) : toast('Choose a series, season and episode.')),
        a ? btn('Remove anchor', () => act('DELETE', V(`/Nodes/${node.Id}/Anchor`))) : null));
    }
    // Date corrections and hidden episodes (entry overrides) of series and season nodes, and a date for an item.
    const eo = view.EntryOverrides.filter((o) => o.Key.NodeId === node.Id);
    const eSeason = input('Season', { type: 'number', placeholder: 'season', value: node.type === 'season' ? node.SeasonNumber : '', size: 5 });
    const eEpisode = input('Episode', { type: 'number', placeholder: 'episode', size: 5 });
    const eDate = input('Sort date', { type: 'date', size: 12 });
    const eHide = h('input', { type: 'checkbox' });
    wrap.append(h('h4', {}, node.type === 'item' ? 'Sort date' : 'Date correction or hidden episode'),
      row(node.type === 'item' ? null : eSeason, node.type === 'item' ? null : eEpisode, eDate, node.type === 'item' ? null : h('label', {}, eHide, ' hide episode'),
        btn('Save', () => {
          const key = node.type === 'item' ? { Season: null, Episode: null } : { Season: num(eSeason.value), Episode: num(eEpisode.value) };
          if (node.type !== 'item' && (key.Season === null || key.Episode === null)) { toast('Enter a season and an episode.'); return; }
          if (key.Season !== null && key.Season < 0) { toast('Unnumbered seasons cannot be customised.'); return; }
          act('PUT', V('/EntryOverrides'), { NodeId: node.Id, ...key, Date: eDate.value ? new Date(eDate.value + 'T00:00:00Z').toISOString() : null, Hidden: eHide.checked });
        })),
      ...eo.map((o) => row(h('span', {}, `${o.Key.Season != null ? `S${o.Key.Season}E${o.Key.Episode} ` : ''}${o.Date ? o.Date.slice(0, 10) : ''}${o.Hidden ? ' hidden' : ''}`),
        btn('Clear', () => act('PUT', V('/EntryOverrides'), { NodeId: node.Id, Season: o.Key.Season, Episode: o.Key.Episode })))));
    return wrap;
  };

  // ---- add entries
  // The search belongs to this editing session (one franchise): a redraw after an addition, a failed addition or a reloaded franchise keeps the
  // query and the results (BUG-008); opening another franchise starts a new session, so nothing carries over. Only Clear empties it.
  const search_ = { query: '', items: null, scroll: 0, fields: {} }; // fields: the filters next to the search (as, season, label, group)
  const dash = (id) => (id || '').replace(/-/g, '').toLowerCase();
  const isMember = (id) => detail.Sources.some((s) => s.ItemId && dash(s.ItemId) === dash(id));
  const addForm = () => {
    const q = input('Search the library', { placeholder: 'Search series, movies, episodes…', size: 28, value: search_.query });
    q.addEventListener('input', () => { search_.query = q.value; });
    const results = h('ul', { class: 'foResults foSearchResults' });
    results.addEventListener('scroll', () => { search_.scroll = results.scrollTop; });
    const type = h('select', { class: 'foInput', 'aria-label': 'Add as' }, [['series', 'whole series'], ['season', 'one season'], ['item', 'single item']].map(([v, t]) => h('option', { value: v }, t)));
    const seasonNo = input('Season number', { type: 'number', placeholder: 'season', size: 5 });
    const cat = h('select', { class: 'foInput', 'aria-label': 'Label' }, ['Movie', 'Special', 'Ova', 'Short', 'Featurette', 'Other'].map((c) => h('option', { value: c }, c)));
    const paint = () => {
      if (search_.items === null) { results.replaceChildren(); return; }
      if (!search_.items.length) { results.replaceChildren(h('li', {}, 'Nothing found.')); return; }
      results.replaceChildren(...search_.items.map((i) => {
        const wholeSeries = i.Type === 'Series' && type.value !== 'season'; // another season of a series that is already a member is still allowed
        const added = isMember(i.Id) && (i.Type !== 'Series' || wholeSeries);
        const add = btn(added ? 'Added' : 'Add', () => {
          const t = i.Type === 'Series' ? type.value : 'item';
          const body = { Type: t, ItemId: i.Id };
          if (t === 'season') { if (seasonNo.value === '') { toast('Enter the season number.'); return; } body.SeasonNumber = num(seasonNo.value); }
          if (t === 'item' && parent.value) { body.ParentGroupId = parent.value; }
          if (t === 'item') { body.Category = i.Type === 'Movie' ? cat.value === 'Movie' ? 'Movie' : cat.value : cat.value === 'Movie' ? 'Special' : cat.value; }
          act('POST', V('/Nodes'), body);
        });
        if (added) { add.disabled = true; add.setAttribute('aria-disabled', 'true'); }
        return h('li', { 'data-item-id': i.Id }, h('span', {}, `${i.Name}${i.ProductionYear ? ' (' + i.ProductionYear + ')' : ''} — ${i.Type}${i.SeriesName ? ', ' + i.SeriesName : ''}`), add);
      }));
      results.scrollTop = search_.scroll;
    };
    const keep = (key, el) => { if (search_.fields[key] !== undefined) { el.value = search_.fields[key]; } el.addEventListener('change', () => { search_.fields[key] = el.value; }); };
    keep('type', type); keep('season', seasonNo); keep('cat', cat);
    type.addEventListener('change', paint);
    const search = async () => {
      search_.query = q.value;
      if (!q.value.trim()) { return; }
      const r = await ApiClient.getItems(ApiClient.getCurrentUserId(), { SearchTerm: q.value.trim(), IncludeItemTypes: 'Series,Movie,Episode', Recursive: true, Limit: 12, Fields: 'ProductionYear' });
      search_.items = r.Items; search_.scroll = 0;
      paint();
    };
    const clear = () => { search_.query = ''; search_.items = null; search_.scroll = 0; q.value = ''; paint(); q.focus(); };
    q.addEventListener('keydown', (e) => e.key === 'Enter' && search());
    paint();
    const parent = h('select', { class: 'foInput', 'aria-label': 'Put single items in' }, [h('option', { value: '' }, 'top level'), ...currentView().Nodes.filter((n) => n.type === 'group').map((g) => h('option', { value: g.Id }, 'group: ' + g.Name))]);
    keep('parent', parent);
    const group = input('Group name', { placeholder: 'new group name', size: 16 });
    const kind = h('select', { class: 'foInput' }, ['Category', 'Arc', 'Era', 'VirtualSeason'].map((k) => h('option', { value: k }, k)));
    return h('div', {}, h('h3', {}, 'Add to this view'),
      row(q, btn('Search', search), btn('Clear', clear)), row(h('label', {}, 'A series is added as ', type), seasonNo, h('label', {}, 'Label for single items ', cat)), h('label', {}, 'Single items go to ', parent), results,
      row(group, kind, btn('Add group', () => group.value.trim() ? act('POST', V('/Nodes'), { Type: 'group', Name: group.value.trim(), GroupKind: kind.value }) : toast('Give the group a name.'))),
      h('p', { class: 'foHint' }, 'Entries are ordered with ↑ and ↓ inside their list. A group holds single items (movies, specials, OVAs, shorts) and does not nest.'));
  };

  // ---- views and settings
  const viewForm = () => {
    const view = currentView();
    const name = input('View name', { value: view.Name, size: 18 });
    const pres = h('select', { class: 'foInput', 'aria-label': 'Default presentation' }, ['Grouped', 'Flat'].map((p) => h('option', { value: p, selected: view.Presentation === p }, p === 'Flat' ? 'Seasons' : 'Shows')));
    const ord = h('select', { class: 'foInput', 'aria-label': 'Default sort order' }, ['Manual', 'Chronological'].map((p) => h('option', { value: p, selected: view.Ordering === p }, p === 'Manual' ? 'Viewing Order' : 'Release Order')));
    const nn = input('New view name', { placeholder: 'new view name', size: 16 });
    const copy = h('input', { type: 'checkbox', checked: true });
    return h('div', {}, h('h3', {}, 'This view'),
      row(name, pres, ord, btn('Save view', () => act('PUT', `${ctx.franchise.Id}/Views/${view.Id}`, { Name: name.value, Presentation: pres.value, Ordering: ord.value }))),
      row(nn, h('label', {}, copy, ' copy this view'), btn('Create view', () => nn.value.trim() ? act('POST', `${ctx.franchise.Id}/Views`, { Name: nn.value.trim(), CopyFromViewId: copy.checked ? view.Id : null, Presentation: pres.value, Ordering: ord.value }) : toast('Give the view a name.')),
        detail.Views.length > 1 ? btn('Delete this view', () => confirm('Delete this view? The franchise and its other views stay.') && act('DELETE', `${ctx.franchise.Id}/Views/${view.Id}`).then(() => { viewId = detail.Views[0].Id; draw(); })) : null));
  };

  const warnings = () => {
    const unstable = detail.Views.flatMap((v) => [...v.SectionOverrides.filter((o) => o.Key.SeasonNumber < 0).map((o) => 'a season setting'), ...v.EntryOverrides.filter((o) => o.Key.Season < 0).map(() => 'an episode setting'),
      ...v.Nodes.filter((n) => n.type === 'season' && n.SeasonNumber < 0).map(() => 'a season entry'), ...v.Nodes.filter((n) => n.Anchor && n.Anchor.Season < 0).map(() => 'an anchor')]);
    const missing = detail.Sources.filter((s) => s.Status !== 'Resolved').length;
    return [unstable.length ? h('p', { class: 'foWarn' }, `This franchise has ${unstable.length} reference(s) to unnumbered seasons (${[...new Set(unstable)].join(', ')}). Their position in Jellyfin's season order can change, so they may point at a different season later. They can be cleared or removed here but not created.`) : null,
      missing ? h('p', { class: 'foWarn' }, `${missing} source(s) are missing or need approval; see the Reconciliation list on this page.`) : null];
  };

  function draw() {
    if (!panel) { return; }
    const view = currentView();
    const scroll = panel.querySelector('.foPanelBody')?.scrollTop || 0;
    const body = h('div', { class: 'foPanelBody' },
      ...warnings(), viewForm(),
      h('h3', {}, `Entries in “${view.Name}”`),
      view.Nodes.length ? h('ul', { class: 'foNodes' }, view.Nodes.map((n, i) => nodeRow(n, i, null))) : h('p', {}, 'No entries.'),
      editing && flat(view).find((n) => n.Id === editing.Id) ? detailForm(flat(view).find((n) => n.Id === editing.Id)) : null,
      addForm());
    panel.replaceChildren(h('div', { class: 'foPanelHead' }, h('h2', {}, 'Edit “' + (detail?.Name || 'franchise') + '”'), h('button', { class: 'emby-button raised foBtn', onclick: close }, 'Done')), body);
    body.scrollTop = scroll;
  }
  const flat = (view) => view.Nodes.flatMap((n) => (n.type === 'group' ? [n, ...n.Children] : [n]));
  function close() { panel?.remove(); panel = null; ctx.onClose?.(changed); }

  panel = h('section', { class: 'foPanel foInline', 'aria-label': 'Edit franchise' }, h('div', { class: 'foStatus' }, h('div', { class: 'foSpinner' }), h('p', {}, 'Loading…')));
  ctx.container.replaceChildren(panel);
  try {
    await load();
    draw();
  } catch (e) { panel.replaceChildren(h('div', { class: 'foStatus' }, h('p', {}, 'The franchise could not be loaded for editing.'), btn('Close', close))); }
}
