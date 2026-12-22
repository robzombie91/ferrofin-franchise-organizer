// Drag and drop for the viewing-order editor (Phase 9.2), on Pointer Events so that mouse, pen and touch share one path. No framework.
// The editor marks lists with data-list (the group's ID, or "" for the top level) and rows with data-row (the entry's ID); a drag starts from a row's handle only
// (so scrolling a touch screen and selecting text still work), shows an insertion line, scrolls the page near its edges and asks the editor whether the drop is
// allowed. A refused drop shows the reason and changes nothing. Escape cancels. The keyboard and button alternatives live in orders.js and use the same operations.

// The place among the rows of one list a pointer is at: the number of rows whose middle is above it. The dragged rows are not counted.
export function insertIndex(mids, y) { let n = 0; for (const m of mids) { if (y > m) { n++; } } return n; }

// Pixels to scroll per frame: negative above the middle of the top edge zone, positive in the bottom one, none elsewhere; faster the closer to the edge.
export function scrollSpeed(y, top, bottom, zone = 56, max = 18) {
  if (y < top + zone) { return -Math.ceil(max * Math.min(1, (top + zone - y) / zone)); }
  if (y > bottom - zone) { return Math.ceil(max * Math.min(1, (y - (bottom - zone)) / zone)); }
  return 0;
}

// The dashboard may scroll a containing Jellyfin page instead of the editor panel.
export function scrollHost(root) {
  for (let el = root.parentElement; el; el = el.parentElement) {
    if (el.scrollHeight > el.clientHeight && /^(auto|scroll|overlay)$/.test(getComputedStyle(el).overflowY)) { return el; }
  }
  return document.scrollingElement;
}

export function enableDrag(root, { canDrop, onDrop, say, selected = () => [], scroller = () => scrollHost(root) }) {
  let drag = null;
  let raf = 0;

  const rowsOf = (list, skip) => [...list.children].filter((c) => c.hasAttribute('data-row') && !skip.includes(c.dataset.row));
  const clear = () => { cancelAnimationFrame(raf); raf = 0; drag?.line.remove(); drag?.ghost.remove(); drag?.marks.forEach((m) => m.classList.remove('foDragging')); document.body.classList.remove('foNoSelect'); root.querySelectorAll('.foDropOk, .foDropNo').forEach((e) => e.classList.remove('foDropOk', 'foDropNo')); drag = null; };

  // Where would a drop at (x, y) land: { list, parentId, index, rows } or null.
  const target = (x, y) => {
    const at = document.elementFromPoint(x, y)?.closest?.('[data-list]');
    const list = at && root.contains(at) ? at : null;
    if (!list) { return null; }
    const rows = rowsOf(list, drag.ids);
    return { list, parentId: list.dataset.list || null, index: insertIndex(rows.map((r) => { const b = r.getBoundingClientRect(); return b.top + b.height / 2; }), y), rows };
  };

  const show = (t) => {
    root.querySelectorAll('.foDropOk, .foDropNo').forEach((e) => e.classList.remove('foDropOk', 'foDropNo'));
    if (!t) { drag.line.remove(); drag.last = null; return; }
    const verdict = canDrop({ ids: drag.ids, parentId: t.parentId, index: t.index });
    t.verdict = verdict;
    t.list.classList.add(verdict.ok ? 'foDropOk' : 'foDropNo');
    drag.line.className = 'foInsert' + (verdict.ok ? '' : ' foInsertNo');
    const before = t.rows[t.index];
    const rect = (before || t.rows.at(-1))?.getBoundingClientRect();
    const box = t.list.getBoundingClientRect();
    const top = rect ? (before ? rect.top : rect.bottom) : box.top + 4;
    drag.line.style.cssText = `position:fixed;left:${box.left + 4}px;width:${Math.max(24, box.width - 8)}px;top:${top - 1}px`;
    if (!drag.line.isConnected) { document.body.append(drag.line); }
    drag.last = t;
  };

  const tick = () => {
    raf = 0;
    if (!drag) { return; }
    const sc = drag.sc;
    const box = sc === document.scrollingElement ? { top: 0, bottom: innerHeight } : sc.getBoundingClientRect();
    const v = scrollSpeed(drag.y, Math.max(0, box.top), Math.min(innerHeight, box.bottom));
    if (v) { sc.scrollTop += v; show(target(drag.x, drag.y)); raf = requestAnimationFrame(tick); }
  };

  root.addEventListener('pointerdown', (e) => {
    const handle = e.target.closest?.('[data-handle]');
    if (drag || !handle || e.button > 0) { return; }
    const row = handle.closest('[data-row]');
    if (!row) { return; }
    const picked = selected();
    drag = { sc: scroller(), ids: picked.includes(row.dataset.row) ? picked : [row.dataset.row], x0: e.clientX, y0: e.clientY, x: e.clientX, y: e.clientY, started: false, pointer: e.pointerId, handle,
      line: document.createElement('div'), ghost: document.createElement('div'), marks: [], last: null };
    handle.setPointerCapture?.(e.pointerId);
  });

  root.addEventListener('pointermove', (e) => {
    if (!drag || e.pointerId !== drag.pointer) { return; }
    drag.x = e.clientX; drag.y = e.clientY;
    if (!drag.started) {
      if (Math.hypot(e.clientX - drag.x0, e.clientY - drag.y0) < 5) { return; }
      drag.started = true;
      drag.marks = drag.ids.map((id) => root.querySelector(`[data-row="${CSS.escape(id)}"]`)).filter(Boolean);
      drag.marks.forEach((m) => m.classList.add('foDragging'));
      drag.ghost.className = 'foGhost';
      drag.ghost.textContent = drag.ids.length > 1 ? `${drag.ids.length} entries` : (drag.marks[0]?.dataset.title || 'Entry');
      document.body.append(drag.ghost);
      document.body.classList.add('foNoSelect');
    }
    drag.ghost.style.cssText = `position:fixed;left:${e.clientX + 12}px;top:${e.clientY + 8}px`;
    show(target(e.clientX, e.clientY));
    if (!raf) { raf = requestAnimationFrame(tick); }
  });

  const finish = (e, cancel) => {
    if (!drag || e.pointerId !== drag.pointer) { return; }
    const d = drag;
    const t = d.started && !cancel ? (d.last || target(e.clientX, e.clientY)) : null;
    if (d.handle.hasPointerCapture?.(e.pointerId)) { d.handle.releasePointerCapture(e.pointerId); }
    const verdict = t ? canDrop({ ids: d.ids, parentId: t.parentId, index: t.index }) : null;
    clear();
    if (!t) { return; }
    if (verdict.ok) { onDrop({ ids: d.ids, parentId: t.parentId, index: t.index }); } else { say?.(verdict.reason); }
  };
  root.addEventListener('pointerup', (e) => finish(e, false));
  root.addEventListener('pointercancel', (e) => finish(e, true));
  root.addEventListener('lostpointercapture', (e) => finish(e, true));
  const escape = (e) => { if (e.key === 'Escape' && drag?.started) { clear(); say?.('Move cancelled.'); } };
  document.addEventListener('keydown', escape);
  // A handle must not scroll the page on touch while it is being dragged; everything else on the row still scrolls normally.
  root.addEventListener('contextmenu', (e) => { if (drag?.started) { e.preventDefault(); } });
  return () => { document.removeEventListener('keydown', escape); if (drag) { clear(); } };
}
