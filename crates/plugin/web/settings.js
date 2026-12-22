// Plugin settings (1.0.0.5): what new franchises start with, sync, backup and cleanup before uninstalling. One screen of the administration page, beside the
// franchise workspace. The defaults are a draft with their own Save; everything else acts at once.
import { BROWSE_MODES, h, plural } from './dom.js';
import { importFile as sendImport } from './ferrofin.js';
import { ADMIN, api, explain, btn, chip, svg, switchRow, pills, field, card, sheet, confirmDialog, dash, timeText } from './adminkit.js';

const SETTINGS = ADMIN + 'Settings';
export const VIEWERS = [['all', 'All viewing modes'], ['seasons', 'Seasons and Shows only'], ['disabled', 'Disabled']];
export const PARTS = [['card', 'Library card and hidden originals'], ['libraries', 'Libraries the card is shown in'], ['modes', 'Viewing modes and default mode'], ['viewer', 'Inline episode viewer']];
const modeName = (m) => BROWSE_MODES.find(([k]) => k === m)?.[1] || m;

export const draftOf = (d) => ({ showInLibrary: d.ShowInLibrary !== false, hideOriginals: !!d.HideOriginals && d.ShowInLibrary !== false, libs: (d.DisplayLibraryIds || []).map(dash),
  hiddenModes: [...(d.HiddenModes || [])], defaultMode: d.DefaultMode || '', inlineViewer: d.InlineViewer || 'seasons', matchCollection: !!d.MatchCollection });

// What a new franchise gets, in short phrases (the side card, the New franchise dialog). Pure: tested in tests/web/admin.test.mjs.
export function defaultsSummary(d, libs = []) {
  const out = [];
  if (!d.showInLibrary) { out.push('No library card'); } else {
    const names = d.libs.map((id) => libs.find((l) => dash(l.ItemId) === id)?.Name).filter(Boolean);
    out.push(names.length ? `Card in ${names.join(', ')}` : 'Card shown automatically');
    out.push(d.hideOriginals ? 'Originals hidden' : 'Originals visible');
  }
  const shown = BROWSE_MODES.filter(([m]) => !d.hiddenModes.includes(m));
  out.push(shown.length === BROWSE_MODES.length ? 'All viewing modes' : `${shown.length} of ${BROWSE_MODES.length} viewing modes`);
  out.push(d.defaultMode ? `Opens in ${modeName(d.defaultMode)}` : 'Opens in the automatic mode');
  out.push(`Inline viewer: ${VIEWERS.find(([v]) => v === d.inlineViewer)?.[1] || d.inlineViewer}`);
  if (d.matchCollection) { out.push('Matched on TMDB when the movies agree'); }
  return out;
}

// Which parts of the defaults draft changed, in words, for the save bar. Pure.
export function defaultsChanges(d, base) {
  const labels = { showInLibrary: 'library card', hideOriginals: 'hidden originals', libs: 'card libraries', hiddenModes: 'viewing modes', defaultMode: 'default mode', inlineViewer: 'inline viewer', matchCollection: 'TMDB match' };
  return Object.keys(labels).filter((k) => JSON.stringify(d[k]) !== JSON.stringify(base[k])).map((k) => labels[k]);
}

// The words for a list of changed parts: "Description and library card changed". Pure.
export function changedText(parts) {
  if (!parts.length) { return ''; }
  const list = parts.length === 1 ? parts[0] : `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}`;
  return `${list[0].toUpperCase()}${list.slice(1)} changed`;
}

// "Automatic" or any set of libraries: choosing Automatic clears the libraries, choosing a library leaves Automatic.
export function libraryPills(libs, chosen, onchange, disabled = false) {
  return h('div', { class: 'foAdmPills', role: 'group', 'aria-label': 'Libraries the card is shown in' },
    h('button', { type: 'button', class: 'foAdmPill', 'aria-pressed': String(!chosen.length), disabled, onclick: () => onchange([]) }, 'Automatic'),
    libs.map((l) => { const id = dash(l.ItemId); return h('button', { type: 'button', class: 'foAdmPill', 'aria-pressed': String(chosen.includes(id)), disabled,
      onclick: () => onchange(chosen.includes(id) ? chosen.filter((x) => x !== id) : [...chosen, id]) }, l.Name); }));
}

