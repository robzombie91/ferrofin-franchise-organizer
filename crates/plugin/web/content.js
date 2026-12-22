// The Content tab of a franchise: its members (series, movies, standalone episodes), with Add media, Relink, Review source and Remove. Changes here go
// through the franchise definition (one complete member list per save) and affect every viewing order.
import { h, plural } from './dom.js';
import { btn, chip, thumb, sheet, explain, dash } from './adminkit.js';

// ctx: { doc() (current definition), names ({ item id: item }), nameOf(source), canEdit(), commit(doc, change, message), confirm }
export function contentTab(ctx) {
  const doc = ctx.doc();
  const sources = doc.Sources;
  const grid = h('ul', { class: 'foAdmMembers', 'aria-label': 'Members' });
  const search = h('input', { type: 'search', class: 'foAdmInput', 'aria-label': 'Search members', placeholder: `Search ${plural(sources.length, 'member')}` });
  const issues = sources.filter((s) => s.Status !== 'Resolved').length;
  let onlyIssues = false;
  const render = () => {
    const text = search.value.trim().toLowerCase();
    const matches = sources.filter((s) => (!onlyIssues || s.Status !== 'Resolved') && ctx.nameOf(s).toLowerCase().includes(text));
    grid.replaceChildren(...matches.map((s) => {
      const item = s.ItemId ? ctx.names[dash(s.ItemId)] : null;
      const ok = s.Status === 'Resolved';
      return h('li', { class: `foAdmMember ${ok ? '' : 'issue'}`.trim() }, thumb(s.ItemId, ctx.nameOf(s), 48, 72),
        h('div', { class: 'foAdmMemberText' }, h('b', {}, ctx.nameOf(s)),
          h('small', {}, [item?.Type || s.Reference?.Kind, item?.ProductionYear].filter(Boolean).join(' · ')),
          chip(ok ? 'In library' : s.Status === 'Missing' ? 'Missing' : 'Needs approval', ok ? 'ok' : s.Status === 'Missing' ? 'bad' : 'warn', true)),
        h('div', { class: 'foAdmMemberActions' },
          btn(ok ? 'Relink' : 'Review source', () => findMedia(ctx, s), { disabled: !s.Reference && !s.Candidates?.length }),
          btn('Remove', () => remove(ctx, s), { kind: 'ghost', disabled: sources.length <= 1 })));
    }));
    if (!matches.length) { grid.replaceChildren(h('li', { class: 'foAdmHint' }, 'No matching members.')); }
  };
  search.addEventListener('input', render);
  const filters = h('div', { class: 'foAdmPills', role: 'group', 'aria-label': 'Show' },
    h('button', { type: 'button', class: 'foAdmPill', 'aria-pressed': 'true', onclick: (e) => { onlyIssues = false; mark(e); } }, `All ${sources.length}`),
    issues ? h('button', { type: 'button', class: 'foAdmPill warn', 'aria-pressed': 'false', onclick: (e) => { onlyIssues = true; mark(e); } }, `Needs review ${issues}`) : null);
  const mark = (e) => { for (const b of filters.querySelectorAll('button')) { b.setAttribute('aria-pressed', String(b === e.currentTarget)); } render(); };
  render();
  return h('div', { class: 'foAdmCards one' },
    h('section', { class: 'foAdmCard span' },
      h('div', { class: 'foAdmToolbar' }, search, filters, h('span', { class: 'grow' }), btn('Add media', () => findMedia(ctx), { kind: 'primary', icon: 'plus', disabled: sources.length >= 100 })),
      h('p', { class: 'foAdmHint' }, 'Changes here affect every viewing order. To change just one order, use Viewing orders.'), grid));
}

