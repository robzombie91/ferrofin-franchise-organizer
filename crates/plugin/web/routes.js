// Route-change notifications for Jellyfin Web. Jellyfin's router navigates with history.pushState/replaceState, which fire
// neither "hashchange" nor "popstate" (only Back/Forward and direct hash writes do). Listening to those two alone therefore
// misses every in-app navigation (menu buttons, cards, links), so the history calls are observed as well.
// Tested on its own in tests/web/routes.test.mjs.

/**
 * Calls onChange() once per change of the address, however it came about: pushState, replaceState, Back/Forward or a
 * direct hash write (which fire several events at once). Installed once per page; the history functions keep their
 * behaviour and return values.
 * @param {Window} win
 * @param {() => void} onChange
 */
export function watchRoutes(win, onChange) {
  let last = win.location.href;
  const changed = () => {
    if (win.location.href === last) { return; }
    last = win.location.href;
    try { onChange(); } catch (e) { console.warn('[FranchiseOrganizer]', e); }
  };
  for (const name of ['pushState', 'replaceState']) {
    const original = win.history[name];
    win.history[name] = function (...args) {
      const result = original.apply(this, args);
      changed();
      return result;
    };
  }
  win.addEventListener('hashchange', changed);
  win.addEventListener('popstate', changed);
}
