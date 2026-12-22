// Shared parts of the administration page (1.0.0.5): requests, error messages, confirmation dialogs, thumbnails and the page's own controls (buttons,
// switches, chips, sheets and menus). Everything takes its colours from Jellyfin's theme variables (see admin.css).
import { h, trapTab, artworkImage } from './dom.js';

export const ADMIN = 'Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Admin/';
export const dash = (id) => (id || '').replace(/-/g, '').toLowerCase();

export const api = (method, path, body, etag, type) => ApiClient.ajax({
  type: method, url: ApiClient.getUrl(path), dataType: type || 'json', contentType: 'application/json',
  headers: etag ? { 'If-Match': etag } : undefined, data: body === undefined ? undefined : JSON.stringify(body) });

// A failed call, in words: the server's own explanation when it sent one (status plus detail), else the status alone.
export async function explain(e) {
  // Not an HTTP response (a script that failed to load, a bug): say what went wrong instead of a bare "Request failed".
  if (e instanceof Error && !e.status) { return `Something went wrong: ${e.message}`; }
  let detail = '';
  try { const body = await e.clone().json(); detail = body.detail || body.Detail || body.title || ''; } catch { /* no body */ }
  if (!detail) { try { const text = await e.clone().text(); if (text && text.length < 300 && !text.trim().startsWith('<')) { detail = text.replace(/^"|"$/g, ''); } } catch { /* no body */ } }
  return `Request failed${e && e.status ? ` (${e.status})` : ''}${detail ? `: ${detail}` : '.'}`;
}

// Line icons (24×24, stroked), drawn inline so they follow the text colour. Unknown names draw nothing.
const PATHS = {
  plus: 'M12 5v14M5 12h14', templates: 'M4 4h16v16H4zM4 9h16M9 9v11', gear: 'M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9 7 7M17 17l2.1 2.1M4.9 19.1 7 17M17 7l2.1-2.1',
  more: 'M5 12h.01M12 12h.01M19 12h.01', search: 'M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM21 21l-4.3-4.3', back: 'M15 5l-7 7 7 7', edit: 'M4 20h4L19 9l-4-4L4 16z',
  down: 'M6 9l6 6 6-6', sync: 'M21 12a9 9 0 1 1-3-6.7L21 8M21 3v5h-5', backup: 'M12 3v12M7 10l5 5 5-5M4 21h16', trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13',
  open: 'M14 4h6v6M20 4l-9 9M18 14v6H4V6h6', check: 'M5 12l5 5L20 7', warn: 'M12 3l10 18H2zM12 10v5M12 18h.01', close: 'M6 6l12 12M18 6L6 18',
  list: 'M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01', help: 'M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20zM9.1 9a3 3 0 0 1 5.8 1c0 2-3 3-3 3M12 17h.01',
};
export function svg(name, cls = 'foAdmIco') {
  const ns = 'http://www.w3.org/2000/svg';
  const s = document.createElementNS(ns, 'svg');
  s.setAttribute('class', cls); s.setAttribute('viewBox', '0 0 24 24'); s.setAttribute('aria-hidden', 'true'); s.setAttribute('focusable', 'false');
  const p = document.createElementNS(ns, 'path'); p.setAttribute('d', PATHS[name] || ''); s.append(p);
  return s;
}

// A button. kind: '' (plain), 'primary', 'ghost', 'danger'; icon: a PATHS name; label: text (an icon-only button needs aria).
export const btn = (label, onclick, { kind = '', icon = null, aria = null, disabled = false, cls = '', type = 'button', expanded } = {}) =>
  h('button', { type, class: `foAdmBtn ${kind} ${label ? '' : 'iconOnly'} ${cls}`.replace(/\s+/g, ' ').trim(), onclick, disabled, 'aria-label': aria, 'aria-expanded': expanded === undefined ? null : String(expanded) },
    icon ? svg(icon) : null, label ? h('span', {}, label) : null);

export const chip = (text, kind = '', dot = false) => h('span', { class: `foAdmChip ${kind}`.trim() }, dot ? h('span', { class: 'foAdmDot', 'aria-hidden': 'true' }) : null, text);

// An on/off switch (a checkbox with role switch, so it is announced and keyboard operable like one).
export function switchRow(title, detail, checked, onchange, { disabled = false } = {}) {
  const id = `foSw${Math.random().toString(36).slice(2, 9)}`;
  return h('div', { class: 'foAdmRow' },
    h('label', { class: 'foAdmRowText', for: id }, h('b', {}, title), detail ? h('span', {}, detail) : null),
    h('input', { id, type: 'checkbox', role: 'switch', class: 'foAdmSwitch', checked, disabled, onchange: (e) => onchange(e.target.checked) }));
}

// A set of toggle pills (several can be on). items: [[value, label]]; on: values that are on.
export function pills(label, items, on, onchange, { single = false, disabledFor = () => false } = {}) {
  return h('div', { class: 'foAdmPills', role: 'group', 'aria-label': label }, items.map(([v, t]) =>
    h('button', { type: 'button', class: 'foAdmPill', 'aria-pressed': String(on.includes(v)), disabled: disabledFor(v),
      onclick: () => onchange(single ? [v] : on.includes(v) ? on.filter((x) => x !== v) : [...on, v]) }, t)));
}

export const field = (label, control, hint = null) => {
  const id = control.id || (control.id = `foF${Math.random().toString(36).slice(2, 9)}`);
  return h('div', { class: 'foAdmField' }, h('label', { for: id }, label), control, hint ? h('p', { class: 'foAdmHint' }, hint) : null);
};

