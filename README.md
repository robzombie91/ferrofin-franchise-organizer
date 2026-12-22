# Franchise Organizer for Ferrofin: plugin repository

## 0.2.1

Fixes the franchise page appearing below the collection page when a skin or script changes how lists are positioned.
Source: https://github.com/robzombie91/ferrofin-franchise-organizer/tree/f3402c5773a47e2914fb93177e37026d5b13dc07

## 0.2.0

Test release of the full port, for Ferrofin 1.6.0 (plugin ABI `ferrofin:plugin@0.5.0`).

It has all viewing modes, the editor, date diagnostics, templates, collections, artwork, settings and backup.

**Back up Ferrofin's data first.** The plugin creates and changes collections, only its own. It needs `FERROFIN_WASM_PRIVATE_HTTP_ALLOW=d89ae449-6231-413b-b41c-3b68a8d851ca` and an API key, which its page creates; see the [README](https://github.com/robzombie91/ferrofin-franchise-organizer/blob/193642ceafa47f37c4f17275edf378b6359f224b/README.md).

Tested with synthetic media only. Not tested: matching collections on TMDB, dragging in the order editor, and clients other than the web client in Chromium.

Plugin repository: `https://raw.githubusercontent.com/robzombie91/ferrofin-franchise-organizer/manifest/manifest.json`

Licence: GPL, see LICENSE. Source of 0.2.0: https://github.com/robzombie91/ferrofin-franchise-organizer/tree/193642ceafa47f37c4f17275edf378b6359f224b
