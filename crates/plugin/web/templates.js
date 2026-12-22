// Franchise templates in the dashboard (Phase 9.5.1, D-053): apply a template (preview, choices, new / replace / add, undo),
// save a franchise as a template, share it with the community, and browse the community collection.
// Text from templates, the library and GitHub is only ever shown as text (h() never sets HTML).
import { h, trapTab, plural } from './dom.js';

const BASE = 'Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Admin/';
export const REPO = 'robzombie91/jellyfin-franchise-organizer';
export const SUBMIT_FORM = `https://github.com/${REPO}/issues/new`;
export const MAX_PREFILL = 7000; // longer links are refused by browsers or GitHub; the template is copied instead
export const MAX_PASTE = 60000; // an issue holds at most 65,536 characters, with the form's headings; longer templates go in a gist
export const GIST_NEW = 'https://gist.github.com/';
// Shown on the community list and on the preview of a community template: the content comes from other users.
export const COMMUNITY_PREFIX = 'Community template · ';
export const COMMUNITY_WARNING = 'Community templates are made and shared by other Jellyfin users, not by Franchise Organizer. The maintainer looks them over before they are published, but cannot vouch for their names, descriptions or viewing orders. Check the preview before you apply one.';
export const isCommunity = (source) => typeof source === 'string' && source.startsWith(COMMUNITY_PREFIX);
const communityWarning = () => h('p', { class: 'foTplWarn', role: 'note' }, h('b', {}, 'Community content. '), COMMUNITY_WARNING);
const KIND_LABEL = { series: 'Series', movie: 'Movie', episode: 'Episode' };
const TYPES = { series: 'Series', movie: 'Movie', episode: 'Episode' };

// ---- pure helpers (tested in tests/web/templates.test.mjs)

// The starting choice of each title: the match when there is exactly one, nothing for several (the administrator picks), kept as missing otherwise.
export function defaultChoices(preview) {
  const out = {};
  for (const t of preview.Titles) {
    out[t.Key] = t.Status === 'Found' ? { use: 'Item', itemId: t.Candidates[0].ItemId } : t.Status === 'Ambiguous' ? { use: null } : { use: 'Missing' };
  }
  return out;
}

// What still has to be chosen before the template can be applied, or null.
export function blocking(preview, choices) {
  const open = preview.Titles.filter((t) => !choices[t.Key]?.use || (choices[t.Key].use === 'Item' && !choices[t.Key].itemId));
  if (open.length) { return `Choose what to use for ${open.length === 1 ? `“${label(open[0])}”` : plural(open.length, 'title')}.`; }
  const kept = preview.Titles.filter((t) => choices[t.Key].use !== 'Omit');
  if (!kept.length) { return 'Every title is left out. Keep or choose at least one.'; }
  return null;
}

export const choicesPayload = (choices) => Object.entries(choices).filter(([, c]) => c.use).map(([Key, c]) => ({ Key, Use: c.use, ...(c.use === 'Item' ? { ItemId: c.itemId } : {}) }));

export const label = (t) => t.Title || t.Key;

