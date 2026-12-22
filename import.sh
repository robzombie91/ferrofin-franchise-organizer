#!/usr/bin/env bash
# Gives the plugin its API key and imports the franchises and settings (such as hidden originals) of the Jellyfin plugin.
#   ./import.sh [--replace] http://localhost:8097 /path/to/plugins/configurations/FranchiseOrganizer
# What was imported before stays as it is now, with any edits made in Ferrofin. --replace overwrites it with the files.
# The files are only read. Asks for the API key, or takes it from FRANCHISE_API_KEY.
# SERVER_URL: the server's address as seen from inside itself (default http://127.0.0.1:8096).
set -euo pipefail
replace=; [ "${1:-}" != --replace ] || { replace='?replace=true'; shift; }
[ $# -eq 2 ] || { sed -n 2,6p "$0"; exit 2; }
url="${1%/}"; folder="$2"; plugin=d89ae449-6231-413b-b41c-3b68a8d851ca
[ -n "${FRANCHISE_API_KEY:-}" ] || { read -rsp "API key: " FRANCHISE_API_KEY; echo; }
# The key goes through a pipe, so it is not in the process list.
call() { curl -sS --fail-with-body -H @<(printf 'Authorization: MediaBrowser Token="%s"' "$FRANCHISE_API_KEY") -H 'Content-Type: application/json' "$@"; }

printf '{"ServerUrl":"%s","ApiKey":"%s"}' "${SERVER_URL:-http://127.0.0.1:8096}" "$FRANCHISE_API_KEY" \
  | call -X POST --data-binary @- "$url/Plugins/$plugin/Configuration" || { echo; echo "The configuration was refused. Is the plugin installed, and is this an API key of this server?"; exit 1; }
settings="$folder/settings.json"
artwork="$folder/artwork"
[ ! -d "$folder/franchises" ] || folder="$folder/franchises"
shopt -s nullglob; files=(); failed=0
for file in "$folder"/*.json; do [ "${file##*/}" = settings.json ] || files+=("$file"); done
[ ${#files[@]} -gt 0 ] || { echo "No franchise files in $folder"; exit 1; }
for file in "${files[@]}"; do
  call -X POST --data-binary @"$file" "$url/Plugins/$plugin/web/Import$replace" || { failed=1; echo " <- $file"; }
  echo
done
if [ -f "$settings" ]; then
  echo "Settings:"; call -X POST --data-binary @"$settings" "$url/Plugins/$plugin/web/Settings$replace" || { failed=1; echo " <- $settings"; }
  echo
  # Uploaded posters and backdrops that the settings use. The server takes at most 1 MB per request.
  for file in "$artwork"/*/{poster,backdrop}-*; do
    franchise="${file%/*}"; franchise="${franchise##*/}"; slot="${file##*/}"
    if [ "$(stat -c %s "$file")" -gt 716800 ]; then echo "Too large, upload it again in the plugin's page: $file"; continue; fi
    call -X POST --data-binary @"$file" "$url/Plugins/$plugin/web/Import/Artwork/$franchise/${slot%%-*}" || echo " <- $file"
    echo
  done
else
  echo "No settings.json in that folder, so originals are not hidden."
fi
echo "Health:"; call "$url/Plugins/$plugin/web/Health"; echo
exit $failed
