// New franchise (1.0.0.5): a dialog instead of a box above the list. Name, the series and movies to start with, and a summary of the defaults the franchise
// starts with (Plugin settings → New franchise defaults). Creating syncs the collection at once.
import { h, plural } from './dom.js';
import { ADMIN, api, explain, btn, chip, sheet, thumb } from './adminkit.js';
import { defaultsSummary, draftOf } from './settings.js';

export function openNewFranchise({ libs, onCreated, onSettings }) {
  let picked = [], found = null, seq = 0, problem = null, working = false, defaults = null;
  const name = h('input', { type: 'text', class: 'foAdmInput', maxlength: 200, placeholder: 'For example: Marvel Cinematic Universe', autofocus: true, 'aria-label': 'Franchise name' });
  const term = h('input', { type: 'search', class: 'foAdmInput', placeholder: 'Search series and movies', 'aria-label': 'Search series and movies' });
  const results = h('ul', { class: 'foAdmPickList', 'aria-label': 'Search results', 'aria-live': 'polite' });
  const chosen = h('ol', { class: 'foAdmPickList chosen', 'aria-label': 'Selected series and movies' });
  const summary = h('div', { class: 'foAdmChipList' }, h('span', { class: 'foAdmHint' }, 'Loading the defaults…'));
  const note = h('p', { class: 'foWarning', role: 'alert', hidden: true });
  const create = btn('Create franchise', () => submit(), { kind: 'primary' });

  const info = (item) => [item.Type === 'Movie' ? 'Movie' : 'Series', item.ProductionYear].filter(Boolean).join(' · ');
  const row = (item, action) => h('li', { class: 'foAdmPick' }, thumb(item.Id, item.Name, 32, 48), h('div', {}, h('b', {}, item.Name), h('small', {}, info(item))), action);
  const paint = () => {
    results.replaceChildren(...(found === null ? [] : found.length ? found.map((item) => {
      const has = picked.some((p) => p.Id === item.Id);
      return row(item, btn(has ? 'Added' : 'Add', () => { if (!has) { picked.push(item); paint(); } }, { disabled: has, icon: has ? 'check' : 'plus', aria: `${has ? 'Added' : 'Add'} ${item.Name}` }));
    }) : [h('li', { class: 'foAdmHint' }, 'No series or movies found.')]));
    chosen.replaceChildren(...(picked.length ? picked.map((item, i) => row(item, btn(null, () => { picked.splice(i, 1); paint(); }, { icon: 'close', kind: 'ghost', aria: `Remove ${item.Name}` })))
      : [h('li', { class: 'foAdmHint' }, 'Nothing selected yet. Search above and add at least one series or movie.')]));
    create.disabled = working;
    create.querySelector('span').textContent = working ? 'Creating…' : picked.length ? `Create with ${plural(picked.length, 'title')}` : 'Create franchise';
    note.hidden = !problem; note.textContent = problem || '';
  };
  const search = async () => {
    const mine = ++seq; const text = term.value.trim();
    if (!text) { found = null; paint(); return; }
    try {
      const r = await ApiClient.getItems(ApiClient.getCurrentUserId(), { IncludeItemTypes: 'Series,Movie', Recursive: true, SearchTerm: text, Limit: 20, SortBy: 'SortName', Fields: 'ProductionYear' });
      if (mine === seq) { found = r.Items; paint(); }
    } catch (e) { if (mine === seq) { problem = await explain(e); paint(); } }
  };
  let timer = null;
  term.addEventListener('input', () => { clearTimeout(timer); timer = setTimeout(search, 300); });
  term.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); clearTimeout(timer); search(); } });

  const submit = async () => {
    const n = name.value.trim();
    if (!n) { problem = 'Give the franchise a name.'; paint(); name.focus(); return; }
    if (!picked.length) { problem = 'Add at least one series or movie.'; paint(); term.focus(); return; }
    working = true; problem = null; paint();
    try {
      const result = await api('POST', ADMIN + 'Franchises', { Name: n, SeriesIds: picked.map((p) => p.Id) });
      s.close();
      onCreated?.(result);
    } catch (e) { working = false; problem = await explain(e); paint(); }
  };

  const s = sheet('New franchise', () => [
    h('div', { class: 'foAdmField' }, h('label', { for: 'foNewName' }, 'Name'), Object.assign(name, { id: 'foNewName' })),
    h('div', { class: 'foAdmField' }, h('label', { for: 'foNewSearch' }, 'Series and movies'), Object.assign(term, { id: 'foNewSearch' }), results),
    h('div', { class: 'foAdmField' }, h('span', { class: 'foAdmLabel' }, 'Selected, in order'), chosen),
    h('div', { class: 'foAdmField foAdmStarts' }, h('span', { class: 'foAdmLabel' }, 'It starts with'), summary,
      h('p', { class: 'foAdmHint' }, 'Change these under ', h('a', { href: '#', onclick: (e) => { e.preventDefault(); s.close(); onSettings?.(); } }, 'Plugin settings → New franchise defaults'), '.')),
    note,
    h('div', { class: 'foAdmActions' }, btn('Cancel', () => s.close()), create)], { wide: true });
  paint();
  api('GET', ADMIN + 'Settings').then((d) => { defaults = d; summary.replaceChildren(...defaultsSummary(draftOf(d.Defaults), libs).map((t) => chip(t))); })
    .catch(() => { summary.replaceChildren(h('span', { class: 'foAdmHint' }, 'The defaults could not be read; the franchise still gets them.')); });
  return { close: () => s.close(), get defaults() { return defaults; } };
}
