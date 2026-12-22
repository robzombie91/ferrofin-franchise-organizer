#!/usr/bin/env python3
"""Checks the installed plugin on the running test server: order, watched state, access, refresh. Changes watched state,
the restricted user's policy and one episode's metadata, and puts them back."""
import sys
import time

import api
import franchises

state = api.state()
key, admin_id, restricted_id = state["apiKey"], state["adminId"], state["restrictedId"]
admin, _ = api.login("admin", "synthetic-admin")
restricted, _ = api.login("restricted", "synthetic-user")
SAGA, RING = (franchises.uid(n).replace("-", "") for n in ("Saga", "Ring"))
VIEW = f"/Franchises/{SAGA}/Views/{franchises.uid('Saga view').replace('-', '')}"
failed = 0


def check(name, ok, detail=""):
    global failed
    failed += not ok
    print("ok  " if ok else "FAIL", name, "" if ok else detail)


def get(path, token, **query):
    return api.plugin("GET", path, token, query=query)


def timeline(token, **query):
    items, revision = [], None
    while True:
        status, page = get(VIEW + "/Timeline", token, startIndex=len(items), limit=100, **({"ifRevision": revision} if revision else {}), **query)
        if status == 412:  # the library changed between two pages: start again, as the web client does
            items, revision = [], None
            continue
        assert status == 200, (status, page)
        items += page["Items"]
        revision = page["Revision"]
        if len(items) >= page["TotalRecordCount"]:
            return items


def label(entry):
    i = entry["Item"]
    if i["Type"] == "Movie":
        return i["Name"]
    return f"{i['SeriesName']} S{i['ParentIndexNumber']:02}E{i['IndexNumber']:02}"


def episodes(series, season, first=1, last=99):
    names = [n for n in library if n.startswith(f"{series} S{season:02}E")]
    return sorted(n for n in names if first <= int(n[-2:]) <= last)


library = franchises.library(key)
one, three = lambda *r: episodes("Saga Main", 1, *r), lambda *r: episodes("Saga Main", 3, *r)
EXPECTED = (
    one(1, 4) + ["Saga Film 1"] + one(5, 6) + ["Saga Main S00E01"] + one(7)
    + episodes("Saga Main", 2) + ["Saga Film 2"]
    + episodes("Saga Next", 1, 1, 2) + ["Saga Main S00E02"] + episodes("Saga Next", 1, 3)
    + three(1, 5) + ["Saga Film 3", "Saga Main S00E03"] + three(6, 8) + ["Saga Film 4"] + three(9)
)
RESTRICTED = [n for n in EXPECTED if n.startswith("Saga Main")]

# Order.
entries = timeline(admin)
names = [label(e) for e in entries]
check(f"viewing order ({len(names)} entries)", names == EXPECTED, next(((i, a, b) for i, (a, b) in enumerate(zip(names, EXPECTED)) if a != b), (len(names), len(EXPECTED))))
double = next(e["Item"] for e in entries if label(e) == "Saga Main S01E11")
check("a file with two episodes is one entry", double.get("IndexNumberEnd") == 12 and "Saga Main S01E12" not in names)

# Access.
theirs = timeline(restricted)
check(f"the restricted user gets only their library ({len(theirs)} entries)", [label(e) for e in theirs] == RESTRICTED, [label(e) for e in theirs][:20])
hidden = [i for n, i in library.items() if i["Path"].find("/shows/") < 0 and n.startswith("Saga")]
words = {i["Id"] for i in hidden} | {f'"{i["Name"]}"' for i in hidden}
sections = get(VIEW + "/Sections", admin, presentation="flat", limit=100)[1]["Items"]
routes = [("/Franchises", {}), (f"/Franchises/{SAGA}", {}), (f"/Franchises/{SAGA}/Views", {}), (VIEW + "/Timeline", {"limit": 200}), (VIEW + "/Timeline/Outline", {}), (VIEW + "/Timeline/Next", {}),
          (VIEW + "/Sections", {"presentation": "flat"}), (VIEW + "/Sections", {"presentation": "grouped"}), (f"/PageInfo/{SAGA}", {}), (f"/Preferences/{SAGA}", {}), ("/LibraryEntries", {})]
found = {"admin": 0, "restricted": 0}
for path, query in routes:
    for name, token in (("admin", admin), ("restricted", restricted)):
        status, body = api.plugin("GET", path, token, query=query, raw=True)
        assert status == 200, (path, status, body)
        found[name] += sum(w.encode() in body for w in words)
    check(f"anonymous 401, API key 403: {path.replace(SAGA, '…')[:60]}", (get(path, None, **query)[0], get(path, key, **query)[0]) == (401, 400 if "Preferences" in path else 403))
