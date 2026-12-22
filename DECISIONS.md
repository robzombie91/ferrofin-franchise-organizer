# Decisions

Made while building the proof of concept. `D-0xx` in code comments refers to the Jellyfin plugin's own DECISIONS.md.

1. **New id.** The plugin is `d89ae449-6231-413b-b41c-3b68a8d851ca`, so it can never be taken for the Jellyfin plugin.
2. **Three crates.** `core` (logic) and `rest` (library access, routes) know nothing of WASM; `plugin` is a thin adapter. Sign-in and
   access rules are the riskiest code, so they are in a crate plain `cargo test` covers.
3. **The C# plugin is the specification.** Besides the ported tests, `dev/golden/GoldenExport.cs` makes the real C# code answer for
   random franchises and the Rust answers must be equal. 40 franchises are committed; 2,500 were compared once.
4. **The user id comes only from the host.** No route reads it from the request. Not signed in is 401; an API key without a user is 403,
   as in C#. Only the listed client files are served without signing in.
5. **An item is shown only after it is proven visible.** With an administrator's key, `userId` does not always limit the answer
   (FINDINGS.md). So items are first found through requests that do apply the user's library access: the recursive list of series and
   films, `/Items/{id}`, `/Shows/{id}/Episodes` and `/Seasons`. Ids that did not come from there are never asked for by id.
6. **The user's policy is read on every request** (2 to 4 ms) and its hash is part of the cache key, because a change of a policy raises
   no event that reaches a plugin.
7. **Cached:** who the items are, each user's visible items, seasons, episode numbers and names, and built timelines. **Never cached:**
   watched state and everything else shown from an item. Any `LibraryChanged` drops all of it; so do 10 minutes, in case an event is lost.
   The cache is in memory only: rebuilding takes a third of a second for 4,000 episodes, so storing it is not worth its upkeep.
8. **Episodes are looked up by id first.** Only when an id is gone is the list of all episodes read, once per library version, to find
   the episode by provider id and path. The API has no such search.
9. **Franchises are imported, unchanged.** `POST Import` takes one file of the Jellyfin plugin (schema 1 to 4), checks it with the same
   validation and stores the original bytes. Administrators only. There is no editor, so nothing writes them back.
10. **Only Viewing Order is offered** by returning `HiddenModes` and `DefaultMode`, which the existing page already obeys. No code was
    removed from the page. The section routes are there because the page's episode viewer uses them in Viewing Order as well.
11. **The web client is copied, with six lines changed**: the API's address. The editor and admin files are left out.
12. **Saving preferences answers 405.** The page treats that as "not saved" and keeps working for the visit. Reading gives the empty state.
13. **Library failures answer 502** with a general sentence. Details go to the server's log and to `Health`, both for administrators.
14. **No settings page.** `import.sh` writes the two settings through Ferrofin's configuration API.
15. **`LibraryEntries` finds a library by path**, from the libraries' folders, because no cheap request says which library an item is in.
16. **Presentation settings are imported from `settings.json`**, unchanged, through `POST Settings`. Used: hidden originals, card placement,
    sort names, descriptions. As in C#, originals are hidden only from a user who can open the franchise's collection, so nothing is
    ever hidden without a replacement. Unknown fields are ignored: the file holds much that is not ported.
