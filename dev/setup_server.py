#!/usr/bin/env python3
"""Creates the libraries, the users and the API key on the throwaway test server, and scans. Run once on an empty data directory."""
import os
import time

import api

media = os.path.join(api.RUN_DIR, "media")
token, admin = api.login("admin", "synthetic-admin")

LIBRARIES = [("Shows", "tvshows", "shows"), ("More Shows", "tvshows", "shows2"), ("Movies", "movies", "movies")]
for name, kind, folder in LIBRARIES:
    off = [{"Type": t, "MetadataFetchers": [], "ImageFetchers": [], "MetadataFetcherOrder": [], "ImageFetcherOrder": []} for t in ("Series", "Season", "Episode", "Movie")]
    options = {"LibraryOptions": {"Enabled": True, "EnableInternetProviders": False, "EnableRealtimeMonitor": False, "TypeOptions": off, "PathInfos": [{"Path": os.path.join(media, folder)}]}}
    status, r = api.call("POST", "/Library/VirtualFolders", token, options, {"name": name, "collectionType": kind, "refreshLibrary": "false"})
    assert status in (200, 204), (status, r)

status, user = api.call("POST", "/Users/New", token, {"Name": "restricted", "Password": "synthetic-user"})
assert status == 200, (status, user)
folders = {f["Name"]: f["ItemId"] for f in api.call("GET", "/Library/VirtualFolders", token)[1]}
policy = user["Policy"] | {"EnableAllFolders": False, "EnabledFolders": [folders["Shows"]]}
status, r = api.call("POST", f"/Users/{user['Id']}/Policy", token, policy)
assert status == 204, (status, r)

api.call("POST", "/Auth/Keys", token, query={"app": "franchise-organizer"})
key = next(k["AccessToken"] for k in api.call("GET", "/Auth/Keys", token)[1]["Items"] if k["AppName"] == "franchise-organizer")
api.save({"adminId": admin, "restrictedId": user["Id"], "apiKey": key, "folders": folders})

start = time.time()
api.call("POST", "/Library/Refresh", token)
time.sleep(2)
api.wait_scan(token)
_, counts = api.call("GET", "/Items/Counts", token)
print({k: v for k, v in counts.items() if v}, f"scanned in {time.time() - start:.0f} s")
