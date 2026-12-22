#!/usr/bin/env bash
# Writes the plugin repository's manifest: every version published before, and this one. Publish it as manifest.json on the branch "manifest".
#   dev/manifest.sh <version> <wasm> [<present manifest.json>]
set -euo pipefail
cd "$(dirname "$0")/.."
version=$1 wasm=$2 before=${3:-}
meta() { sed -n '/^\[package.metadata.ferrofin\]/,/^\[/s/^'"$1"' = "\(.*\)"$/\1/p' crates/plugin/Cargo.toml; }
wit=$(find crates -name ferrofin-plugin.wit | head -1)
repo=https://github.com/robzombie91/ferrofin-franchise-organizer
jq -n --arg v "$version" --arg abi "$(sed -n 's/^package \(.*\);$/\1/p' "$wit")" --arg repo "$repo" --arg ts "$(date -u +%FT%TZ)" \
  --arg md5 "$(md5sum "$wasm" | cut -d' ' -f1)" --arg sha "$(sha256sum "$wasm" | cut -d' ' -f1)" \
  --arg guid "$(meta guid)" --arg name "$(meta name)" --arg text "$(meta description)" --arg owner "$(meta owner)" --arg cat "$(meta category)" \
  --argjson old "$([ -z "$before" ] && echo '[]' || jq '.[0].versions' "$before")" '
  if any($old[]; .version == $v) then error("version \($v) is published already; its file must not change") else
  [{name: $name, description: $text, overview: $text, owner: $owner, category: $cat, guid: $guid, versions: ([{
    version: $v, changelog: "See \($repo)/releases/tag/v\($v)", targetAbi: $abi, sourceUrl: "\($repo)/releases/download/v\($v)/franchise-organizer.wasm",
    checksum: $md5, sha256: $sha, timestamp: $ts, repositoryName: "Franchise Organizer", repositoryUrl: $repo}] + $old)}] end'