// Plain-language lines for "What will be created / change", from the preview and the choices.
export function outcome(preview, choices, mode) {
  const lines = [];
  const omitted = preview.Titles.filter((t) => choices[t.Key]?.use === 'Omit');
  preview.Orders.forEach((o, i) => {
    const parts = [plural(o.Entries, 'entry', 'entries')];
    if (o.Ranges) { parts.push(plural(o.Ranges, 'part of a season', 'parts of seasons')); }
    if (o.Anchors) { parts.push(plural(o.Anchors, 'film or special placed between episodes', 'films or specials placed between episodes')); }
    if (o.Groups) { parts.push(plural(o.Groups, 'group')); }
    if (o.Dates) { parts.push(plural(o.Dates, 'date correction')); }
    if (o.HiddenEpisodes) { parts.push(plural(o.HiddenEpisodes, 'hidden episode')); }
    const tags = [mode !== 'Add' && i === 0 ? 'default' : null, o.Chronological ? 'by release date' : null, o.Hidden ? 'hidden from users' : null].filter(Boolean);
    lines.push({ strong: o.Name, text: `${tags.length ? ` (${tags.join(', ')})` : ''}: ${parts.join(', ')}.` });
  });
  const missing = preview.Titles.filter((t) => choices[t.Key]?.use === 'Missing');
  if (missing.length) { lines.push({ text: `${plural(missing.length, 'title')} kept as missing: ${missing.map(label).join(', ')}. Viewers won’t see ${missing.length === 1 ? 'its' : 'their'} entries until ${missing.length === 1 ? 'it is' : 'they are'} in your library.` }); }
  if (omitted.length) {
    const lost = omitted.reduce((a, t) => ({ e: a.e + t.Dependents.Entries, a: a.a + t.Dependents.Anchors, d: a.d + t.Dependents.Dates, x: a.x + t.Dependents.HiddenEpisodes }), { e: 0, a: 0, d: 0, x: 0 });
    const what = [plural(lost.e, 'entry', 'entries'), lost.a ? `${plural(lost.a, 'film')} unanchored` : null, lost.d ? plural(lost.d, 'date correction') : null, lost.x ? plural(lost.x, 'hidden episode') : null].filter(Boolean);
    lines.push({ text: `Left out: ${omitted.map(label).join(', ')} (removes ${what.join(', ')}).` });
  }
  if (mode === 'Replace' && preview.Target) {
    const t = preview.Target;
    lines.push({ text: `Replaced in “${t.Name}”: ${[`${plural(t.Orders.length, 'viewing order')} (${t.Orders.join(', ')})`, plural(t.Entries, 'entry', 'entries'), t.Dates ? plural(t.Dates, 'date correction') : null, t.HiddenEpisodes ? plural(t.HiddenEpisodes, 'hidden episode') : null].filter(Boolean).join(', ')}. Kept: the collection, artwork, library and visibility settings.` });
    if (t.OrdersLost.length) { lines.push({ text: `Users who chose ${t.OrdersLost.map((n) => `“${n}”`).join(' or ')} return to the default order.` }); }
  }
  if (mode === 'Add' && preview.Target) { lines.push({ text: `“${preview.Target.Name}” keeps its ${plural(preview.Target.Orders.length, 'viewing order')}; these are added after them.` }); }
  return lines;
}

// The submission link: the issue form, prefilled with the template when the link stays short enough.
export function submitLink(template) {
  const title = `Template: ${template.name}`.slice(0, 200);
  const base = `${SUBMIT_FORM}?template=template-submission.yml&title=${encodeURIComponent(title)}`;
  const text = JSON.stringify(template, null, 2);
  const full = `${base}&template-json=${encodeURIComponent(text)}`;
  return full.length <= MAX_PREFILL ? { url: full, prefilled: true, gist: false } : { url: base, prefilled: false, gist: text.length > MAX_PASTE };
}

// Library search results ranked as suggestions for a missing title: same kind, then title closeness, then year.
export function rankSuggestions(title, items) {
  const norm = (s) => (s || '').toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '').replace(/[^a-z0-9]+/g, ' ').trim();
  const want = norm(title.Title || title.Key);
  const words = new Set(want.split(' ').filter(Boolean));
  const score = (item) => {
    const got = norm(item.Name);
    const common = got.split(' ').filter((w) => words.has(w)).length;
    return (got === want ? 100 : 0) + common * 10 - Math.abs((item.ProductionYear || title.Year || 0) - (title.Year || item.ProductionYear || 0));
  };
  return items.filter((i) => i.Type === TYPES[title.Kind]).map((i) => ({ item: i, score: score(i) })).filter((x) => x.score > 0)
    .sort((a, b) => b.score - a.score).slice(0, 3).map((x) => x.item);
}

// Which of a suggestion's provider IDs disagree with the template's (shown, so a different work is not picked by accident).
export function differingIds(title, item) {
  const ids = item.ProviderIds || {};
  return Object.entries(title.Ids || {}).filter(([k, v]) => { const mine = Object.entries(ids).find(([p]) => p.toLowerCase() === k.toLowerCase())?.[1]; return mine && mine !== v; }).map(([k]) => k);
}

// ---- server and library access