check(f"{len(words)} hidden ids and names are in no answer to the restricted user", found["restricted"] == 0 and found["admin"] > 50, found)
for s in sections:
    query = {"season": s["SeasonNumber"]} if "SeasonNumber" in s else {}
    status, page = get(f"{VIEW}/Sections/{s['NodeId']}/Items", restricted, **query)
    ids = {i["Id"] for i in page["Items"]} if status == 200 else set()
    if ids & {i["Id"] for i in hidden} or status not in (200, 404):
        check("section items", False, (s["Name"], status))
check("section items hold nothing hidden", True)
for method, path in (("GET", "/Health"), ("POST", "/Import"), ("DELETE", f"/Import/{SAGA}")):
    check(f"{method} {path[:8]} is for administrators", (api.plugin(method, path, None)[0], api.plugin(method, path, restricted)[0]) == (401, 403))
check("a forged user id in the request changes nothing", get(VIEW + "/Timeline", restricted, userId=admin_id)[1]["TotalRecordCount"] == len(RESTRICTED))

# Watched state.
ids = {label(e): e["Item"]["Id"] for e in entries}
watched = EXPECTED[:5]
for n in watched:
    api.call("POST", f"/UserPlayedItems/{ids[n]}", admin)
played = [label(e) for e in timeline(admin) if e["Item"]["UserData"]["Played"]]
check("watched state shows at once", played == watched, played)
check("next is the first unwatched entry", label(get(VIEW + "/Timeline/Next", admin)[1]) == EXPECTED[5])
check("watched state is the user's own", not any(e["Item"]["UserData"]["Played"] for e in timeline(restricted)))
for n in watched:
    api.call("DELETE", f"/UserPlayedItems/{ids[n]}", admin)

# A change of access raises no event, and has to apply to the next request.
user = api.call("GET", f"/Users/{restricted_id}", admin)[1]["Policy"]


def policy(**changes):
    assert api.call("POST", f"/Users/{restricted_id}/Policy", admin, user | changes)[0] == 204


policy(EnabledFolders=[state["folders"]["Shows"], state["folders"]["Movies"]])
check("access to a library, given", [label(e) for e in timeline(restricted)] == [n for n in EXPECTED if not n.startswith("Saga Next")])
policy()
check("access to a library, taken away", [label(e) for e in timeline(restricted)] == RESTRICTED)
policy(EnabledFolders=[state["folders"]["More Shows"]])
check("another library", [label(e) for e in timeline(restricted)] == episodes("Saga Next", 1))
policy()


# The library changes.
def edit(item_id, **changes):
    dto = api.call("GET", f"/Items/{item_id}", admin, query={"userId": admin_id, "fields": "Tags,ProviderIds"})[1]
    status, r = api.call("POST", f"/Items/{item_id}", admin, dto | changes)
    assert status == 204, (status, r)


def until(what, test, limit=90):
    start = time.time()
    while not test() and time.time() - start < limit:
        time.sleep(0.25)
    check(f"{what} ({time.time() - start:.1f} s)", test())


target = "Saga Main S02E03"
version = lambda: api.plugin("GET", "/Health", admin)[1]["Cache"]["LibraryVersion"]
before, revision = version(), get(VIEW + "/Timeline", admin)[1]["Revision"]
edit(ids[target], Name="Renamed by the test", IndexNumber=90)
until("an edited episode number moves the episode", lambda: label(timeline(admin)[names.index("Saga Film 2") - 1]) == "Saga Main S02E90")
check("LibraryChanged arrived", version() > before, (before, version()))
check("a page of the old revision is refused", get(VIEW + "/Timeline", admin, startIndex=50, ifRevision=revision)[0] == 412)
edit(ids[target], Name=library[target]["Name"], IndexNumber=3)
until("and back", lambda: [label(e) for e in timeline(admin)] == EXPECTED)

# Hidden by a tag, on an item in a library the user can open.
policy(BlockedTags=["secret"])
timeline(restricted)  # cached under the new policy, so that only the event can drop it
edit(ids["Saga Main S00E01"], Tags=["secret"])
until("an episode with a blocked tag disappears for the restricted user", lambda: [label(e) for e in timeline(restricted)] == [n for n in RESTRICTED if n != "Saga Main S00E01"])
check("and stays for the administrator", [label(e) for e in timeline(admin)] == EXPECTED)
edit(ids["Saga Main S00E01"], Tags=[])
until("and is back without the tag", lambda: [label(e) for e in timeline(restricted)] == RESTRICTED)
policy()

# Client files.
for name, kind in (("main.js", "application/javascript"), ("franchise.css", "text/css")):
    status, body = api.plugin("GET", f"/Client/{name}", None, raw=True)
    check(f"{name} is served without signing in", status == 200 and len(body) > 1000)
for name in ("../state.json", "nothing.js", ""):
    check(f"Client/{name} is not", get(f"/Client/{name}", None)[0] in (401, 404))
status, page = api.call("GET", "/web/index.html", raw=True)
if status == 200:
    check("index.html loads the script", f"/Plugins/{api.PLUGIN}/web/Client/main.js".encode() in page)

print("FAILED" if failed else "all passed", failed or "")
sys.exit(bool(failed))
