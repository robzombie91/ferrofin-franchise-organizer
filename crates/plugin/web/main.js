// Franchise Organizer web client: bootstrap. Injected into index.html by File Transformation (in memory).
// It must never break Jellyfin Web: every entry point is guarded. It reacts to its own route (#/franchise), shows it over the
// native collection page of a franchise, and adds franchise cards to library
// listing pages (library.js). Management lives in the plugin's dashboard page, not here.
import { watchRoutes } from './routes.js';
const BASE = new URL('.', import.meta.url).href;
const warn = (e) => console.warn('[FranchiseOrganizer]', e);
const guarded = (fn) => (...args) => { try { const r = fn(...args); if (r && r.catch) { r.catch(warn); } } catch (e) { warn(e); } };
const ready = () => window.ApiClient && ApiClient.getCurrentUserId && ApiClient.getCurrentUserId();
const modules = {};
const load = (name) => (modules[name] ??= import(BASE + name));
const dash = (id) => (id || '').replace(/-/g, '').toLowerCase();

function style() {
  if (document.getElementById('foStyle')) { return; }
  const link = Object.assign(document.createElement('link'), { id: 'foStyle', rel: 'stylesheet', href: BASE + 'franchise.css' });
  document.head.appendChild(link);
}

// Collection ID -> franchise ID, for the redirect. Kept for a short time; a stale answer only means one native page view.
let franchises = { at: 0, list: [], pending: null };
function refreshFranchises() {
  franchises.pending ??= ApiClient.ajax({ type: 'GET', url: ApiClient.getUrl('Plugins/d89ae449-6231-413b-b41c-3b68a8d851ca/web/Franchises', { limit: 200 }), dataType: 'json' })
    .then((page) => { franchises = { at: Date.now(), list: page.Items, pending: null }; })
    .catch((e) => { franchises.pending = null; warn(e); });
  return franchises.pending;
}
const franchiseOf = (collectionId) => franchises.list.find((f) => f.CollectionId && dash(f.CollectionId) === dash(collectionId));

// A franchise's collection page (from Collections, search, home rows, links) shows the unified franchise page instead.
// The URL and history are left alone (nothing is replaced or pushed), so Back returns to where the user came from, there is no
// redirect to loop, and Jellyfin's own page below is never navigated under; &fo=native keeps the native page.
async function franchiseForCollectionPage() {
  const match = /^#\/details\?(.*)$/.exec(location.hash);
  if (!match) { return null; }
  const params = new URLSearchParams(match[1]);
  const id = params.get('id');
  if (!id || params.get('fo') === 'native') { return null; }
  if (!franchises.at) { await refreshFranchises(); } else if (Date.now() - franchises.at > 30000) { refreshFranchises(); }
  return franchiseOf(id) || null;
}

const route = guarded(async () => {
  if (!ready()) { return; }
  const hash = location.hash;
  const match = /^#\/franchise\?(.*)$/.exec(hash);
  const viaCollection = match ? null : await franchiseForCollectionPage().catch(() => null);
  if (hash !== location.hash) { return; } // navigated meanwhile
  if (match || viaCollection) {
    style();
    const browser = await load('browser.js');
    if (hash !== location.hash) { return; } // left again while the module loaded
    browser.show(match ? new URLSearchParams(match[1]) : new URLSearchParams({ id: viaCollection.Id }));
  } else if (modules['browser.js']) {
    (await modules['browser.js']).hide();
  }
  style();
  (await load('library.js')).listings();
});

if (!window.__franchiseOrganizer) {
  window.__franchiseOrganizer = { base: BASE };
  // The library module first, without waiting for Jellyfin's API client: on a cold start Jellyfin paints its first listing early (Phase 9.4.3).
  // Its whole module graph is declared at once (the files are revalidated on every load), so it arrives in one round trip, not one per import level.
  for (const name of ['library.js', 'order.js', 'sorting.js', 'dom.js']) {
    document.head.appendChild(Object.assign(document.createElement('link'), { rel: 'modulepreload', href: BASE + name }));
  }
  load('library.js').then((m) => m.early()).catch(warn);
  // Jellyfin's router navigates with pushState, which fires neither event: routes.js observes the history calls as well.
  watchRoutes(window, route);
  document.addEventListener('visibilitychange', guarded(() => document.visibilityState === 'visible' && modules['browser.js']?.then((m) => m.refreshNext(true))));
  // A short poll (a cheap check): on a cold start the library observer must exist before Jellyfin paints its first listing (Phase 9.4.3).
  const wait = setInterval(() => { if (ready()) { clearInterval(wait); refreshFranchises(); route(); } }, 50);
  setTimeout(() => clearInterval(wait), 120000);
  if (window.Events && window.ApiClient) { try { Events.on(ApiClient, 'authenticated', () => setTimeout(route, 500)); } catch (e) { warn(e); } }
}