export function createSettings({ libs, say, onChanged, onLeave }) {
  const el = h('div', { class: 'foAdmSettings' });
  let data = null, draft = null, base = null, status = null, banner = null, error = null, gone = false, busy = false;
  const dirty = () => !!draft && JSON.stringify(draft) !== base;

  const load = async () => {
    try {
      [data, status] = await Promise.all([api('GET', SETTINGS), api('GET', ADMIN + 'Reconciliation').catch(() => null)]);
      draft = draftOf(data.Defaults); base = JSON.stringify(draft); error = null;
    } catch (e) { error = await explain(e); }
    draw();
  };
  const note = (kind, text) => { banner = { kind, text }; draw(); if (kind === 'ok') { say?.(text); } };

  const saveDefaults = async () => {
    busy = true; draw();
    try {
      data = await api('PUT', SETTINGS + '/Defaults', { ShowInLibrary: draft.showInLibrary, HideOriginals: draft.hideOriginals && draft.showInLibrary,
        DisplayLibraryIds: libs.filter((l) => draft.libs.includes(dash(l.ItemId))).map((l) => l.ItemId), HiddenModes: draft.hiddenModes, DefaultMode: draft.defaultMode,
        InlineViewer: draft.inlineViewer, MatchCollection: draft.matchCollection }, data.DefaultsVersion);
      draft = draftOf(data.Defaults); base = JSON.stringify(draft); busy = false;
      note('ok', 'Defaults saved. They apply to franchises created from now on.');
    } catch (e) {
      busy = false;
      if (e?.status === 412) { note('fail', 'The defaults were changed elsewhere since you opened them. Nothing was saved; reload the page to see the latest.'); } else { note('fail', await explain(e)); }
    }
  };
  const resetDefaults = async () => {
    if (!(await confirmDialog({ title: 'Restore the built-in defaults?', text: 'New franchises will start with the card shown automatically, nothing hidden, every viewing mode, and the inline viewer for Seasons and Shows. Existing franchises are not changed.', ok: 'Restore defaults', danger: false }))) { return; }
    try { data = await api('DELETE', SETTINGS + '/Defaults', undefined, data.DefaultsVersion); draft = draftOf(data.Defaults); base = JSON.stringify(draft); note('ok', 'Built-in defaults restored.'); } catch (e) { note('fail', await explain(e)); }
  };

  // Apply to existing franchises: choose parts, see every franchise that would change, then apply.
  const applyExisting = () => {
    if (dirty()) { note('fail', 'Save or cancel your changes to the defaults first: the saved defaults are what gets applied.'); return; }
    let parts = ['card', 'viewer'], preview = null, working = false, problem = null;
    const s = sheet('Apply the defaults to existing franchises', () => []);
    const paint = () => {
      s.body.replaceChildren(...[
        h('p', { class: 'foAdmHint' }, 'Choose what to copy from the defaults. Descriptions, sort names, artwork, members and viewing orders are never changed.'),
        h('div', { class: 'foAdmChecks' }, PARTS.map(([k, t]) => h('label', { class: 'foAdmCheck' },
          h('input', { type: 'checkbox', checked: parts.includes(k), onchange: (e) => { parts = e.target.checked ? [...parts, k] : parts.filter((x) => x !== k); preview = null; paint(); } }), ' ', t))),
        problem ? h('p', { class: 'foWarning', role: 'alert' }, problem) : null,
        preview === null ? null : preview.Franchises.length === 0
          ? h('p', { role: 'status' }, 'Every franchise already matches these defaults.')
          : h('div', {}, h('p', { role: 'status' }, `${plural(preview.Franchises.length, 'franchise')} will change:`),
            h('ul', { class: 'foAdmPreviewList' }, preview.Franchises.map((f) => h('li', {}, h('b', {}, f.Name), ' ', h('span', { class: 'foAdmHint' }, f.Fields.map((x) => PARTS.find(([k]) => k === x)?.[1].toLowerCase() || x).join(', ')))))),
        h('div', { class: 'foAdmActions' }, btn('Cancel', () => s.close()),
          preview?.Franchises.length ? btn(working ? 'Applying…' : `Apply to ${plural(preview.Franchises.length, 'franchise')}`, run, { kind: 'primary', disabled: working })
            : btn(working ? 'Checking…' : 'Preview', check, { kind: 'primary', disabled: working || !parts.length }))].filter(Boolean));
    };
    const check = async () => { working = true; problem = null; paint(); try { preview = await api('POST', SETTINGS + '/Defaults/Apply', { Fields: parts, Preview: true }); } catch (e) { problem = await explain(e); } working = false; paint(); };
    const run = async () => {
      working = true; paint();
      try {
        const r = await api('POST', SETTINGS + '/Defaults/Apply', { Fields: parts, Preview: false });
        s.close();
        note(r.Failed.length ? 'fail' : 'ok', r.Failed.length ? `Applied to ${r.Franchises.length - r.Failed.length}; ${r.Failed.length} could not be changed.` : `Defaults applied to ${plural(r.Franchises.length, 'franchise')}.`);
        onChanged?.();
      } catch (e) { working = false; problem = await explain(e); paint(); }
    };
    paint();
  };

  const syncNow = async () => { busy = true; draw(); try { status = await api('POST', ADMIN + 'Reconciliation'); busy = false; note('ok', 'Every franchise was synced.'); onChanged?.(); } catch (e) { busy = false; note('fail', await explain(e)); } };
  const exportAll = async () => {
    try {
      const text = await api('GET', ADMIN + 'Export', undefined, undefined, 'text');
      const link = h('a', { href: URL.createObjectURL(new Blob([text], { type: 'application/json' })), download: 'franchise-organizer-export.json' });
      document.body.append(link); link.click(); link.remove();
      // Revoked later: some browsers start reading the file only after click() returns, and an early revoke cancels the download.
      setTimeout(() => URL.revokeObjectURL(link.href), 60000);
      note('ok', 'Export downloaded.');
    } catch (e) { note('fail', await explain(e)); }
  };
  const importFile = h('input', { type: 'file', accept: 'application/json,.json', hidden: true, onchange: async (e) => {
    const file = e.target.files[0]; e.target.value = '';
    if (!file) { return; }
    try {
      const r = await sendImport(await file.text());
      note('ok', `Restored ${plural(r.Restored.length, 'franchise')}, skipped ${r.Skipped.length} that already exist${r.Skipped.length === 1 ? 's' : ''}. Restored franchises start with the new franchise defaults.`);
      if (r.Restored.length) { onChanged?.(); }
    } catch (x) { note('fail', await explain(x)); }
  } });
  const cleanup = async () => {
    if (!(await confirmDialog({ title: 'Clean up collections?', text: 'Deletes every collection Franchise Organizer owns and stops creating them. Franchise definitions and your media are kept; Resume creates the collections again.', ok: 'Clean up collections', typed: 'CLEAN UP' }))) { return; }
    try { const r = await api('POST', ADMIN + 'Cleanup', { Confirm: true }); status = await api('GET', ADMIN + 'Reconciliation').catch(() => status); note('ok', r.length ? `Cleaned up ${plural(r.length, 'collection')}. Collections stay off until Resume.` : 'Nothing to clean up.'); } catch (e) { note('fail', await explain(e)); }
  };
  const resume = async () => { try { await api('POST', ADMIN + 'Resume'); status = await api('GET', ADMIN + 'Reconciliation').catch(() => status); note('ok', 'Collections are created again.'); onChanged?.(); } catch (e) { note('fail', await explain(e)); } };

  const defaultsCards = () => {
    const d = draft;
    const touch = () => draw(true);
    const enabled = BROWSE_MODES.filter(([m]) => !d.hiddenModes.includes(m));
    return [
      card('Library listings', 'Where a new franchise’s card appears. The media itself is never moved.',
        switchRow('Show the franchise card', 'In library listings', d.showInLibrary, (v) => { d.showInLibrary = v; if (!v) { d.hideOriginals = false; } touch(); }),
        switchRow('Hide the original entries', 'Presentation only; shown again if the franchise page cannot be reached', d.hideOriginals, (v) => { d.hideOriginals = v; touch(); }, { disabled: !d.showInLibrary }),
        h('div', { class: 'foAdmField' }, h('span', { class: 'foAdmLabel' }, 'Show the card in'),
          libraryPills(libs, d.libs, (next) => { d.libs = next; touch(); }, !d.showInLibrary),
          h('p', { class: 'foAdmHint' }, 'Automatic: every library that holds one of the franchise’s members.'),
          data.Warning ? h('p', { class: 'foWarning' }, data.Warning) : null)),
      card('Franchise page', 'How users browse a new franchise.',
        h('div', { class: 'foAdmField' }, h('span', { class: 'foAdmLabel' }, 'Viewing modes shown'),
          pills('Viewing modes shown', BROWSE_MODES, enabled.map(([m]) => m), (on) => {
            if (!on.length) { return; }
            d.hiddenModes = BROWSE_MODES.map(([m]) => m).filter((m) => !on.includes(m));
            if (d.defaultMode && d.hiddenModes.includes(d.defaultMode)) { d.defaultMode = ''; }
            touch();
          }), enabled.length === 1 ? h('p', { class: 'foAdmHint' }, 'At least one mode stays shown.') : null),
        field('Default viewing mode', h('select', { class: 'foAdmInput', onchange: (e) => { d.defaultMode = e.target.value; touch(); } },
          h('option', { value: '', selected: !d.defaultMode }, 'Automatic (Seasons when shown)'), enabled.map(([m, t]) => h('option', { value: m, selected: d.defaultMode === m }, t)))),
        field('Inline episode viewer', h('select', { class: 'foAdmInput', onchange: (e) => { d.inlineViewer = e.target.value; touch(); } },
          VIEWERS.map(([v, t]) => h('option', { value: v, selected: d.inlineViewer === v }, t))))),
      h('section', { class: 'foAdmCard span' }, h('h3', {}, 'After creating'), h('p', { class: 'foAdmSub' }, 'Optional steps that run once, right after a franchise is created from this page or a template.'),
        switchRow('Match the collection on TMDB', 'When most of the franchise’s movies belong to one TMDB collection (as their own metadata says), its poster, backdrop and description are downloaded onto the franchise’s collection. Otherwise nothing happens; you can still match it on the Appearance tab.', d.matchCollection, (v) => { d.matchCollection = v; touch(); }),
        h('div', { class: 'foAdmCallout' }, h('div', {}, h('b', {}, 'Apply to existing franchises'), h('p', { class: 'foAdmHint' }, 'Copy chosen parts of the saved defaults to the franchises you already have. You see every franchise that would change first.')),
          btn('Apply to existing…', applyExisting)),
        h('div', { class: 'foAdmActions start' }, data.CustomDefaults ? btn('Restore built-in defaults', resetDefaults, { kind: 'ghost' }) : h('span', { class: 'foAdmHint' }, 'Using the built-in defaults.'))),
    ];
  };

  const syncCard = () => {
    const report = status?.Report;
    const blocked = (report?.Franchises || []).filter((f) => f.Status === 'LibraryScanRequired');
    const issues = (report?.Franchises || []).filter((f) => f.Status !== 'InSync' || f.Unresolved?.length);
    return h('section', { class: 'foAdmCard span', id: 'foSetSync' }, h('h3', {}, 'Sync'),
      h('p', { class: 'foAdmSub' }, status?.Suspended ? 'Collections are switched off (cleaned up). Resume under Before uninstalling.' : report ? `Last synced ${timeText(report.CompletedAt)}.` : 'Not synced yet.'),
      blocked.length ? h('div', { class: 'foWsBanner fail', role: 'alert' }, h('b', {}, 'Library scan required. '), `${blocked.map((f) => f.Name).join(', ')}: run “Scan All Libraries” under `, h('a', { href: '#/dashboard/libraries', is: 'emby-linkbutton' }, 'Libraries'), '. Nothing needs to be recreated; this clears after the scan.') : null,
      issues.length ? h('details', { class: 'foAdmDetails' }, h('summary', {}, `${plural(issues.length, 'franchise')} with something to review`),
        h('ul', {}, issues.map((f) => h('li', {}, h('b', {}, f.Name), `: ${f.Status === 'LibraryScanRequired' ? 'library scan required' : f.Status}`, f.Detail ? ` — ${f.Detail}` : '',
          f.Unresolved?.length ? h('ul', {}, f.Unresolved.map((u) => h('li', {}, `${u.Reason} since ${timeText(u.Since)}`))) : null)))) : null,
      (report?.Unreadable || []).map((id) => h('p', { class: 'foWarning' }, `Unreadable franchise file: ${id}`)),
      (status?.BackupProblems || []).map((b) => h('p', { class: 'foWarning' }, `Backup failed for ${b.Name} since ${timeText(b.Since)}: ${b.Reason}. Your changes were saved, but there is no backup of them yet. Check that the plugin data folder is writable; this clears after the next successful save.`)),
      h('p', { class: 'foAdmHint' }, 'Collections are updated when the server reports library changes, about 30 seconds after they happen.'),
      h('div', { class: 'foAdmActions start' }, btn(busy ? 'Syncing…' : 'Sync all now', syncNow, { kind: 'primary', icon: 'sync', disabled: busy })));
  };

  const draw = (keepFocus = false) => {
    if (gone) { return; }
    const focusables = () => [...el.querySelectorAll('button, input, select, textarea, a[href]')];
    const at = keepFocus ? focusables().indexOf(document.activeElement) : -1;
    if (error) { el.replaceChildren(h('p', { class: 'foWarning', role: 'alert' }, error), btn('Try again', load)); return; }
    if (!data) { el.replaceChildren(h('p', { role: 'status' }, 'Loading the plugin settings…')); return; }
    const changes = defaultsChanges(draft, JSON.parse(base));
    const nav = h('nav', { class: 'foAdmSetNav', 'aria-label': 'Plugin settings sections' },
      [['foSetDefaults', 'New franchise defaults', 'plus'], ['foSetSync', 'Sync', 'sync'], ['foSetBackup', 'Backup', 'backup'], ['foSetUninstall', 'Before uninstalling', 'trash']].map(([id, t, i]) =>
        h('a', { href: `#${id}`, onclick: (e) => { e.preventDefault(); el.querySelector(`#${id}`)?.scrollIntoView({ behavior: 'smooth', block: 'start' }); } }, svg(i), t)));
    const main = h('div', { class: 'foAdmDetail' },
      h('div', { class: 'foAdmTitle' }, btn('Franchises', () => onLeave?.(), { kind: 'ghost', icon: 'back', cls: 'foAdmBack' }), h('div', { class: 'foAdmCrumb' }, 'Plugin settings'),
        h('h2', { id: 'foSetDefaults' }, 'New franchise defaults'),
        h('p', { class: 'foAdmHint' }, 'What a franchise starts with when you create it, apply a template or import one. Each franchise can still be changed on its own afterwards.')),
      data.SettingsProblem ? h('div', { class: 'foWsBanner fail', role: 'alert' }, h('b', {}, 'Settings file problem. '), data.SettingsProblem) : null,
      banner ? h('div', { class: `foWsBanner ${banner.kind}`, role: banner.kind === 'fail' ? 'alert' : 'status' }, banner.text) : null,
      h('div', { class: 'foAdmCards' }, ...defaultsCards()),
      dirty() ? h('div', { class: 'foAdmSave', role: 'region', 'aria-label': 'Unsaved defaults' }, chip('Unsaved', 'warn'), h('span', { class: 'foAdmHint foAdmSaveWhat' }, changedText(changes)), h('span', { class: 'grow' }),
        btn('Cancel', () => { draft = JSON.parse(base); banner = null; draw(); }), btn(busy ? 'Saving…' : 'Save defaults', saveDefaults, { kind: 'primary', disabled: busy || !!data.SettingsProblem })) : null,
      h('div', { class: 'foAdmCards' }, syncCard(),
        h('section', { class: 'foAdmCard', id: 'foSetBackup' }, h('h3', {}, 'Backup'), h('p', { class: 'foAdmSub' }, 'Every franchise definition with its viewing orders and uploaded artwork, in one file. Import restores the franchises this server does not have; existing ones are never overwritten.'),
          h('div', { class: 'foAdmActions start' }, btn('Export', exportAll, { icon: 'backup' }), btn('Import…', () => importFile.click()), importFile)),
        h('section', { class: 'foAdmCard danger', id: 'foSetUninstall' }, h('h3', {}, 'Before uninstalling'), h('p', { class: 'foAdmSub' }, 'Cleanup deletes the collections the plugin owns and stops creating them. Franchise definitions and media are kept.'),
          h('div', { class: 'foAdmActions start' }, btn('Clean up collections…', cleanup, { kind: 'danger' }), btn('Resume', resume, { disabled: !status?.Suspended })))));
    const side = h('aside', { class: 'foAdmSide' },
      card('A new franchise will', null, h('div', { class: 'foAdmChipList' }, defaultsSummary(draft, libs).map((t) => chip(t)))),
      card('Status', null, h('p', { class: 'foAdmHint' }, status?.Report ? `Last synced ${timeText(status.Report.CompletedAt)}.` : 'Not synced yet.'),
        h('p', { class: 'foAdmHint' }, data.TvdbAvailable ? 'TheTVDB plugin found: franchise collections can show the TheTVDB lists their members are on.' : 'TheTVDB plugin not installed: collection matching uses TMDB only.')));
    el.replaceChildren(h('div', { class: 'foAdmBody' }, h('div', { class: 'foAdmList' }, nav), main, side));
    if (at >= 0) { focusables()[at]?.focus({ preventScroll: true }); }
  };

  draw();
  load();
  return { el, isDirty: dirty, reload: load, destroy: () => { gone = true; } };
}
