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
   validation and stores the original bytes. Administrators only. What is there stays unless `replace=true`,
   because it may have been edited here since.
10. **Every viewing mode is offered**, as the franchise's settings say. (The proof of concept offered only Viewing Order.)
11. **The web client is copied.** Changed: the API's address, and small edits where Ferrofin differs. New code is in `ferrofin.js`.
12. **Preferences** are stored per user, with the revisions of the C# plugin, so two tabs cannot overwrite each other.
13. **Library failures answer 502** with a general sentence. Details go to the server's log and to `Health`, both for administrators.
14. **The administration page connects the plugin** when it has no working key: one button creates a key named "Franchise Organizer" and
    stores it. `import.sh` can do it too.
15. **`LibraryEntries` finds a library by path**, from the libraries' folders, because no cheap request says which library an item is in.
16. **Presentation settings keep the form of `settings.json`**, unknown fields included. As in C#, originals are hidden only from a user who can open the franchise's collection, so nothing is
    ever hidden without a replacement.
17. **Collections are managed through the REST API**, not the host's functions, which only allow collections a plugin created itself. A
    collection is changed or deleted only if it carries the franchise's id as provider id *and* its folder `Name [fo-id] [boxset]` lies in
    the server's collections folder. Nothing is removed from it while any title is unresolved.
18. **An interrupted creation is taken up again.** C# plans a collection's id beforehand; here the id is only known afterwards. The
    franchise's id in the folder name proves whose it is.
19. **Artwork the Jellyfin plugin put on collections is adopted**, not replaced. A collection's own artwork is never touched.
20. **Collections follow `LibraryChanged`** and a scheduled task. There is no waiting time to set: the server already batches changes.
21. **Uploads are shrunk in the browser** to at most 700 KB, because a request and a stored value may be 1 MiB, and an export carries them as text.
22. **Backups:** the last 6 versions of a franchise, up to 400 KB together, at least 2. C# keeps 10 files; storage is 8 MiB for everything here.
23. **An unavailable drive is reported as "missing".** C# looks at the folder; a plugin here cannot, and asking the server to could hang it. The
    effect is the same: nothing is removed.