function api(method, path, body, etag, dataType = 'json') {
  const request = { type: method, url: ApiClient.getUrl(BASE + path), dataType };
  if (body !== undefined) { request.data = JSON.stringify(body); request.contentType = 'application/json'; }
  if (etag) { request.headers = { 'If-Match': etag }; }
  return ApiClient.ajax(request);
}

// The server's explanation of a refusal, when it sent one.
async function reason(e) {
  try { const body = typeof e?.json === 'function' ? await e.json() : null; if (body?.Detail || body?.detail) { return body.Detail || body.detail; } } catch { /* no body */ }
  return e?.status ? `The request failed (${e.status}).` : (e?.message || 'The request failed.');
}

const search = (term, kind, limit = 8) => ApiClient.getItems(ApiClient.getCurrentUserId(), { SearchTerm: term, IncludeItemTypes: TYPES[kind], Recursive: true, Limit: limit, Fields: 'ProviderIds,ProductionYear,Path', SortBy: 'SortName' }).then((r) => r.Items || []);

function download(name, text) {
  const link = h('a', { href: URL.createObjectURL(new Blob([text], { type: 'application/json' })), download: name });
  document.body.append(link); link.click(); link.remove();
  setTimeout(() => URL.revokeObjectURL(link.href), 60000);
}

export const fileName = (name) => `${(name || 'franchise').toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '').replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').slice(0, 60) || 'franchise'}.franchise-template.json`;

// ---- shared dialog shell

function modal(title, { wide = true, onClose } = {}) {
  const opener = document.activeElement;
  const body = h('div', { class: 'foTplBody' });
  const foot = h('div', { class: 'foRowActions foTplFoot' });
  const box = h('div', { class: wide ? 'foDialogWide foTplDialog' : 'foTplDialog' }, h('h3', {}, title), body, foot);
  const close = () => { bg.remove(); if (opener?.isConnected) { opener.focus(); } onClose?.(); };
  const bg = h('div', { class: 'foWsModal', role: 'dialog', 'aria-modal': 'true', 'aria-label': title, onkeydown: (e) => { if (e.key === 'Escape') { e.stopPropagation(); close(); } else { trapTab(e, bg); } } }, box);
  document.body.append(bg);
  return { bg, body, foot, close };
}

// The DOM's own replaceChildren() writes null as the text "null"; h() skips it, and so does this.
const fill = (el, ...kids) => el.replaceChildren(...kids.filter((k) => k != null && k !== false));

const button = (text, onclick, cls = '') => h('button', { type: 'button', class: `emby-button raised ${cls}`, onclick }, text);

function typedConfirm(title, lines, name, ok) {
  return new Promise((resolve) => {
    const m = modal(title, { wide: false, onClose: () => resolve(false) });
    const input = h('input', { type: 'text', class: 'foInput', 'aria-label': `Type ${name} to confirm`, placeholder: name });
    const yes = button(ok, () => { resolve(true); m.close(); }, 'button-delete');
    yes.disabled = true;
    input.addEventListener('input', () => { yes.disabled = input.value.trim() !== name.trim(); });
    m.body.append(h('ul', { class: 'foTplList' }, lines.map((l) => h('li', {}, l))),
      h('p', { class: 'foTplNote' }, 'You can undo this until the franchise is changed again.'),
      h('label', { class: 'foField' }, h('span', {}, 'Type ', h('b', {}, name), ' to confirm'), input));
    m.foot.append(yes, button('Cancel', () => m.close()));
    input.focus();
  });
}

// ---- applying a template

