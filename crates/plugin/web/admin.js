// The administration page (1.0.0.5): a top bar with the page-wide actions, and one of two screens below it, the franchise workspace or the plugin settings.
// The layout follows the room the page has (layout.js): one pane at a time on a phone or a narrow window, the franchise on its own with a switcher in half a
// window, the list beside the franchise in a full window, and a third column with a preview on a large monitor.
import { h, toast } from './dom.js';
import { ADMIN, api, explain, btn, chip, menu, sheet, ensureStyles, timeText } from './adminkit.js';
import { watchSize } from './layout.js';
import { connected } from './ferrofin.js';

export async function open({ container }) {
  ensureStyles();
  await connected(container);
  const root = h('div', { class: 'foAdm foAdmTheme foWorkspace', 'data-view': 'detail' });
  const live = h('div', { class: 'foWsSr', role: 'status', 'aria-live': 'polite' });
  const say = (text) => { live.textContent = ''; setTimeout(() => { live.textContent = text; }, 30); };
  let screen = 'franchises', workspace = null, settings = null, status = null, libs = [], notice = null, size = 'wide';
  const sizeListeners = new Set();

  const loadLibs = async () => {
    if (libs.length) { return libs; }
    const folders = await api('GET', 'Library/VirtualFolders').catch(() => []);
    libs = (folders || []).filter((f) => f.ItemId && f.CollectionType !== 'boxsets' && f.CollectionType !== 'playlists');
    return libs;
  };
  const loadStatus = async () => { status = await api('GET', ADMIN + 'Reconciliation').catch(() => null); paintTop(); workspace?.refresh(); };
  const dirty = () => (screen === 'franchises' ? !!workspace?.isDirty() : !!settings?.isDirty());
  const guard = async (what) => {
    if (!dirty()) { return true; }
    const { confirmDialog } = await import('./adminkit.js');
    return confirmDialog({ title: 'Discard unsaved changes?', text: `You have unsaved changes. ${what} without saving them?`, ok: 'Discard changes' });
  };

  // ---- top bar
  const top = h('header', { class: 'foAdmTop' });
  const syncChip = () => {
    if (!status) { return null; }
    const blocked = (status.Report?.Franchises || []).some((f) => f.Status === 'LibraryScanRequired');
    if (status.Suspended) { return chip('Collections off', 'bad', true); }
    if (blocked) { return chip('Library scan required', 'bad', true); }
    return status.Report ? chip(`Synced ${timeText(status.Report.CompletedAt)}`, 'ok', true) : chip('Not synced yet', '', true);
  };
  const templatesMenu = (anchor) => menu(anchor, [['Apply a template file…', applyTemplateFile, 'templates'], ['Browse community templates', browseCommunity, 'open']]);
  const help = () => sheet('How Franchise Organizer works', () => [
    h('p', {}, 'Present existing media as unified franchises. Nothing is moved, renamed or copied.'),
    h('p', {}, 'Franchise collections are managed by the plugin. Changes made to their members by hand are not kept. A replacement candidate is not used until it is approved.'),
    h('p', { class: 'foAdmHint' }, 'A franchise appears as a card in the libraries you choose for it (until you choose, in every library that holds one of its members), and opens straight onto its unified seasons. The cards need the File Transformation plugin; this page does not.')]);
  const paintTop = () => {
    const settingsOn = screen === 'settings';
    const more = btn(null, () => menu(more, [
      ['Apply a template file…', applyTemplateFile, 'templates'], ['Browse community templates', browseCommunity, 'open'],
      [settingsOn ? 'Franchises' : 'Plugin settings', () => show(settingsOn ? 'franchises' : 'settings'), settingsOn ? 'list' : 'gear'], ['How it works', help, 'help']]),
    { icon: 'more', aria: 'More actions', cls: 'foAdmMore', expanded: false });
    const tpl = btn('Templates', () => templatesMenu(tpl), { icon: 'templates', cls: 'foAdmWide', expanded: false });
    top.replaceChildren(
      h('h1', {}, 'Franchise Organizer'), syncChip(), h('span', { class: 'grow' }),
      h('div', { class: 'foAdmTopActions' },
        btn('New franchise', newFranchise, { kind: 'primary', icon: 'plus', cls: 'foAdmNew' }), tpl,
        btn(settingsOn ? 'Franchises' : 'Plugin settings', () => show(settingsOn ? 'franchises' : 'settings'), { icon: settingsOn ? 'list' : 'gear', cls: `foAdmWide ${settingsOn ? 'on' : ''}` }),
        btn(null, help, { icon: 'help', aria: 'How it works', kind: 'ghost', cls: 'foAdmWide' }), more));
  };

  const noticeEl = h('div', { class: 'foAdmNotice' });
  const showNotice = (n) => { notice = n; noticeEl.replaceChildren(...(n ? [h('div', { class: `foWsBanner ${n.kind}`, role: n.kind === 'fail' ? 'alert' : 'status' }, n.text, ...(n.actions || []).flatMap(([t, fn]) => [' ', btn(t, fn)]), ' ', btn(null, () => showNotice(null), { icon: 'close', kind: 'ghost', aria: 'Dismiss' }))] : [])); };

  // ---- screens
  const body = h('div', { class: 'foAdmScreen' });
  const show = async (next, force = false) => {
    if (next === screen && !force) { return; }
    if (!force && !(await guard(next === 'settings' ? 'Open the plugin settings' : 'Go back to the franchises'))) { return; }
    screen = next; showNotice(null); paintTop();
    if (next === 'settings') {
      settings?.destroy();
      const m = await import('./settings.js');
      settings = m.createSettings({ libs: await loadLibs(), say, onChanged: () => { workspace?.reload(); loadStatus(); }, onLeave: () => show('franchises') });
      body.replaceChildren(settings.el);
      root.dataset.view = 'detail';
    } else {
      settings?.destroy(); settings = null;
      body.replaceChildren(wsHost);
      if (workspace) { await workspace.reload(); }
    }
    window.scrollTo({ top: 0 });
  };

  const newFranchise = async () => {
    if (screen === 'franchises' && workspace?.isDirty()) { showNotice({ kind: 'fail', text: 'Save or cancel your edits before creating a franchise.' }); return; }
    const m = await import('./newfranchise.js');
    m.openNewFranchise({ libs: await loadLibs(), onSettings: () => show('settings'),
      onCreated: async (result) => {
        const id = result?.Franchise?.Id;
        const p = result?.Projection;
        showNotice(p && p.Status !== 'InSync' ? { kind: 'warn', text: `Created “${result.Franchise.Name}”. Collection status: ${p.Status}. ${p.Detail || ''}` } : { kind: 'ok', text: `Created “${result?.Franchise?.Name}”.` });
        say('Franchise created.');
        await show('franchises', screen !== 'franchises');
        if (id) { await workspace?.select(id); }
        loadStatus();
      } });
  };

  // Templates (Phase 9.5.1): applied through templates.js, which previews before anything is written.
  const templates = () => import('./templates.js');
  const applyTemplate = async (text, source) => {
    if (workspace?.isDirty()) { showNotice({ kind: 'fail', text: 'Save or cancel your edits before applying a template.' }); return; }
    try {
      const [m, franchises] = await Promise.all([templates(), api('GET', ADMIN + 'Franchises/Summaries')]);
      await m.openApply({ text, source, franchises, onApplied: (r, undo, mode) => {
        const verb = mode === 'New' ? 'Created' : mode === 'Replace' ? 'Replaced' : 'Added the template’s orders to';
        showNotice({ kind: 'ok', text: `${verb} “${r.Name}”.`, actions: undo ? [['Undo', async () => {
          try { await undo(); showNotice({ kind: 'ok', text: `Undone: “${r.Name}” is back as it was.` }); } catch (e) { showNotice({ kind: 'fail', text: e?.status === 412 ? 'Undo is no longer available: the franchise was changed since.' : await explain(e) }); }
          workspace?.reload();
        }]] : [] });
        show('franchises', screen !== 'franchises').then(() => workspace?.select(r.FranchiseId || r.Id));
        loadStatus();
      } });
    } catch (e) {
      let text = 'The template could not be read.';
      if (e && typeof e.json === 'function') { try { const b = await e.json(); text = b?.detail || b?.Detail || `The template could not be read (${e.status}).`; } catch { text = `The template could not be read (${e.status}).`; } } else if (e?.message) { text = e.message; }
      showNotice({ kind: 'fail', text });
    }
  };
  const fileInput = h('input', { type: 'file', accept: 'application/json,.json', hidden: true, onchange: async (e) => {
    const file = e.target.files[0]; e.target.value = '';
    if (!file) { return; }
    if (file.size > 1024 * 1024) { showNotice({ kind: 'fail', text: 'This file is larger than 1 MB, the most a template can be.' }); return; }
    applyTemplate(await file.text(), file.name);
  } });
  const applyTemplateFile = () => fileInput.click();
  const browseCommunity = () => templates().then((m) => m.openCommunity({ onUse: applyTemplate })).catch(async (e) => showNotice({ kind: 'fail', text: await explain(e) }));

  // ---- the workspace
  const wsHost = h('div', { class: 'foAdmWsHost' });
  root.append(top, noticeEl, body, live, fileInput);
  body.append(wsHost);
  container.replaceChildren(root);
  paintTop();

  const stopSize = watchSize(root, (s) => { size = s; for (const fn of sizeListeners) { fn(s); } });
  const shell = { size: () => size, onSize: (fn) => { sizeListeners.add(fn); return () => sizeListeners.delete(fn); }, say, notice: showNotice,
    newFranchise, openSettings: () => show('settings'), setView: (v) => { root.dataset.view = v; }, libs: loadLibs, status: () => status, refreshStatus: loadStatus };
  try {
    const m = await import('./workspace.js');
    workspace = await m.open({ container: wsHost, shell });
  } catch (e) {
    console.error('Franchise Organizer: the workspace could not be loaded', e);
    wsHost.replaceChildren(h('p', { class: 'foWarning', role: 'alert' }, `The franchise workspace could not be loaded: ${await explain(e)}`));
  }
  loadStatus();

  return {
    reload: async () => { await loadStatus(); if (screen === 'franchises') { await workspace?.reload(); } else { await settings?.reload(); } },
    isDirty: dirty,
    close: () => { stopSize(); workspace?.close(); settings?.destroy(); },
    toast,
  };
}
