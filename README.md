# Franchise Organizer for Ferrofin

Build a single watch order for movies, TV episodes, and specials across your [Ferrofin](https://github.com/mangoleaf/ferrofin) libraries. Place a movie between seasons or a crossover special between episodes. Each viewer can open the franchise from their library and pick up where they left off.

[Installation](#installation) · [Updates](#updates) · [Jellyfin migration](#jellyfin-migration) · [Troubleshooting](#troubleshooting) · [Development](#development)

## Features

- **Watch orders** — Choose a viewing mode, arrange entries in the editor, and check release dates with built-in diagnostics.
- **Personal progress** — Track watched items and see **Next Up** for each user.
- **Library integration** — Open a franchise from its collection, customize posters and backdrops, and optionally hide individual titles from library listings.
- **Templates and backups** — Export a template, preview it before applying it, or back up your franchises.
- **Jellyfin import** — Bring over franchises, settings, and artwork from [Jellyfin Franchise Organizer](https://github.com/robzombie91/jellyfin-franchise-organizer).

## Installation

You’ll need administrator access to Ferrofin and permission to edit its server configuration. The plugin was tested on **Ferrofin 1.6.0** with a synthetic library. See [test results and known limitations](FINDINGS.md) for details.

### 1. Add the plugin repository

If you previously installed the plugin manually, follow [Switch to catalog updates](#switch-to-catalog-updates) first.

1. Open **Dashboard → Plugins → Repositories** and add this URL.

   ```text
   https://raw.githubusercontent.com/robzombie91/ferrofin-franchise-organizer/manifest/manifest.json
   ```

2. Open the plugin catalog and install **Franchise Organizer**.
3. Keep **File Transformation** enabled. Ferrofin uses this built-in feature to display franchise pages and cards in the web client. You can skip JS Injector.

### 2. Allow the plugin to contact Ferrofin

The plugin uses Ferrofin’s REST API to read library details and manage its own collections. Choose **one** of the following configuration methods, then restart Ferrofin.

**Server configuration** — Add this setting to `config.toml` in your Ferrofin data directory (`FERROFIN_DATA_DIR`, which defaults to `/data`).

```toml
wasm_private_http_allow = "d89ae449-6231-413b-b41c-3b68a8d851ca"
```

**Docker** — Set this environment variable on the Ferrofin container. Recreate the container to apply the change. Leave `HTTP_PROXY` unset.

```text
FERROFIN_WASM_PRIVATE_HTTP_ALLOW=d89ae449-6231-413b-b41c-3b68a8d851ca
```

### 3. Connect and create your first franchise

1. Sign in as an administrator and open **Dashboard → Franchise Organizer**.
2. Select **Connect**. Ferrofin creates a dedicated administrator API key for the plugin. You can view or revoke it under **Dashboard → API Keys**.
3. Create a franchise in the editor, add titles, arrange the watch order, and save. Existing Jellyfin users can [import their franchises](#import-your-franchises) instead.
4. Refresh the web client and open the franchise card in your library. Check that movies and specials appear where you placed them.

> [!NOTE]
> The plugin creates and updates its own collections. Make changes to those collections in the franchise editor. Sync can restore items removed directly from a managed collection.

## Updates

**Catalog installations** receive updates automatically while the repository is enabled. Restart Ferrofin to load the new version. Remove the repository to stop automatic updates from that source.

**Manual installations** can be updated by replacing `franchise-organizer.wasm` in the server’s `plugins/` directory. Restart Ferrofin, hard-refresh the web client with **Ctrl+Shift+R**, and open **Dashboard → Franchise Organizer**. Your franchises, settings, and API key are preserved.

If artwork from an earlier Jellyfin import is missing, run the [import script](#import-your-franchises) again without `--replace` to add it while preserving your edits.

### Switch to catalog updates

Remove only the manually installed `franchise-organizer.wasm` from `plugins/`. **Keep the `.state.json` file** that stores your franchises. Restart Ferrofin before [installing from the catalog](#installation). Otherwise, Ferrofin may report that the plugin “belongs to a compiled-in extension.”

## Jellyfin migration

If your library is already available in Ferrofin, skip to [Import your franchises](#import-your-franchises). To try Ferrofin alongside Jellyfin, use the [optional Docker walkthrough](#try-ferrofin-with-a-copy-of-your-library).

### Import your franchises

Connect the plugin first. You’ll need Bash, a local copy of this repository, and the folder containing your Jellyfin plugin’s franchise files. The default location is `plugins/configurations/FranchiseOrganizer` under the Jellyfin data directory.

Run the following from the repository root. Replace the example URL and path with your Ferrofin address and franchise folder.

```bash
./import.sh http://localhost:8096 /path/to/plugins/configurations/FranchiseOrganizer
```

Enter the plugin’s API key when prompted. The script hides your input and prints a result for each franchise, followed by a health report.

| Result | Meaning |
| --- | --- |
| `"Imported":false` | The franchise already exists. Your Ferrofin edits were preserved. |
| `"Status":"Ok"` | The health check passed. |
| `Unresolved` | A source matched no library item (`NotFound`) or matched multiple candidates. The plugin skips it until you resolve the match. |

The script reads `settings.json` for card placement, hidden originals, sort names, and descriptions. It imports posters and backdrops up to **700 KB each** and lists larger files for manual upload in the editor.

After import, manage your franchises in Ferrofin. Running the script again preserves existing franchises by default. **Use `--replace` only if you intend to overwrite them** with the Jellyfin versions.

If your server uses a base URL, include it in both addresses. `SERVER_URL` is the address Ferrofin uses internally. The second address is the one your shell uses to reach Ferrofin. This example uses the temporary Docker server and copy directory from the walkthrough below.

```bash
SERVER_URL=http://127.0.0.1:8096/yourbase \
  ./import.sh http://localhost:8097/yourbase "$COPY/franchise-organizer"
```

### Try Ferrofin with a copy of your library

This optional walkthrough starts a separate Ferrofin 1.6.0 server on port **8097**. Jellyfin only needs to be offline while you copy its data. Keep the original installation and data until you’ve verified the migration.

The documented Jellyfin database versions for this workflow are **10.11.8–10.11.11** and **12.0–12.4**. You’ll need Docker, enough disk space for the copy, and the [build tools](#build-from-source). Build the plugin first, then run the commands below in the same Bash session from the repository root.

<details>
<summary><strong>Show Docker setup, verification, and cleanup</strong></summary>

#### 1. Locate your Jellyfin files

`JELLYFIN` contains `data/jellyfin.db`, `root/`, and `metadata/`. `JELLYFIN_CONFIG` contains `system.xml`. Use paths on the Docker host.

| Installation | `JELLYFIN` | `JELLYFIN_CONFIG` |
| --- | --- | --- |
| Docker (`jellyfin/jellyfin`) | Host folder mounted at `/config` | Its `config/` subfolder |
| Docker (`linuxserver/jellyfin`) | The `data/` subfolder of the host folder mounted at `/config` | Host folder mounted at `/config` |
| Debian package | `/var/lib/jellyfin` | `/etc/jellyfin` |

Adjust these examples and choose a new, empty location for the copy. Keep it separate from the original data. Avoid symlinks back to Jellyfin.

```bash
export JELLYFIN=/srv/jellyfin/config
export JELLYFIN_CONFIG=/srv/jellyfin/config/config
export COPY="$HOME/ferrofin-test"
```

#### 2. Copy the database and configuration

The following example assumes a Docker container named `jellyfin`. For Debian, replace the stop and start commands with `sudo systemctl stop jellyfin` and `sudo systemctl start jellyfin`.

The copy contains password hashes, API keys, and watch history. Keep it private. The subshell restarts Jellyfin when the copy finishes or a copy command fails.

```bash
(
  set -eu
  mkdir -m 700 "$COPY"
  mkdir "$COPY/data" "$COPY/root" "$COPY/plugins"
  docker stop jellyfin
  trap 'docker start jellyfin' EXIT

  sudo cp -a "$JELLYFIN/data/jellyfin.db" "$COPY/data/"
  sudo cp -a "$JELLYFIN/root/default" "$COPY/root/"
  sudo cp -a "$JELLYFIN/metadata" "$COPY/"
  sudo cp -a "$JELLYFIN_CONFIG" "$COPY/config"

  for item in jellyfin.db-wal jellyfin.db-shm jellyfin.db-journal collections playlists device.txt; do
    if sudo test -e "$JELLYFIN/data/$item"; then
      sudo cp -a "$JELLYFIN/data/$item" "$COPY/data/"
    fi
  done

  source_dir="$JELLYFIN/plugins/configurations/FranchiseOrganizer"
  if sudo test -d "$source_dir"; then
    sudo cp -a "$source_dir" "$COPY/franchise-organizer"
  fi
)
```

Confirm that Jellyfin is running again and that the copy completed successfully before continuing.

#### 3. Start the separate server

The example uses UID and GID `1000:1000` for Ferrofin. Adjust them for your container and make sure your shell user can read the copied franchise files.

```bash
sudo cp dist/franchise-organizer.wasm "$COPY/plugins/"
sudo chown -R 1000:1000 "$COPY"
```

Mount each media folder **read-only** at the same container path shown in Jellyfin under **Dashboard → Libraries**. Repeat the media mount for each library. In this example, Jellyfin sees the host folder `/srv/media` as `/media`.

```bash
docker run -d --name ferrofin-test \
  -p 127.0.0.1:8097:8096 \
  -v "$COPY":/data \
  -v /srv/media:/media:ro \
  -e FERROFIN_WASM_PRIVATE_HTTP_ALLOW=d89ae449-6231-413b-b41c-3b68a8d851ca \
  ghcr.io/mangoleaf/ferrofin:v1.6.0
```

Check the logs for database adoption and `loaded wasm plugin`.

```bash
docker logs ferrofin-test 2>&1 | grep -iE "adopt|rewrote|wasm plugin|error" | head -20
```

#### 4. Connect and verify

Open <http://localhost:8097> in a private browser window and sign in with your Jellyfin administrator account. The copy shares your Jellyfin server ID, so keep it out of your Jellyfin apps.

Open **Dashboard → Franchise Organizer** and select **Connect**. If you copied existing franchises, run the [import](#import-your-franchises) against the separate server.

```bash
./import.sh http://localhost:8097 "$COPY/franchise-organizer"
```

Refresh the web client and compare the two libraries.

- Check where movies and specials appear between episodes.
- Verify watched status and **Next Up** with two different accounts.
- Sign in as a restricted user and check that franchise pages, search results, and cards exclude inaccessible titles.
- Open your largest franchise after a restart and again after the first load.

#### 5. Remove the temporary server

```bash
docker rm -f ferrofin-test
```

Review the path before deleting the temporary copy. If you used the default location, the following command removes only that directory. Save any edits you want to keep first.

```bash
printf 'Temporary copy: %s\n' "$COPY"
```

```bash
[ "$COPY" = "$HOME/ferrofin-test" ] && sudo rm -rI -- "$COPY"
```

</details>

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| Health report mentions the plugin’s declared egress allowlist | Verify the [private HTTP setting](#2-allow-the-plugin-to-contact-ferrofin) and plugin ID, then restart Ferrofin. |
| Server rejects the API key | Check **Dashboard → API Keys**. If you’re importing, rerun the script with a valid key. |
| Plugin can’t reach the server | Check the internal port, base URL, and `SERVER_URL` in the [import example](#import-your-franchises). |
| Import reports `This is not a franchise file` | Check that the file came from Jellyfin Franchise Organizer. Save the full error message if you report the issue. |
| Original titles still appear | Check for `"HideOriginals":true` and `"Collection":"Found"` in the health report. Originals are hidden only for users who can open the collection. Hard-refresh the page. |
| Franchise cards are missing | Confirm **File Transformation** is enabled, hard-refresh the page, and look for `[FranchiseOrganizer]` in the browser console. |

## Development

### Build from source

Install Git, [rustup](https://rustup.rs), and a C compiler (`build-essential` on Debian or Ubuntu). The build uses the pinned Rust toolchain and the `wasm32-wasip2` target.

```bash
git clone https://github.com/robzombie91/ferrofin-franchise-organizer.git
cd ferrofin-franchise-organizer
./build.sh
```

For a manual installation, copy `dist/franchise-organizer.wasm` into Ferrofin’s `plugins/` directory, then [configure server access](#2-allow-the-plugin-to-contact-ferrofin) and restart Ferrofin.

### Tests

Run the core logic, route, access control, and C# compatibility tests locally. These tests run without a Ferrofin server or a WebAssembly build.

```bash
cargo test
```

The scripts in `dev/` exercise a running server with a synthetic library. They use Python 3, a short MP4 sample for media generation, and Playwright for browser tests.

| Scripts | Purpose |
| --- | --- |
| `gen_media.py`, `server.sh`, `setup_server.py` | Generate media, start Ferrofin at `127.0.0.1:18096`, and create libraries, users, and an API key. |
| `install.py`, `franchises.py` | Configure the plugin and import two sample franchises. |
| `test_live.py`, `test_failures.py`, `test_collections.py` | Check watch order, access, progress, refresh behavior, error handling, and collections. |
| `browser.js`, `hiding.js`, `modes.js`, `skins.js`, `admin.js` | Test the web client and administration interface. |
| `bench.py` | Measure performance. |
| `golden/*.cs` | Record reference results from the original C# plugin. |

### Project structure

| Directory | Responsibilities |
| --- | --- |
| `crates/core` | Data model, validation, reference resolution, timelines, editing, dates, templates, and settings. |
| `crates/rest` | User-specific library access, REST API routes, storage, and collections. |
| `crates/plugin` | Ferrofin WebAssembly adapter and web client assets in `web/`. |

See [DECISIONS.md](DECISIONS.md) for design choices and [FINDINGS.md](FINDINGS.md) for compatibility tests, benchmarks, and limitations.

## License and credits

Franchise Organizer for Ferrofin is licensed under [GPL-3.0-only](LICENSE).

This project is derived from [Jellyfin Franchise Organizer](https://github.com/robzombie91/jellyfin-franchise-organizer) by robzombie91 (GPL-3.0). The Rust code in `crates/core` and `crates/rest` was ported from the original C# implementation. The web client in `crates/plugin/web` adapts the original client to Ferrofin’s API and behavior, with Ferrofin-specific integration in `ferrofin.js`.

- `crates/plugin/build.rs` comes from [ferrofin-plugin-template](https://github.com/mangoleaf/ferrofin-plugin-template) (MIT or Apache-2.0).
- `crates/plugin/wit` comes from [Ferrofin](https://github.com/mangoleaf/ferrofin) (GPL-3.0-only).

