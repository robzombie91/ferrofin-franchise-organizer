#!/usr/bin/env python3
"""Builds two franchises in the C# plugin's file format from the synthetic library, and imports them into the plugin.

Saga: 2 series, 4 films and 3 specials, with films and specials between episodes. Ring: 3 series with 4,000 episodes and a film."""
import json
import os
import uuid

import api


def uid(name):
    return str(uuid.uuid5(uuid.NAMESPACE_URL, "franchise-poc/" + name))


class Builder:
    def __init__(self, items, name):
        self.items, self.name, self.sources, self.count = items, name, {}, 0

    def source(self, title):
        i = self.items[title]
        ref = {"kind": i["Type"], "lastItemId": str(uuid.UUID(i["Id"])), "path": i["Path"], "providerIds": i["ProviderIds"], "title": i["Name"], "year": i.get("ProductionYear")}
        return self.sources.setdefault(title, {"id": uid(self.name + title), "ref": ref})["id"]

    def node(self, node_type, **values):
        self.count += 1
        return {"type": node_type, "id": uid(f"{self.name} node {self.count}")} | values

    def series(self, title):
        return self.node("series", sourceId=self.source(title))

    def season(self, title, number, first=None, last=None):
        ends = {k: v for k, v in (("firstEpisode", first), ("lastEpisode", last)) if v}
        return self.node("season", sourceId=self.source(title), seasonNumber=number, **ends)

    def item(self, title, category="Movie", anchor=None):
        if anchor:
            series, season, episode, placement = anchor
            anchor = {"sourceId": self.source(series), "season": season, "episode": episode, "placement": placement}
        return self.node("item", sourceId=self.source(title), category=category, anchor=anchor)

    def document(self, nodes, collection=None):
        view = {"id": uid(self.name + " view"), "name": "Viewing Order", "presentation": "Flat", "nodes": nodes, "sectionOverrides": []}
        return {"schemaVersion": 4, "id": uid(self.name), "revision": 1, "name": self.name, "collectionId": collection, "sources": list(self.sources.values()), "views": [view]}


def library(key):
    fields = {"recursive": "true", "collapseBoxSetItems": "false", "fields": "Path,ProviderIds"}
    rows = api.call("GET", "/Items", key, query=fields | {"includeItemTypes": "Series,Movie"})[1]["Items"]
    items = {i["Name"]: i for i in rows}
    for name in ("Saga Main", "Saga Next"):
        episodes = api.call("GET", f"/Shows/{items[name]['Id']}/Episodes", key, query={"fields": "Path,ProviderIds"})[1]["Items"]
        items |= {f"{name} S{e['ParentIndexNumber']:02}E{e['IndexNumber']:02}": e for e in episodes}
    return items


def collection(key, members):
    """The collection "Saga", created if it is not there."""
    found = api.call("GET", "/Items", key, query={"recursive": "true", "includeItemTypes": "BoxSet"})[1]["Items"]
    box = next((i["Id"] for i in found if i["Name"] == "Saga"), None) or api.call("POST", "/Collections", key, query={"name": "Saga", "ids": members})[1]["Id"]
    return str(uuid.UUID(box))


def documents(key):
    items = library(key)
    b = Builder(items, "Saga")
    group = b.node("group", name="Interlude", kind="Arc", children=[b.item("Saga Film 3"), b.item("Saga Main S00E03", "Special")])
    for child in group["children"]:
        del child["type"]
    members = ",".join(items[n]["Id"] for n in ("Saga Main", "Saga Next", "Saga Film 1", "Saga Film 2", "Saga Film 3", "Saga Film 4"))
    saga = b.document([
        b.season("Saga Main", 1),
        b.item("Saga Film 1", anchor=("Saga Main", 1, 4, "After")),
        b.item("Saga Main S00E01", "Special", ("Saga Main", 1, 7, "Before")),
        b.season("Saga Main", 2),
        b.item("Saga Film 2"),
        b.season("Saga Next", 1),
        b.item("Saga Main S00E02", "Special", ("Saga Next", 1, 2, "After")),
        b.season("Saga Main", 3, last=5),
        group,
        b.season("Saga Main", 3, first=6),
        b.item("Saga Film 4", anchor=("Saga Main", 3, 8, "After")),
    ], collection(key, members))
    r = Builder(items, "Ring")
    ring = r.document([r.series("Ring A"), r.series("Ring B"), r.series("Ring C"), r.item("Filler Film 005")])
    return [saga, ring]


if __name__ == "__main__":
    state = api.state()
    out = os.path.join(api.RUN_DIR, "franchises")
    os.makedirs(out, exist_ok=True)
    for doc in documents(state["apiKey"]):
        with open(os.path.join(out, doc["id"].replace("-", "") + ".json"), "w", encoding="utf-8") as f:
            json.dump(doc, f, indent=1)
        print(api.plugin("POST", "/Import", state["apiKey"], body=doc, query={"replace": "true"}))
    settings = {"hideOriginals": [uid("Saga")], "notInLibrary": []}
    with open(os.path.join(api.RUN_DIR, "settings.json"), "w", encoding="utf-8") as f:
        json.dump(settings, f)
    print(api.plugin("POST", "/Settings", state["apiKey"], body=settings, query={"replace": "true"}))