// ctx: { text (template JSON), source (file name or "community"), franchises ([{Id, Name, ETag}]), preset ({ mode, franchiseId }), onApplied(result, undo) }
export async function openApply(ctx) {
  let template;
  try { template = JSON.parse(ctx.text); } catch { throw new Error('This file is not valid JSON.'); }
  let mode = ctx.preset?.mode || 'New';
  let target = ctx.preset?.franchiseId || ctx.franchises[0]?.Id || null;
  let preview = await api('POST', 'Templates/Preview', { Template: template, Mode: 'New' });
  let choices = defaultChoices(preview);
  let newName = preview.Name;
  let busy = false;
  const m = modal('Apply template');
  const status = h('p', { class: 'foTplStatus', role: 'status' });
  const go = button('Create franchise', () => apply(), 'button-submit');
  const footNote = h('span', { class: 'foHint foTplGrow', 'aria-live': 'polite' });
  m.foot.append(footNote, button('Cancel', () => m.close()), go);

  const reload = async () => {
    busy = true; paint();
    try {
      const next = await api('POST', 'Templates/Preview', { Template: template, Mode: mode, ...(mode === 'New' ? {} : { FranchiseId: target }) });
      // Choices made so far stay; only titles without one start from the default.
      const fresh = defaultChoices(next);
      choices = Object.fromEntries(next.Titles.map((t) => [t.Key, choices[t.Key]?.use ? choices[t.Key] : fresh[t.Key]]));
      preview = next; status.textContent = '';
    } catch (e) { status.textContent = await reason(e); }
    busy = false; paint();
  };

  function header() {
    return h('div', { class: 'foWsCard foTplFile' },
      h('div', { class: 'foTplFileIcon', 'aria-hidden': 'true' }, '{ }'),
      h('div', { class: 'foTplGrow' },
        h('div', {}, h('b', {}, preview.Name), ' ', h('span', { class: 'foTplChip' }, 'template v1'), ' ', h('span', { class: 'foTplChip' }, plural(preview.Titles.length, 'title')), ' ', h('span', { class: 'foTplChip' }, plural(preview.Orders.length, 'viewing order'))),
        h('div', { class: 'foHint' }, ctx.source, preview.Description ? ` · “${preview.Description}”` : ''),
        isCommunity(ctx.source) ? communityWarning() : null));
  }

  function targets() {
    const option = (value, title, text, extra) => h('label', { class: 'foTplTarget' + (mode === value ? ' selected' : '') },
      h('span', { class: 'foTplTargetHead' }, h('input', { type: 'radio', name: 'foTplMode', value, checked: mode === value, disabled: value !== 'New' && !ctx.franchises.length, onchange: () => { mode = value; go.textContent = { New: 'Create franchise', Replace: 'Replace…', Add: 'Add orders' }[mode]; go.className = `emby-button raised ${mode === 'Replace' ? 'button-delete' : 'button-submit'}`; reload(); } }), ' ', title),
      h('span', { class: 'foHint' }, text), extra);
    const pick = () => h('select', { class: 'foInput', 'aria-label': 'Franchise', onchange: (e) => { target = e.target.value; if (mode !== 'New') { reload(); } } },
      ctx.franchises.map((f) => h('option', { value: f.Id, selected: f.Id === target }, f.Name)));
    return h('div', { class: 'foWsCard' }, h('h3', {}, 'Where should it go?'), h('div', { class: 'foTplTargets' },
      option('New', 'New franchise', 'Creates a franchise. Nothing existing changes.',
        h('input', { type: 'text', class: 'foInput', maxlength: 200, 'aria-label': 'Name of the new franchise', value: newName, oninput: (e) => { newName = e.target.value; } })),
      option('Replace', 'Replace an existing franchise', 'Its titles and viewing orders become the template’s. Collection, artwork and settings stay.', ctx.franchises.length ? pick() : h('span', { class: 'foHint' }, 'You have no franchises yet.')),
      option('Add', 'Add the template’s orders', 'Keeps your orders and adds the template’s, with any titles they need.', ctx.franchises.length ? pick() : null)));
  }

  function titleRow(t) {
    const c = choices[t.Key];
    const set = (next) => { choices = { ...choices, [t.Key]: next }; paint(); };
    const radio = (checked, onchange, ...kids) => h('label', { class: 'foTplOpt' }, h('input', { type: 'radio', name: `foTpl-${t.Key}`, checked, onchange }), ' ', ...kids);
    const ids = Object.entries(t.Ids).map(([k, v]) => `${k} ${v}`).join(' · ') || 'no provider IDs';
    const statusText = { Found: 'Found', Ambiguous: 'Choose one', Missing: 'Missing' }[t.Status];
    const right = h('div', { class: 'foTplChoices' });
    if (t.Status === 'Found') {
      const item = t.Candidates[0];
      right.append(radio(c.use === 'Item', () => set({ use: 'Item', itemId: item.ItemId }), h('span', {}, item.Name, item.Year ? ` (${item.Year})` : ''), ' ', h('span', { class: 'foHint' }, item.Path || '')));
    } else if (t.Status === 'Ambiguous') {
      right.append(h('div', { class: 'foHint' }, 'Several items share these IDs. Pick the one to use.'));
      t.Candidates.forEach((item) => right.append(radio(c.use === 'Item' && c.itemId === item.ItemId, () => set({ use: 'Item', itemId: item.ItemId }), h('span', {}, item.Name, item.Year ? ` (${item.Year})` : ''), ' ', h('span', { class: 'foHint' }, item.Path || ''))));
    } else {
      right.append(h('div', { class: 'foHint' }, Object.keys(t.Ids).length ? `No item has ${ids}. A suggestion is used only if you pick it.` : 'This title has no provider IDs, so it can only be chosen by hand.'));
      right.append(radio(c.use === 'Missing', () => set({ use: 'Missing' }), h('b', {}, 'Keep as missing'), ' ', h('span', { class: 'foHint' }, Object.keys(t.Ids).length ? '· its entries stay and appear once you add it' : '· its entries stay, but it will not be matched automatically')));
      const sugg = h('div', { class: 'foTplSuggestions' }, h('span', { class: 'foHint' }, 'Looking for similar titles…'));
      right.append(sugg);
      suggestions(t).then((items) => {
        sugg.replaceChildren(...items.map((item) => {
          const differ = differingIds(t, item);
          return radio(c.use === 'Item' && c.itemId === item.Id, () => set({ use: 'Item', itemId: item.Id, name: item.Name }), 'Suggestion: ', h('span', {}, item.Name, item.ProductionYear ? ` (${item.ProductionYear})` : ''), ' ',
            h('span', { class: 'foHint' }, differ.length ? `· ${differ.join(', ')} differs` : '· no conflicting IDs'));
        }));
      });
    }
    right.append(finder(t, c, set));
    const d = t.Dependents;
    const loses = [plural(d.Entries, 'entry', 'entries'), d.Anchors ? `${plural(d.Anchors, 'film')} unanchored` : null, d.Dates ? plural(d.Dates, 'date correction') : null, d.HiddenEpisodes ? plural(d.HiddenEpisodes, 'hidden episode') : null].filter(Boolean).join(', ');
    right.append(radio(c.use === 'Omit', () => set({ use: 'Omit' }), 'Leave out ', h('span', { class: 'foHint' }, `· removes ${loses}`)));
    return h('tr', {},
      h('td', {}, h('div', { class: 'foTplKind' }, KIND_LABEL[t.Kind]), h('b', {}, label(t)), t.Year ? ` (${t.Year})` : '', h('div', { class: 'foTplIds' }, ids)),
      h('td', {}, h('span', { class: `foTplStatusDot ${t.Status.toLowerCase()}` }, statusText)),
      h('td', {}, right));
  }

  const suggestionCache = new Map();
  function suggestions(t) {
    if (!suggestionCache.has(t.Key)) {
      const term = (t.Title || t.Key).split(':')[0].trim();
      suggestionCache.set(t.Key, search(term, t.Kind).then((items) => rankSuggestions(t, items)).catch(() => []));
    }
    return suggestionCache.get(t.Key);
  }

  function finder(t, c, set) {
    const chosenElsewhere = c.use === 'Item' && c.name && !t.Candidates.some((x) => x.ItemId === c.itemId);
    const results = h('div', { class: 'foTplFound' });
    const input = h('input', { type: 'search', class: 'foInput', placeholder: 'Search your library', 'aria-label': `Find an item for ${label(t)}`,
      onkeydown: (e) => { if (e.key === 'Enter') { e.preventDefault(); find(); } } });
    const find = async () => {
      const term = input.value.trim(); if (!term) { return; }
      results.replaceChildren(h('span', { class: 'foHint' }, 'Searching…'));
      try {
        const items = await search(term, t.Kind);
        results.replaceChildren(...(items.length ? items.map((item) => button(`${item.Name}${item.ProductionYear ? ` (${item.ProductionYear})` : ''}`, () => set({ use: 'Item', itemId: item.Id, name: item.Name }))) : [h('span', { class: 'foHint' }, `No ${t.Kind} found.`)]));
      } catch (e) { results.replaceChildren(h('span', { class: 'foHint' }, await reason(e))); }
    };
    return h('div', { class: 'foTplOpt foTplFinder' },
      chosenElsewhere ? h('div', {}, h('input', { type: 'radio', checked: true, name: `foTpl-${t.Key}`, 'aria-label': 'Chosen item' }), ' Chosen: ', h('b', {}, c.name)) : null,
      h('details', {}, h('summary', {}, 'Find an item…'), h('div', { class: 'foFormRow' }, input, button('Search', find)), results));
  }

  function paint() {
    const counts = { Found: 0, Ambiguous: 0, Missing: 0 };
    preview.Titles.forEach((t) => { counts[t.Status]++; });
    const lines = outcome(preview, choices, mode);
    const block = blocking(preview, choices);
    go.disabled = busy || !!block || (mode !== 'New' && !target);
    footNote.textContent = block || 'Checked again on the server when you confirm.'; // next to the button it explains, not below the fold
    footNote.classList.toggle('foTplBlocked', !!block);
    fill(m.body,
      h('p', { class: 'foHint' }, 'Nothing is written until you confirm. Your media, metadata and files are never changed.'),
      header(), targets(),
      h('div', { class: 'foWsCard' }, h('h3', {}, 'Titles in your library'),
        h('div', { class: 'foTplSummary' }, counts.Found ? h('span', { class: 'foTplPill found' }, `${counts.Found} found`) : null, counts.Ambiguous ? h('span', { class: 'foTplPill ambiguous' }, `${counts.Ambiguous} to choose`) : null, counts.Missing ? h('span', { class: 'foTplPill missing' }, `${counts.Missing} missing`) : null),
        h('table', { class: 'foTplTable' }, h('thead', {}, h('tr', {}, h('th', {}, 'Template title'), h('th', {}, 'Status'), h('th', {}, 'In your library'))), h('tbody', {}, preview.Titles.map(titleRow)))),
      h('div', { class: 'foWsCard' }, h('h3', {}, mode === 'New' ? 'What will be created' : mode === 'Replace' ? `What will change in “${preview.Target?.Name ?? ''}”` : `What will be added to “${preview.Target?.Name ?? ''}”`),
        h('ul', { class: 'foTplList' }, lines.map((l) => h('li', {}, l.strong ? h('b', {}, l.strong) : null, l.text)))),
      block ? h('p', { class: 'foWarning', role: 'status' }, block) : null,
      status);
  }

  async function apply() {
    if (busy) { return; }
    const body = { Template: template, Mode: mode, Choices: choicesPayload(choices) };
    if (mode === 'New') { body.Name = newName.trim(); } else { body.FranchiseId = target; }
    if (mode === 'Replace') {
      const t = preview.Target;
      const ok = await typedConfirm(`Replace “${t.Name}”?`, outcome(preview, choices, mode).slice(-2).map((l) => l.text), t.Name, 'Replace');
      if (!ok) { return; }
      body.Confirm = t.Name;
    }
    busy = true; paint(); status.textContent = 'Applying…';
    try {
      const result = await api('POST', 'Templates/Apply', body, mode === 'New' ? undefined : preview.Target.ETag);
      m.close();
      const undo = result.Before == null ? null : () => api('POST', 'Templates/Undo', { FranchiseId: result.FranchiseId, Before: result.Before, Applied: result.Applied });
      ctx.onApplied?.(result, undo, mode);
    } catch (e) {
      busy = false; status.textContent = await reason(e); paint();
    }
  }

  paint();
  m.body.querySelector('input')?.focus();
  return m;
}

