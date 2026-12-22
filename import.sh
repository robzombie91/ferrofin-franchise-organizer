#!/usr/bin/env bash
# Gives the plugin its API key and imports the franchises and settings (such as hidden originals) of the Jellyfin plugin.
#   ./import.sh http://localhost:8097 /path/to/plugins/configurations/FranchiseOrganizer
# The files are only read. Asks for the API key, or takes it from FRANCHISE_API_KEY.
# SERVER_URL: the server's address as seen from inside itself (default http://127.0.0.1:8096).
set -euo pipefail
[ $# -eq 2 ] || { sed -n 2,5p "$0"; exit 2; }
url="${1%/}"; folder="$2"; plugin=d89ae449-6231-413b-b41c-3b68a8d851ca
[ -n "${FRANCHISE_API_KEY:-}" ] || { read -rsp "API key: " FRANCHISE_API_KEY; echo; }
# The key goes through a pipe, so it is not in the process list.
call() { curl -sS --fail-with-body -H @<(printf 'Authorization: MediaBrowser Token="%s"' "$FRANCHISE_API_KEY") -H 'Content-Type: application/json' "$@"; }

printf '{"ServerUrl":"%s","ApiKey":"%s"}' "${SERVER_URL:-http://127.0.0.1:8096}" "$FRANCHISE_API_KEY" \
  | call -X POST --data-binary @- "$url/Plugins/$plugin/Configuration" || { echo; echo "The configuration was refused. Is the plugin installed, and is this an API key of this server?"; exit 1; }
settings="$folder/settings.json"
[ ! -d "$folder/franchises" ] || folder="$folder/franchises"
shopt -s nullglob; files=(); failed=0
for file in "$folder"/*.json; do [ "${file##*/}" = settings.json ] || files+=("$file"); done
[ ${#files[@]} -gt 0 ] || { echo "No franchise files in $folder"; exit 1; }
for file in "${files[@]}"; do
  call -X POST --data-binary @"$file" "$url/Plugins/$plugin/web/Import" || { failed=1; echo " <- $file"; }
  echo
done
if [ -f "$settings" ]; then
  echo "Settings:"; call -X POST --data-binary @"$settings" "$url/Plugins/$plugin/web/Settings" || { failed=1; echo " <- $settings"; }
  echo
else
  echo "No settings.json in that folder, so originals are not hidden."
fi
echo "Health:"; call "$url/Plugins/$plugin/web/Health"; echo
exit $failed
