# Findings

Tested on 2026-12-22 with the Ferrofin 1.6.0 Linux release binary (it reports itself as Jellyfin 12.4.0), jellyfin-web 12.4 built from source, and
a synthetic library: 150 series, 12,800 episodes, 200 films, one administrator, one user restricted to one library.

## Verdict

The proof of concept said "go", and the full port is done. The two parts it called high risk turned out well: collections can be managed
completely through the server's REST API, and uploads fit once the browser shrinks them.

What you accept with it: an administrator's API key in the plugin's configuration, one setting on the server, and that visibility is the
plugin's own job (see "What did not work").

## What worked

| Question | Result |
|---|---|
| Plugin with a new id builds, installs, loads | Yes, 1.0 MB. The template's interface file differs from 1.6.0's only in comments. |
| Viewing order with films and specials between episodes | Correct: 207 entries compared with a hand-written expectation, on the live server and in the browser. |
| Same answers as C#, browsing | 46,682 answers for 2,500 random franchises are equal. The comparison found two differences, both fixed. |
| Same answers as C#, administration | 79,179 answers for 3,000 random franchises are equal: drafts with their warnings and refusals, date reports, templates (export, preview, apply, broken files) and settings. |
| Collections | Created, filled, renamed, repaired and deleted. A member taken out by hand returns within 30 s. A collection of someone else is refused. |
| Administration page | Used in a browser: connect, create, reorder, date diagnostics, settings, a 5 MB poster, sync, delete. |
| Watched state | Per user, shown at once, never cached. "Next up" follows it. Playing an episode from the page marks it. |
| Restricted user | None of 210 hidden ids and names is in any answer. A change of access applies to the next request. |
| Not signed in / API key | 401 / 403 on every data route, before anything is read. |
| Web client through `web-transforms` | Page, episode viewer, paging while scrolling, Play, and cards in library listings work. Of your 190 JavaScript tests, 187 pass on the files here; the other 3 check release packages. |
| Refresh on `LibraryChanged` | Works, about 30 s after the change (see below). |
| Hidden originals | Work in all three libraries, for both users, and the collection opens as the franchise page. Added after the first trial on a real server. |
| README.md steps | Run on a Jellyfin-format database that Ferrofin exported and adopted again, without Docker. All live tests passed on it. |

## Timings

4 cores of a 2.1 GHz Xeon, everything on one machine. Medians in milliseconds, measured by the client, with the full plugin. "Cold" is with the
plugin's cache dropped; the server itself was warm.

**First step.** One series of 1,800 episodes through `http-fetch`: 70 to 95 ms for 1 MB, plus 6 to 12 ms to parse. The limit is 30 s.

| Request | Saga (207 entries) cold | cached | Ring (4,001 entries) cold | cached |
|---|---|---|---|---|
| Timeline, 50 entries | 81 | 10 | 263 | 8 |
| Outline (all names) | 91 | 23 | 295 | 42 |
| **5 pages at once, one user:** all done after | 100 | 36 | 307 | 34 |
| **5 pages at once, two users:** all done after | 118 | 35 | 502 | 34 |

Syncing both franchises takes about 0.1 s.

- One thread per plugin means requests queue. It does not matter at this size: the first of five fills the cache for the others.
- The first page right after a server restart took about 50 to 100 ms (Saga).
- If every stored item id is lost, the first page takes 0.9 s, because all 12,800 episodes are read to find the specials again.
- 300 requests at once: 138 answered, 162 refused with 503. The plugin was fine afterwards. The queue is shared, so somebody who is not
  signed in could cause such refusals too.
- Server memory went from 126 MB after start to 450 MB after the benchmark. That is the whole server; the plugin's part was not measured.

## What did not work, and the workarounds

| Expected or needed | What 1.6.0 does | Workaround |
|---|---|---|
| Episode numbers, series and provider ids from `query-items` | Not in `item-summary`, as you suspected. Asking for a series returns nothing, since only direct children count. | The server's own REST API through `http-fetch`. |
| A plugin may call its own server | Refused by default. The message names the egress list, which is not the setting that helps. | `FERROFIN_WASM_PRIVATE_HTTP_ALLOW` with the plugin's id. |
| Acting as the calling user | The token is withheld from plugins. | An administrator's API key and `userId`. |
| **`userId` limits what that key returns** | **Not always.** `/Items?ids=` and `/Items?parentId=` returned items from libraries the user cannot open. The host's `query-items` with `ids` and `user-id` did too. Blocked tags were applied. | Only ids proven visible by other requests are asked for (DECISIONS.md, 5). |
| All series and films in one list | A request with a key and no user returns a collection in place of its members. | `collapseBoxSetItems=false`. |
| An event when a user's access changes | `UserUpdated` is not forwarded to plugins. | The policy is read on every request. |
| `LibraryChanged` right after a change | Batched for `LibraryUpdateDuration`, 30 s by default. C# sees changes at once. | None. Lower that server setting if it matters. |
| Search by provider id | `anyProviderIdEquals` is ignored. | The plugin indexes series and films itself. |
| Plugin routes are protected | They are open to anyone, as documented. | Every route checks the caller. |

**One remaining gap.** If you block a single episode by tag or rating, it disappears from the pages at once, but its *name* stays in the page's
search for that user until `LibraryChanged` arrives, up to about 30 s. Changing a user's libraries or blocked tags has no such delay.

The leak in the fourth row may deserve a report to Ferrofin. It was seen with an administrator's API key; with a user's own token the
same requests were limited correctly.

## Different from the Jellyfin plugin

- Library changes take about 30 s to show, where C# sees them at once.
- An unavailable drive is reported as "missing" titles.
- Suggested TMDB collections show their id without the name, which the API does not give.
- The setting for how long to wait after library changes is gone: the server decides.
- 6 earlier versions of a franchise are kept, not 10. A deleted franchise is not kept aside; export first.

## What Ferrofin would need to add

In order of value to this plugin.

1. A way to call the server's API as the calling user, or without a stored key.
2. `userId` limiting `/Items?ids=`, `/Items?parentId=` and `query-items` in every case.
3. Season and episode numbers, series id, provider ids and dates in `item-summary`, and a search by provider id.
4. `UserUpdated`, and item changes without the 30 s delay.
5. Routes that require a signed-in user, so that anonymous requests cannot fill the queue.

## Not tested

- The full port on a real library. The proof of concept ran on one real Ferrofin 1.6.0 container with 9 imported franchises and 137 sources, all resolved.
- **Matching a collection on TMDB**: the test server could not reach a provider. The search, apply and refresh code follows the server's source.
  The same goes for TheTVDB lists.
- Dragging in the order editor, groups and anchors by mouse; the arrow buttons were used. The operations behind them are compared with C#.
- Parental ratings (blocked tags and libraries were tested), a server base URL, HTTPS, a server behind a proxy.
- Clients other than the web client in Chromium; phones; TV mode; themes.
- Memory of the plugin alone, days of running, a library scan during use, libraries much larger than 12,800 episodes.