// ---- saving and sharing

// ctx: { franchiseId, name }
export async function openShare(ctx) {
  const m = modal(`Save “${ctx.name}” as a template`);
  m.body.append(h('p', { class: 'foHint' }, 'Loading…'));
  let exported;
  try { exported = await api('GET', `Templates/Export/${ctx.franchiseId}`); } catch (e) { m.body.replaceChildren(h('p', { class: 'foWarning' }, await reason(e))); m.foot.append(button('Close', () => m.close())); return m; }
  const template = toTemplateJson(exported.Template);
  const description = h('textarea', { class: 'foInput foDescription', rows: 3, maxlength: 2000, 'aria-label': 'Description', placeholder: 'What this template is for: the viewing order it gives, which versions or cuts it expects…' }, template.description || '');
  const current = () => { const t = { ...template }; const d = description.value.trim(); if (d) { t.description = d; } else { delete t.description; } return t; };
  const note = h('p', { class: 'foTplStatus', role: 'status' });
  fill(m.body,
    h('p', {}, 'A template holds the franchise name, its titles (name, year, TMDB/TVDB/IMDb IDs) and its viewing orders. It never holds file paths, item IDs, artwork, users or watch history.'),
    h('div', { class: 'foWsCard' }, h('h3', {}, 'Titles'), h('ul', { class: 'foTplList' }, template.titles.map((t) => h('li', {}, h('b', {}, t.title || t.key), t.year ? ` (${t.year})` : '', ' ', h('span', { class: 'foTplIds' }, Object.entries(t.ids).map(([k, v]) => `${k} ${v}`).join(' · ') || 'no IDs'))))),
    h('div', { class: 'foWsCard' }, h('h3', {}, 'Viewing orders'), h('ul', { class: 'foTplList' }, template.orders.map((o) => h('li', {}, h('b', {}, o.name), ` · ${plural(o.entries.length, 'entry', 'entries')}`)))),
    exported.Warnings.length ? h('div', { class: 'foWsBanner fail' }, h('b', {}, 'Check before sharing'), h('ul', { class: 'foTplList' }, exported.Warnings.map((w) => h('li', {}, w)))) : null,
    h('label', { class: 'foField' }, h('span', {}, 'Description (optional, shown to others)'), description),
    h('div', { class: 'foWsCard' }, h('h3', {}, 'Share with the community'),
      h('p', { class: 'foHint' }, 'Submitting opens a form on GitHub (you need a GitHub account). The template is checked automatically and reviewed by the maintainer before it is published. Once published, anyone can vote 👍 or 👎 and review it there, and every server can find it under Browse community templates.')),
    note);
  m.foot.append(
    button('Download template', () => { download(fileName(template.name), JSON.stringify(current(), null, 2)); note.textContent = 'Template downloaded.'; }),
    button('Submit to the community…', async () => {
      const t = current();
      const text = JSON.stringify(t, null, 2);
      const link = submitLink(t);
      if (link.gist) {
        // Too long for an issue: the file goes in a gist, and the form gets its link.
        download(fileName(t.name), text);
        window.open(link.url, '_blank', 'noopener,noreferrer');
        fill(note, `The submission form opened in a new tab. Your template (${Math.ceil(text.length / 1024)} KB) is too long for the form, so it was downloaded: `,
          h('a', { href: GIST_NEW, target: '_blank', rel: 'noopener noreferrer' }, 'create a gist'),
          ' with that file as its only file (secret is fine), then paste the gist’s link into the form’s Template link field.');
        return;
      }
      let copied = false;
      try { await navigator.clipboard.writeText(text); copied = true; } catch { /* the download below covers it */ }
      if (!link.prefilled && !copied) { download(fileName(t.name), text); }
      window.open(link.url, '_blank', 'noopener,noreferrer');
      note.textContent = link.prefilled ? 'The submission form opened in a new tab with your template filled in. Check it and press Create.'
        : copied ? 'The submission form opened in a new tab. Your template is too long to fill in automatically: it was copied, so paste it into the Template field.'
          : 'The submission form opened in a new tab. Your template was downloaded: paste its contents into the Template field.';
    }, 'button-submit'),
    button('Close', () => m.close()));
  description.focus();
  return m;
}