// Add a member, or relink a member to another item (with the candidates the resolver found).
export function findMedia(ctx, source = null) {
  if (!ctx.canEdit()) { return; }
  const doc = ctx.doc();
  const kind = source?.Reference?.Kind;
  const title = source ? `Relink ${ctx.nameOf(source)}` : 'Add media';
  const results = h('ul', { class: 'foAdmPickList', 'aria-live': 'polite', 'aria-label': 'Results' });
  const term = h('input', { type: 'search', class: 'foAdmInput', 'aria-label': 'Library title', placeholder: 'Search by title' });
  const types = kind ? [kind] : ['Series', 'Movie', 'Episode'];
  const filterType = h('select', { class: 'foAdmInput', 'aria-label': 'Media type' }, kind ? null : h('option', { value: types.join(',') }, 'All types'), types.map((t) => h('option', { value: t }, t)));
  let seq = 0;
  const row = (item) => {
    const id = item.ItemId || item.Id;
    const used = doc.Sources.some((s) => s.ItemId && dash(s.ItemId) === dash(id));
    const info = [item.SeriesName, item.Type || kind, item.ProductionYear, item.Path].filter(Boolean).join(' · ');
    const approve = async () => {
      s.close();
      const text = source
        ? `Use “${item.Name}” (${info || id}) for “${ctx.nameOf(source)}” in every viewing order? Existing placements and overrides will be kept.`
        : `Add “${item.Name}” to this franchise and every viewing order?`;
      if (await ctx.confirm({ title, text, ok: source ? 'Approve replacement' : 'Add media', danger: false })) {
        await ctx.commit(doc, { sourceId: source?.SourceId, itemId: id }, source ? 'Source relinked.' : 'Member added.');
      }
    };
    return h('li', { class: 'foAdmPick' }, thumb(id, item.Name, 32, 48), h('div', {}, h('b', {}, item.Name), h('small', {}, info || id)),
      btn(used ? 'Already linked' : source ? 'Review' : 'Add', approve, { disabled: used }));
  };
  const search = async (start = 0) => {
    const mine = ++seq;
    results.replaceChildren(h('li', { class: 'foAdmHint' }, 'Searching…'));
    try {
      const r = await ApiClient.getItems(ApiClient.getCurrentUserId(), { SearchTerm: term.value.trim(), Recursive: true,
        IncludeItemTypes: filterType.value, Fields: 'Path,ProductionYear,SeriesName', StartIndex: start, Limit: 20, EnableTotalRecordCount: true });
      if (mine !== seq) { return; }
      results.replaceChildren(...(r.Items.length ? r.Items.map(row) : [h('li', { class: 'foAdmHint' }, 'No matching titles.')]));
      const pages = h('li', { class: 'foAdmActions start' }, start ? btn('Previous', () => search(start - 20)) : null, start + 20 < r.TotalRecordCount ? btn('Next', () => search(start + 20)) : null);
      if (pages.children.length) { results.append(pages); }
    } catch (e) { if (mine === seq) { results.replaceChildren(h('li', { class: 'foWarning' }, await explain(e))); } }
  };
  const s = sheet(title, () => [
    source?.Reference?.Path ? h('p', { class: 'foAdmHint' }, `Previous location: ${source.Reference.Path}`) : null,
    source?.Candidates?.length ? h('div', { class: 'foAdmField' }, h('span', { class: 'foAdmLabel' }, 'Possible matches'), h('ul', { class: 'foAdmPickList' }, source.Candidates.map(row))) : null,
    !source || kind ? h('form', { class: 'foAdmToolbar', onsubmit: (e) => { e.preventDefault(); search(); } }, term, filterType, btn('Search', null, { type: 'submit' })) : null,
    !source || kind ? results : null], { wide: true });
  if (!source) { search(); }
}

async function remove(ctx, source) {
  if (!ctx.canEdit()) { return; }
  const doc = ctx.doc();
  if (await ctx.confirm({ title: `Remove “${ctx.nameOf(source)}”?`, text: 'This removes the member from every viewing order and clears its overrides and any placements anchored to it. Media files stay in your library.', ok: 'Remove member' })) {
    await ctx.commit(doc, { sourceId: source.SourceId }, 'Member removed.');
  }
}
