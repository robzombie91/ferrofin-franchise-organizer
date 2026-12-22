# Findings

Tested on 2026-12-22 with the Ferrofin 1.6.0 Linux release binary (it reports itself as Jellyfin 12.4.0), jellyfin-web 12.4 built from source, and
a synthetic library: 150 series, 12,800 episodes, 200 films, one administrator, one user restricted to one library.

## Verdict: go, with conditions

A full port is viable. The part that could have ruled it out, reading large series through the server's own REST API, is fast. The logic
gives the same answers as the C# plugin. The web client runs almost unchanged.

The conditions:

1. **You accept an administrator's API key** in the plugin's configuration and one environment variable on the server. There is no other way in 1.6.0.
2. **Visibility stays the plugin's job.** With that key the server does not always limit answers to the user. The port handles this and tests it,
   but every new feature that reads items has to follow the same rule.
3. **It works on a copy of your data first** (README.md). Synthetic media does not have the oddities of a real library.

## What worked

| Question | Result |
|---|---|
| Plugin with a new id builds, installs, loads | Yes, 1.0 MB. The template's interface file differs from 1.6.0's only in comments. |
| Viewing order with films and specials between episodes | Correct: 207 entries compared with a hand-written expectation, on the live server and in the browser. |
| Same answers as C# | 46,682 answers for 2,500 random franchises are equal. The comparison found two differences, both fixed. |
| Watched state | Per user, shown at once, never cached. "Next up" follows it. Playing an episode from the page marks it. |
| Restricted user | None of 210 hidden ids and names is in any answer. A change of access applies to the next request. |
| Not signed in / API key | 401 / 403 on every data route, before anything is read. |
| Web client through `web-transforms` | Page, episode viewer, paging while scrolling, Play, and cards in library listings work. Six lines changed. Your 67 JavaScript tests for these files pass. |
| Refresh on `LibraryChanged` | Works, about 30 s after the change (see below). |
| Hidden originals | Work in all three libraries, for both users, and the collection opens as the franchise page. Added after the first trial on a real server. |
| README.md steps | Run on a Jellyfin-format database that Ferrofin exported and adopted again, without Docker. All live tests passed on it. |

## Timings

4 cores of a 2.1 GHz Xeon, everything on one machine. Medians in milliseconds, measured by the client. "Cold" is with the plugin's cache dropped;
the server itself was warm.

**First step.** One series of 1,800 episodes through `http-fetch`: 70 to 95 ms for 1 MB, plus 6 to 12 ms to parse. The limit is 30 s.

| Request | Saga (207 entries) cold | cached | Ring (4,001 entries) cold | cached |
|---|---|---|---|---|
| Timeline, 50 entries | 79 | 8 | 290 | 8 |
| Timeline, 200 entries | 95 | 18 | 299 | 23 |
| Outline (all names) | 92 | 21 | 314 | 47 |
| Next up | 82 | 14 | 311 | 12 |
| Sections | 90 | 24 | 312 | 39 |
| **5 pages at once, one user:** all done after | 111 | 42 | 325 | 42 |
| **5 pages at once, two users:** all done after | 143 | 42 | 556 | 43 |

- One thread per plugin means requests queue. It does not matter at this size: the first of five fills the cache for the others.
- The first page right after a server restart took 103 ms (Saga).
- If every stored item id is lost, the first page takes 1.0 s, because all 12,800 episodes are read to find the specials again.
- 300 requests at once: 140 answered, 160 refused with 503. The plugin was fine afterwards. The queue is shared, so somebody who is not
  signed in could cause such refusals too.
- Server memory went from 126 MB after start to 453 MB after the benchmark. That is the whole server; the plugin's part was not measured.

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

## What Ferrofin would need to add

In order of value to this plugin. None blocks a port.

1. A way to call the server's API as the calling user, or without a stored key.
2. `userId` limiting `/Items?ids=`, `/Items?parentId=` and `query-items` in every case.
3. Season and episode numbers, series id, provider ids and dates in `item-summary`, and a search by provider id.
4. `UserUpdated`, and item changes without the 30 s delay.
5. Plugin files larger than 1 MiB for uploaded artwork, and control of collections the plugin did not create.
6. Routes that require a signed-in user, so that anonymous requests cannot fill the queue.

## Not tested

- A real library in detail. The plugin was installed in one real Ferrofin 1.6.0 container and showed its franchises; order, access and
  speed were not checked there by these tests.
- The Docker steps in README.md: no container could be run here. The paths and the user id come from Ferrofin's Dockerfile and documentation.
- Parental ratings (blocked tags and libraries were tested), a server base URL, HTTPS, a server behind a proxy.
- Clients other than the web client in Chromium; phones; TV mode; themes.
- Memory of the plugin alone, days of running, a library scan during use, libraries much larger than 12,800 episodes.
- Artwork: the synthetic media has no pictures.

## Remaining work for a full port

This port has about 2,900 lines of Rust; the C# plugin has about 12,400. Sizes are judgements, not measurements.

| Part | Size | Risk |
|---|---|---|
| Release Order and season views | Small | Low. The logic is ported and matches C#; they are only hidden. Dates need checks against real data. |
| Saved page settings | Small | Low. State is 1 MiB per value, 8 MiB in total. |
| Editor: storage with revisions and backups, view editing, search, drafts, settings page | Large | Medium. Most of the C# code is here. No missing interface was found. |
| Templates and community list | Medium | Low. Needs one declared public host. |
| Collections | Medium | **High.** Plugins may only change collections they created. Existing ones would need the REST API and the key, which was not tried. |
| Uploaded artwork | Medium | **High.** 1 MiB per request and per value, 8 MiB in total. Needs pictures shrunk in the browser, or the server's image API. |

Suggested order: your test on a copy, then a small trial of collections through the REST API, since that is the largest unknown, then the editor.
