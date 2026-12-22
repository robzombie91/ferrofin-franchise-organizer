#!/usr/bin/env python3
"""Times the plugin on the running test server: cold (its cache dropped), cached, and five requests at once."""
import json
import os
import statistics
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor

import api
import franchises

state = api.state()
key = state["apiKey"]
admin, _ = api.login("admin", "synthetic-admin")
restricted, _ = api.login("restricted", "synthetic-user")
docs = {d["name"]: d for d in franchises.documents(key)}
short = lambda s: s.replace("-", "")


def cold():
    """An import drops everything cached, as LibraryChanged does."""
    assert api.plugin("POST", "/Import", key, body=docs["Ring"], query={"replace": "true"})[0] == 200


def timed(path, token, **query):
    start = time.perf_counter()
    status, body = api.plugin("GET", path, token, query=query, raw=True)
    assert status in (200, 204), (path, status, body)
    return (time.perf_counter() - start) * 1e3, len(body)


def line(what, times, size=0):
    print(f"{what:58} median {statistics.median(times):7.1f}  max {max(times):7.1f} ms  {size / 1024:7.0f} KiB")


for name in ("Saga", "Ring"):
    doc = docs[name]
    base = f"/Franchises/{short(doc['id'])}"
    view = f"{base}/Views/{short(doc['views'][0]['id'])}"
    total = json.loads(api.plugin("GET", view + "/Timeline", admin, query={"limit": 1}, raw=True)[1])["TotalRecordCount"]
    print(f"\n{name}: {total} entries")
    routes = [("Timeline, first 50", view + "/Timeline", {"limit": 50}), ("Timeline, last 50", view + "/Timeline", {"limit": 50, "startIndex": total - 50}), ("Timeline, 200", view + "/Timeline", {"limit": 200}),
              ("Outline", view + "/Timeline/Outline", {}), ("Next", view + "/Timeline/Next", {}), ("Sections, flat", view + "/Sections", {"presentation": "flat", "limit": 100}), ("PageInfo", "/PageInfo/" + short(doc["id"]), {})]
    for what, path, query in routes:
        runs = []
        for _ in range(5):
            cold()
            runs.append(timed(path, admin, **query))
        line(f"cold    {what}", [r[0] for r in runs], runs[0][1])
    for what, path, query in routes:
        timed(path, admin, **query)
        runs = [timed(path, admin, **query) for _ in range(30)]
        line(f"cached  {what}", [r[0] for r in runs], runs[0][1])
    page = [(view + "/Timeline", {"limit": 50, "startIndex": 50 * i % max(total - 50, 1)}) for i in range(5)]
    for what, prepare, count in (("cold", cold, 5), ("cached", lambda: None, 20)):
        for users in ((admin,), (admin, restricted)):
            single, whole = [], []
            for _ in range(count):
                prepare()
                with ThreadPoolExecutor(5) as pool:
                    start = time.perf_counter()
                    single += [t for t, _ in pool.map(lambda p: timed(p[1][0], users[p[0] % len(users)], **p[1][1]), enumerate(page))]
                    whole.append((time.perf_counter() - start) * 1e3)
            line(f"{what:7} 5 pages at once, {len(users)} user(s): each", single)
            line(f"{what:7} 5 pages at once, {len(users)} user(s): all five", whole)

print("\nFor comparison")
line("Franchises (list)", [timed("/Franchises", admin, limit=200)[0] for _ in range(20)])
line("LibraryEntries", [timed("/LibraryEntries", admin)[0] for _ in range(20)])
line("Client/browser.js", [timed("/Client/browser.js", None)[0] for _ in range(20)])
times = []
for _ in range(20):
    start = time.perf_counter()
    api.call("GET", "/Items", admin, query={"recursive": "true", "includeItemTypes": "Episode", "limit": 50, "userId": state["adminId"], "fields": "Overview,PrimaryImageAspectRatio,ProviderIds"})
    times.append((time.perf_counter() - start) * 1e3)
line("The server's own /Items, 50 episodes", times)
pid = open(os.path.join(api.RUN_DIR, "server.pid"), encoding="utf-8").read().strip()
print("server memory:", subprocess.run(["grep", "VmRSS", f"/proc/{pid}/status"], capture_output=True, text=True, check=True).stdout.split()[1], "KiB")
print("cache:", api.plugin("GET", "/Health", key)[1]["Cache"])
