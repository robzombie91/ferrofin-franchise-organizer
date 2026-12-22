// Phase 9.4.1B: search and jump over a timeline outline. The outline is the server's complete list for the active order, already limited to what the user may see,
// without hidden entries and with the same indexes as the timeline pages, so everything here works on the whole order without loading it page by page.
// Pure functions (no DOM, no requests): unit-tested in tests/web/navigate.test.mjs.

// Lower case, accents removed ("Pokémon" is found by "pokemon").
export const fold = (s) => String(s ?? '').normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase();

// "s01e15", "S1 E15", "season 1 episode 15", "1x15" give a season and an episode; "e15", "ep 15", "episode 15" an episode; the rest are words.
export function parseQuery(query) {
  let text = fold(query).replace(/\s+/g, ' ').trim();
  let season = null; let episode = null;
  const cut = (m) => { text = (text.slice(0, m.index) + ' ' + text.slice(m.index + m[0].length)).replace(/\s+/g, ' ').trim(); };
  const both = /(?:^| )(?:s|season ?)(\d{1,4}) ?(?:e|ep|episode ?)(\d{1,5})(?= |$)|(?:^| )(\d{1,4})x(\d{1,5})(?= |$)/.exec(text);
  if (both) { season = Number(both[1] ?? both[3]); episode = Number(both[2] ?? both[4]); cut(both); }
  else {
    const one = /(?:^| )(?:e|ep|episode ?)(\d{1,5})(?= |$)/.exec(text);
    if (one) { episode = Number(one[1]); cut(one); }
    const s = /(?:^| )(?:s|season ?)(\d{1,4})(?= |$)/.exec(text);
    if (s) { season = Number(s[1]); cut(s); }
  }
  return { words: text ? text.split(' ') : [], season, episode };
}

const code = (e) => (e.Kind === 'Episode' && e.Episode != null ? `S${String(Math.max(0, e.Season ?? 0)).padStart(2, '0')}E${String(e.Episode).padStart(2, '0')}` : '');

// Up to `limit` matches, in timeline order, and how many more there are. Every word must appear in the name, series, section label (custom display names
// included) or kind; a season or episode number must match exactly.
export function search(entries, query, limit = 30) {
  const { words, season, episode } = parseQuery(query);
  if (!words.length && season === null && episode === null) { return { items: [], more: 0 }; }
  const items = []; let count = 0;
  for (const e of entries || []) {
    if (season !== null && e.Season !== season) { continue; }
    if (episode !== null && e.Episode !== episode) { continue; }
    if (words.length) {
      const hay = fold([e.Name, e.Series, e.Section, e.Kind, code(e)].join(' '));
      if (!words.every((w) => hay.includes(w))) { continue; }
    }
    count++;
    if (items.length < limit) { items.push(e); }
  }
  return { items, more: count - items.length };
}

// The first entry of each series, in timeline order (anchored films and other items have no series and are found by search).
export function seriesList(entries) {
  const seen = new Map();
  for (const e of entries || []) { if (e.Series && !seen.has(e.Series)) { seen.set(e.Series, e.Index); } }
  return [...seen].map(([label, index]) => ({ label, index }));
}

// The first entry of each season section (of one series, or of all), in timeline order. A section is its node and season, so equal season numbers of
// different series stay apart; its label is the one the page shows (custom display names included).
export function seasonList(entries, series = null) {
  const seen = new Map();
  for (const e of entries || []) {
    if (e.Kind !== 'Episode' || (series && e.Series !== series)) { continue; }
    const key = `${e.SectionNodeId}:${e.Season}`;
    if (!seen.has(key)) { seen.set(key, { label: [series ? null : e.Series, e.Section || `Season ${e.Season}`].filter(Boolean).join(' · '), index: e.Index }); }
  }
  return [...seen.values()];
}

// How a result reads: "#123 · S01E15 · Title — Series" (or the kind for a film or special).
export function describe(e) {
  const what = e.Kind === 'Episode' ? code(e) : e.Kind;
  return [`#${e.Index + 1}`, what, e.Name].filter(Boolean).join(' · ') + (e.Series ? ` — ${e.Series}` : '');
}

// A position typed by the user (1-based) as a timeline index, or null when it is not a position of this timeline.
export function positionIndex(text, total) {
  const n = Number(String(text).trim());
  return Number.isInteger(n) && n >= 1 && n <= total ? n - 1 : null;
}

// The first of a list's entries that shows on screen: the first whose bottom edge (viewport px) lies below `limit`, the top of the visible area (the scroll box's top
// or the sticky toolbar's bottom, whichever is lower). Its position in `bottoms`, or -1 when none does.
export function firstVisible(bottoms, limit) {
  return bottoms.findIndex((b) => b > limit + 1);
}