export const card = (title, sub, ...kids) => h('section', { class: 'foAdmCard' }, title ? h('h3', {}, title) : null, sub ? h('p', { class: 'foAdmSub' }, sub) : null, ...kids);

// A thumbnail: the administrator's uploaded image first when there is one (custom = [franchise id, slot, version], fetched with the user's token in a header),
// then the item's image, then the first letter.
const image = (id, kind, width) => ApiClient.getUrl(`Items/${id}/Images/${kind}`, { maxWidth: width });
export function thumb(id, name, w, hgt, kind = 'Primary', custom = null, cls = 'foWsThumb') {
  const box = h('div', { class: cls, style: `width:${w}px;height:${hgt}px` });
  const letter = () => h('span', { 'aria-hidden': 'true' }, (name || '?')[0]);
  const fallback = id ? image(id, kind, w * 2) : null;
  if (!fallback && !custom) { box.append(letter()); return box; }
  const img = h('img', { alt: '', loading: 'lazy', width: w, height: hgt,
    onerror: (e) => { if (fallback && e.target.dataset.fell !== '1') { e.target.dataset.fell = '1'; e.target.src = fallback; } else { e.target.replaceWith(letter()); } } });
  box.append(img);
  if (custom) { artworkImage(...custom).then((url) => { if (url) { img.src = url; } else if (fallback) { img.dataset.fell = '1'; img.src = fallback; } else { img.replaceWith(letter()); } }); } else { img.src = fallback; }
  return box;
}

// A modal dialog drawn by the page (works in every browser Jellyfin supports, keeps focus inside, Escape closes). Returns { el, close }.
export function sheet(title, build, { wide = false, onClose } = {}) {
  const opener = document.activeElement;
  let closed = false;
  const close = (value) => { if (closed) { return; } closed = true; bg.remove(); if (opener?.isConnected) { opener.focus(); } onClose?.(value); };
  const box = h('div', { class: `foAdmSheet ${wide ? 'wide' : ''}`.trim() });
  const bg = h('div', { class: 'foWsModal foAdmModal foAdmTheme', role: 'dialog', 'aria-modal': 'true', 'aria-label': title,
    onkeydown: (e) => { if (e.key === 'Escape') { e.stopPropagation(); close(false); } else { trapTab(e, bg); } },
    onclick: (e) => { if (e.target === bg) { close(false); } } }, box);
  box.append(h('header', { class: 'foAdmSheetHead' }, h('h3', {}, title), btn(null, () => close(false), { icon: 'close', aria: 'Close', kind: 'ghost' })));
  const body = h('div', { class: 'foAdmSheetBody' });
  box.append(body);
  body.append(...[].concat(build(close) || []).filter((x) => x !== null && x !== undefined && x !== false));
  document.body.append(bg);
  (bg.querySelector('[autofocus]') || bg.querySelector('input, select, textarea, button:not(.ghost)') || bg.querySelector('button'))?.focus();
  return { el: box, body, close };
}

export function confirmDialog({ title, text, ok, typed, danger = true }) {
  return new Promise((resolve) => {
    const input = typed ? h('input', { type: 'text', class: 'foInput foAdmInput', 'aria-label': `Type ${typed} to confirm`, placeholder: typed }) : null;
    sheet(title, (close) => {
      const yes = btn(ok, () => close(true), { kind: danger ? 'danger' : 'primary', disabled: !!typed });
      input?.addEventListener('input', () => { yes.disabled = input.value !== typed; });
      return [h('p', {}, text), input, h('div', { class: 'foAdmActions' }, btn('Cancel', () => close(false)), yes)];
    }, { onClose: (v) => resolve(v === true) });
  });
}

// A small menu of actions under a button (the ⋯ menu). items: [[label, onclick, icon]].
export function menu(anchor, items) {
  const list = h('div', { class: 'foAdmMenu foAdmTheme', role: 'menu' }, items.filter(Boolean).map(([label, run, icon]) =>
    h('button', { type: 'button', role: 'menuitem', class: 'foAdmMenuItem', onclick: () => { done(); run(); } }, icon ? svg(icon) : null, label)));
  const done = () => { list.remove(); document.removeEventListener('pointerdown', outside, true); anchor.setAttribute('aria-expanded', 'false'); anchor.focus(); };
  const outside = (e) => { if (!list.contains(e.target) && e.target !== anchor && !anchor.contains(e.target)) { done(); } };
  list.addEventListener('keydown', (e) => {
    const all = [...list.querySelectorAll('button')]; const i = all.indexOf(document.activeElement);
    if (e.key === 'Escape') { e.preventDefault(); done(); }
    else if (e.key === 'ArrowDown') { e.preventDefault(); all[(i + 1) % all.length].focus(); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); all[(i - 1 + all.length) % all.length].focus(); }
    else if (e.key === 'Tab') { done(); }
  });
  const r = anchor.getBoundingClientRect();
  list.style.top = `${Math.round(r.bottom + window.scrollY + 4)}px`;
  list.style.right = `${Math.max(8, Math.round(document.documentElement.clientWidth - r.right))}px`;
  document.body.append(list);
  anchor.setAttribute('aria-expanded', 'true');
  document.addEventListener('pointerdown', outside, true);
  list.querySelector('button')?.focus();
  return done;
}

// The stylesheets: the shared one, and the administration page's own.
export function ensureStyles() {
  for (const [id, file] of [['foStyle', 'franchise.css'], ['foAdminStyle', 'admin.css']]) {
    if (document.getElementById(id)) { continue; }
    document.head.append(h('link', { id, rel: 'stylesheet', href: ApiClient.getUrl(`Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Client/${file}`) }));
  }
}

export const timeText = (value) => { try { return new Date(value).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' }); } catch { return String(value); } };
