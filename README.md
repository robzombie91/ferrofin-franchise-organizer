# Franchise Organizer for Ferrofin: proof of concept

A port of the Viewing Order part of [Jellyfin Franchise Organizer](https://github.com/robzombie91/jellyfin-franchise-organizer)
(C#) to a [Ferrofin](https://github.com/mangoleaf/ferrofin) WASM plugin (Rust). It answers one question: is a full port
viable? See [FINDINGS.md](FINDINGS.md) for the answer and [DECISIONS.md](DECISIONS.md) for the choices made.

It is read only: it shows franchises made with the Jellyfin plugin, in Viewing Order, with each user's own watched state.
It has no editor. It is not a release, and it was tested only with Ferrofin 1.6.0 and synthetic media.

## Test it on a copy of your data

This starts a second server, on port 8097, from a **copy** of your Jellyfin data. Your Jellyfin is only stopped while the
copy is made. You need Docker, [rustup](https://rustup.rs), a C compiler (`build-essential`) and room for the copy.

Ferrofin adopts databases of Jellyfin 10.11.8 to 10.11.11 and 12.0 to 12.4.

### 1. Build the plugin

```bash
git clone -b claude/franchise-organizer-poc https://github.com/robzombie91/ferrofin-franchise-organizer
```

```bash
cd ferrofin-franchise-organizer && ./build.sh
```

This gives `dist/franchise-organizer.wasm`.

### 2. Copy your Jellyfin data

Set these for your system. `JELLYFIN` is the folder that holds `data/jellyfin.db`, `root/` and `metadata/`.
`JELLYFIN_CONFIG` is the one that holds `system.xml`.

| Installation | `JELLYFIN` | `JELLYFIN_CONFIG` |
|---|---|---|
| Docker, `jellyfin/jellyfin` | the folder mounted at `/config` | its `config` folder |
| Docker, `linuxserver/jellyfin` | the `data` folder in the one mounted at `/config` | the folder mounted at `/config` |
| Debian package | `/var/lib/jellyfin` | `/etc/jellyfin` |

```bash
export JELLYFIN=/srv/jellyfin/config JELLYFIN_CONFIG=/srv/jellyfin/config/config COPY=$HOME/ferrofin-test
```

Stop Jellyfin (Docker shown; for the package: `sudo systemctl stop jellyfin`), so that the database is complete:

```bash
docker stop jellyfin
```

```bash
mkdir "$COPY" "$COPY/data" "$COPY/root" "$COPY/plugins" && sudo cp -a "$JELLYFIN"/data/jellyfin.db* "$COPY/data/" && sudo cp -a "$JELLYFIN/root/default" "$COPY/root/" && sudo cp -a "$JELLYFIN/metadata" "$COPY/" && sudo cp -a "$JELLYFIN_CONFIG" "$COPY/config"
```

```bash
for d in collections playlists; do [ ! -d "$JELLYFIN/data/$d" ] || sudo cp -a "$JELLYFIN/data/$d" "$COPY/data/"; done; [ ! -f "$JELLYFIN/data/device.txt" ] || sudo cp -a "$JELLYFIN/data/device.txt" "$COPY/data/"
```

```bash
sudo cp -a "$JELLYFIN/plugins/configurations/FranchiseOrganizer" "$COPY/franchise-organizer"
```

Start Jellyfin again:

```bash
docker start jellyfin
```

`cp` does not write to the originals. Do not swap a folder of the copy for a link to the original.

### 3. Add the plugin and start Ferrofin

```bash
sudo cp dist/franchise-organizer.wasm "$COPY/plugins/" && sudo chown -R 1000:1000 "$COPY" && sudo chmod -R a+rX "$COPY/franchise-organizer"
```

Mount your media **read only, at the same path Jellyfin sees it** (the path under Dashboard, Libraries). Repeat the media
line for each folder.

```bash
docker run -d --name ferrofin-test \
  -p 127.0.0.1:8097:8096 \
  -v "$COPY":/data \
  -v /srv/media:/media:ro \
  -e FERROFIN_WASM_PRIVATE_HTTP_ALLOW=d89ae449-6231-413b-b41c-3b68a8d851ca \
  ghcr.io/mangoleaf/ferrofin:v1.6.0
```

The variable lets this one plugin call the server it runs in. For a Ferrofin you already have, the line
`wasm_private_http_allow = "d89ae449-6231-413b-b41c-3b68a8d851ca"` in `config.toml` does the same, without making the container
again. That file and `plugins/` are in the folder `FERROFIN_DATA_DIR` names (`/data` unless changed). Restart after either change. Do not set `HTTP_PROXY` for this container.
To open it from another computer, use `-p 8097:8096`, on a trusted network only.

```bash
docker logs ferrofin-test 2>&1 | grep -iE "adopt|rewrote|wasm plugin|error" | head -20
```

Expect a line about the adopted database and one with `loaded wasm plugin`.

### 4. Give the plugin a key and your franchises

1. Open <http://localhost:8097> in a **private browser window** and sign in as your Jellyfin administrator. The copy has the
   same server id as your Jellyfin, so do not add it to the Jellyfin apps.
2. Create a key in Dashboard, API Keys. The keys copied from Jellyfin are valid too, but a new one is easy to remove.
3. Import. The script asks for the key and does not show it:

```bash
./import.sh http://localhost:8097 "$COPY/franchise-organizer"
```

It prints one line per franchise, then a health report. `"Status":"Ok"` is good. `Unresolved` lists sources that lead to no
item, as `NotFound` or as more than one candidate; those are left out of the franchise.

The settings come from `settings.json` in the same folder: hidden originals, card placement, sort names and descriptions. Originals
are hidden only where `HideOriginals` is true and `Collection` is `Found` in the report, and only for users who can open that
collection. Import again after changing anything in Jellyfin.

If your Jellyfin had a base URL, the server also has it inside the container. Then use
`SERVER_URL=http://127.0.0.1:8096/yourbase ./import.sh http://localhost:8097/yourbase "$COPY/franchise-organizer"`.

### 5. Look at it

Reload the page. Franchise cards are in the library listings (sorted by name), and a franchise's collection opens as the
franchise page. Compare with your Jellyfin:

- the order, above all where films and specials sit between episodes;
- watched marks and "Next up", for you and for another user;
- as a **restricted user**: nothing they cannot open in Jellyfin may appear, in the page, in its search, or in the cards;
- the time to open your largest franchise, once just after a restart and once more.

Not there, by design: editing, Release Order and the season views, saved page settings, and uploaded artwork.

### If something is wrong

| You see | Reason |
|---|---|
| Health says `not in the plugin's declared egress allowlist` | `FERROFIN_WASM_PRIVATE_HTTP_ALLOW` is missing or has another id. |
| Health says the server refused the key | Run `import.sh` again with a valid key. |
| Health says it could not be reached | Another port or a base URL: see `SERVER_URL` above. |
| `This is not a franchise file` on import | The file has something this port does not know. Please keep the message. |
| Originals are not hidden | See `HideOriginals` and `Collection` in the health report. Hard reload the page. |
| No franchise cards | Hard reload the page. Look for `[FranchiseOrganizer]` in the browser's console. |

`import.sh` can be run again at any time. It replaces what it imported before and ends with the health report.

### 6. Remove it

```bash
docker rm -f ferrofin-test
```

The copy holds your users' password hashes, API keys and watch history. Delete it when you are done:

```bash
sudo rm -r "$COPY"
```

## Tests

`cargo test` runs the logic, the routes and access rules, and the comparison with answers recorded from the C# plugin. It
needs no WASM and no server.

The scripts in `dev/` build a synthetic library and test a real server (Python 3; `gen_media.py` needs any
short MP4 file as a sample, `browser.js` needs Playwright):

| Script | Does |
|---|---|
| `gen_media.py`, `server.sh`, `setup_server.py` | make the media, run Ferrofin on 127.0.0.1:18096, create libraries, users and a key |
| `install.py`, `franchises.py` | configure the plugin and import two franchises |
| `test_live.py`, `test_failures.py`, `hiding.js`, `browser.js` | test order, access, watched state and refresh; failures; the web client |
| `bench.py` | time it |
| `golden/GoldenExport.cs` | record answers of the C# plugin |

## Layout

- `crates/core`: model, validation, reference resolution, timeline. No HTTP, no WASM.
- `crates/rest`: the library as one user sees it, through the server's REST API, and the routes. No WASM.
- `crates/plugin`: the adapter to Ferrofin, and the web client's files in `web/`.

## Licence and credits

GPL-3.0-only, see [LICENSE](LICENSE). This is a derived work of
[Jellyfin Franchise Organizer](https://github.com/robzombie91/jellyfin-franchise-organizer) by robzombie91 (GPL-3.0): the Rust
code in `crates/core` and `crates/rest` is ported from its C#, and the files in `crates/plugin/web` are its web client, changed
only in the address of the API.

`crates/plugin/build.rs` comes from [ferrofin-plugin-template](https://github.com/mangoleaf/ferrofin-plugin-template) (MIT or
Apache-2.0) and `crates/plugin/wit` from [Ferrofin](https://github.com/mangoleaf/ferrofin) (GPL-3.0-only).
