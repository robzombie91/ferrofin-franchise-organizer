// Layout tiers for the administration page, chosen by the room the page actually has (its own width), not by the window or the device: a laptop window
// snapped to half the screen gets the same layout as a tablet, and a full window on a large monitor gets the widest one. The stylesheet uses container queries
// with the same limits; this module also writes the tier on the root as data-size, so scripts (and the stylesheet, where a container query cannot reach) agree.

// Limits in em of the admin root's font size (15px): compact < 37.5em (about 560px), medium < 60em (900px), wide < 94em (1410px), else extra wide.
export const TIERS = [['compact', 37.5], ['medium', 60], ['wide', 94], ['xwide', Infinity]];

// The tier for a width in pixels at a font size in pixels. Pure: tested in tests/web/admin.test.mjs.
export function sizeOf(width, fontSize = 15) {
  const em = (Number(width) || 0) / (Number(fontSize) || 15);
  return TIERS.find(([, max]) => em < max)[0];
}

// Words for each tier, for the page's own explanation and the tests.
export const TIER_NAMES = { compact: 'phone or narrow window', medium: 'half window or tablet', wide: 'full window', xwide: 'large monitor' };

// Watches an element and calls back with its tier whenever the tier changes (not on every pixel). The root gets data-size. Returns a stop function.
export function watchSize(root, onChange) {
  let last = null;
  const apply = (width) => {
    const size = sizeOf(width, parseFloat(getComputedStyle(root).fontSize) || 15);
    if (size === last) { return; }
    last = size;
    root.dataset.size = size;
    onChange?.(size);
  };
  apply(root.getBoundingClientRect().width);
  if (typeof ResizeObserver !== 'function') {
    const resize = () => apply(root.getBoundingClientRect().width);
    window.addEventListener('resize', resize);
    return () => window.removeEventListener('resize', resize);
  }
  const observer = new ResizeObserver((entries) => { const e = entries[entries.length - 1]; apply(e.contentBoxSize?.[0]?.inlineSize ?? e.contentRect.width); });
  observer.observe(root);
  return () => observer.disconnect();
}
