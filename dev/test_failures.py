#!/usr/bin/env python3
"""What happens when something is wrong: `config` (bad key, dead address), `stale` (lost episode ids), `flood`, `first` (time of one page).
Run with the plugin installed; `state` prints what a user and an administrator are told."""
import copy
import sys
import time
import uuid
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

import api
import franchises

state = api.state()
key = state["apiKey"]
admin, _ = api.login("admin", "synthetic-admin")
SAGA = franchises.uid("Saga").replace("-", "")
PAGE = f"/Franchises/{SAGA}/Views/{franchises.uid('Saga view').replace('-', '')}/Timeline"


def show(what):
    start = time.perf_counter()
    status, page = api.plugin("GET", PAGE, admin, query={"limit": 200})
    ms = (time.perf_counter() - start) * 1e3
    health = api.plugin("GET", "/Health", admin)[1]
    print(f"{what}: page {status} {page.get('Detail') or page['TotalRecordCount']} in {ms:.0f} ms; health {health['Status']}: {health.get('Detail') or [len(f['Unresolved']) for f in health['Franchises']]}")


def configure(**changes):
    assert api.call("POST", f"/Plugins/{api.PLUGIN}/Configuration", admin, {"ServerUrl": api.BASE, "ApiKey": key} | changes)[0] == 204


match sys.argv[1]:
    case "state" | "first":
        show(sys.argv[1])
    case "config":
        good = franchises.documents(key)[0]
        for name, changes in (("bad key", {"ApiKey": "0" * 32}), ("no key", {"ApiKey": ""}), ("dead address", {"ServerUrl": "http://127.0.0.1:9"}), ("repaired", {})):
            configure(**changes)
            assert api.plugin("POST", "/Import", key, body=good, query={"replace": "true"})[0] == 200  # drops the cache
            show(name)
    case "stale":
        good = franchises.documents(key)[0]
        lost = copy.deepcopy(good)
        for source in lost["sources"]:
            source["ref"]["lastItemId"] = str(uuid.uuid4())
        for name, doc in (("ids all lost, found by provider id and path", lost), ("the same, cached", None), ("original", good)):
            if doc:
                assert api.plugin("POST", "/Import", key, body=doc, query={"replace": "true"})[0] == 200
            show(name)
    case "flood":
        with ThreadPoolExecutor(300) as pool:
            print("300 at once:", Counter(pool.map(lambda _: api.plugin("GET", PAGE, admin, query={"limit": 200})[0], range(300))))
        show("afterwards")