// The server's export (PascalCase records) as the file format (camelCase, defaults left out).
export function toTemplateJson(t) {
  const clean = (o) => {
    if (Array.isArray(o)) { return o.map(clean); }
    if (o && typeof o === 'object') {
      const out = {};
      for (const [k, v] of Object.entries(o)) {
        if (v === null || v === undefined || v === false) { continue; }
        const key = k[0].toLowerCase() + k.slice(1);
        out[key] = (k === 'Ids' || k === 'SeasonNames') ? { ...v } : clean(v);
      }
      return out;
    }
    return o;
  };
  const out = clean(t);
  return { format: out.format, templateVersion: out.templateVersion, name: out.name, ...(out.description ? { description: out.description } : {}), titles: out.titles, orders: out.orders };
}

// ---- the community collection

// ctx: { onUse(text, name) }
export async function openCommunity(ctx) {
  const m = modal('Community templates');
  const list = h('div', { class: 'foTplCommunity' });
  const note = h('p', { class: 'foTplStatus', role: 'status' });
  const load = async (refresh) => {
    list.replaceChildren(h('p', { class: 'foHint' }, 'Loading from GitHub…'));
    try {
      const listing = await api('GET', `Templates/Community${refresh ? '?refresh=true' : ''}`);
      const when = listing.GeneratedAt ? new Date(listing.GeneratedAt).toLocaleString() : '';
      list.replaceChildren(
        h('p', { class: 'foHint' }, `${plural(listing.Templates.length, 'template')} · votes and reviews as of ${when}`),
        ...(listing.Templates.length ? listing.Templates.map(card) : [h('p', {}, 'No templates are published yet. Be the first: open a franchise, then Save as template.')]));
    } catch (e) { list.replaceChildren(h('p', { class: 'foWarning' }, await reason(e))); }
  };
  const card = ({ Template: t, ReviewUrl }) => h('div', { class: 'foWsCard foTplCard' },
    h('div', { class: 'foTplCardHead' }, h('b', {}, t.Name), h('span', { class: 'foTplVotes', 'aria-label': `${t.VotesUp} up votes, ${t.VotesDown} down votes` }, `👍 ${t.VotesUp}  👎 ${t.VotesDown}`)),
    t.Description ? h('p', {}, t.Description) : null,
    h('div', { class: 'foHint' }, [plural(t.Titles, 'title'), plural(t.Orders, 'viewing order'), t.Rating ? `★ ${t.Rating.toFixed(1)} from ${plural(t.Ratings, 'rating')}` : 'not rated yet', plural(t.Reviews, 'review'), t.Submitter ? `shared by ${t.Submitter}` : null].filter(Boolean).join(' · ')),
    (t.LatestReviews || []).length ? h('ul', { class: 'foTplReviews' }, t.LatestReviews.map((r) => h('li', {}, h('b', {}, r.Author), r.Rating ? ` ★${r.Rating}` : '', ': ', r.Text))) : null,
    h('div', { class: 'foRowActions' },
      button('Preview and apply…', async () => {
        note.textContent = 'Downloading…';
        try { const text = await api('GET', `Templates/Community/${encodeURIComponent(t.Slug)}`, undefined, undefined, 'text'); note.textContent = ''; m.close(); ctx.onUse(text, `${COMMUNITY_PREFIX}${t.Name}`); } catch (e) { note.textContent = await reason(e); }
      }, 'button-submit'),
      h('a', { class: 'emby-button raised', href: ReviewUrl, target: '_blank', rel: 'noopener noreferrer' }, 'Vote or review on GitHub')));
  m.body.append(
    communityWarning(),
    h('p', { class: 'foHint' }, 'Opening this list contacts GitHub; nothing about your library is sent. A template is previewed against your own library before anything is created.'),
    h('p', { class: 'foHint' }, 'To vote or review, open a template on GitHub: react 👍 or 👎, or comment with your experience (add “/rate 1-5” to rate it). Counts here update within a day.'),
    list, note);
  m.foot.append(button('Refresh', () => load(true)), h('a', { class: 'emby-button raised', href: `${SUBMIT_FORM}?template=template-submission.yml`, target: '_blank', rel: 'noopener noreferrer' }, 'Submit a template'), button('Close', () => m.close()));
  await load(false);
  return m;
}
