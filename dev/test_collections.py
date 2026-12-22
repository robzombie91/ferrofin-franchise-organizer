#!/usr/bin/env python3
"""Collections follow by themselves: a member taken out by hand returns after the server reports the change, and the scheduled task runs."""
import time

import api
import franchises

key = api.state()["apiKey"]
admin, _ = api.login("admin", "synthetic-admin")
box = next(f for f in api.plugin("GET", "/Admin/Franchises/Summaries", admin)[1] if f["Name"] == "Saga")["CollectionId"]
film = franchises.library(key)["Saga Film 2"]["Id"]
members = lambda: {i["Id"] for i in api.call("GET", "/Items", key, query={"parentId": box, "collapseBoxSetItems": "false"})[1]["Items"]}


def until(what, test, limit=50):
    start = time.time()
    while not test() and time.time() - start < limit:
        time.sleep(0.5)
    print("ok  " if test() else "FAIL", f"{what} ({time.time() - start:.0f} s)")


print("members", len(members()))
api.call("DELETE", f"/Collections/{box}/Items", key, query={"ids": film})
print("taken out by hand:", film not in members())
task = next(t for t in api.call("GET", "/ScheduledTasks", admin)[1] if t["Name"] == "Reconcile franchises")
api.call("POST", f"/ScheduledTasks/Running/{task['Id']}", admin)
until("the scheduled task puts it back", lambda: film in members(), 10)
api.call("DELETE", f"/Collections/{box}/Items", key, query={"ids": film})
until("the library change puts it back", lambda: film in members())
