#![allow(dead_code)]
//! A server that leaks as Ferrofin 1.6.0 does: `/Items?ids=` and `/Items?parentId=` with an
//! administrator's key ignore the access of the user they name.

use franchise_core::model::*;
use franchise_core::validate::validate;
use franchise_core::Id;
use franchise_rest::Fetch;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

pub const ADMIN: Id = Id(0xa0);
pub const RESTRICTED: Id = Id(0xa1);
pub const SHOWS: Id = Id(0xf1);
pub const MORE: Id = Id(0xf2);
pub const MAIN: Id = Id(0x100);
pub const NEXT: Id = Id(0x200);
pub const FILM: Id = Id(0x300);
pub const BOX: Id = Id(0x400);
pub const BOXES: Id = Id(0xf4);

pub struct Server {
    pub items: RefCell<Vec<Value>>,
    /// Libraries each user may open.
    pub access: RefCell<HashMap<Id, Vec<Id>>>,
    pub played: RefCell<Vec<Id>>,
    pub members: RefCell<HashMap<Id, Vec<Id>>>,
    pub files: RefCell<HashMap<String, Vec<u8>>>,
    pub log: RefCell<Vec<String>>,
    pub status: Cell<u16>,
}

pub fn episode(series: Id, name: &str, library: Id, season: i32, n: i32, date: &str) -> Value {
    json!({"Id": Id(series.0 + (season as u128) * 0x10 + n as u128), "Type": "Episode", "Name": format!("{name} {season}x{n}"), "SeriesId": series, "SeasonId": Id(series.0 + 0x1000 + season as u128),
        "ParentIndexNumber": season, "IndexNumber": n, "PremiereDate": date, "Path": format!("/{name}/{season}x{n}"), "ProviderIds": {"Tvdb": format!("{name}{season}{n}")}, "library": library})
}

impl Server {
    pub fn new() -> Self {
        let mut items = vec![
            json!({"Id": MAIN, "Type": "Series", "Name": "Main", "Path": "/shows/Main", "ProviderIds": {"Tvdb": "1"}, "library": SHOWS}),
            json!({"Id": NEXT, "Type": "Series", "Name": "Next", "Path": "/more/Next", "ProviderIds": {"Tvdb": "2"}, "library": MORE}),
            json!({"Id": FILM, "Type": "Movie", "Name": "Film", "Path": "/more/Film.mkv", "ProviderIds": {"Tmdb": "3"}, "library": MORE}),
        ];
        items.push(episode(MAIN, "Main", SHOWS, 0, 1, "2001-01-15T00:00:00.0000000Z"));
        items.extend((1..=4).map(|n| episode(MAIN, "Main", SHOWS, 1, n, "2001-01-01T00:00:00.0000000Z")));
        items.push(episode(NEXT, "Next", MORE, 0, 1, "2002-01-01T00:00:00.0000000Z"));
        items.extend((1..=2).map(|n| episode(NEXT, "Next", MORE, 1, n, "2002-01-01T00:00:00.0000000Z")));
        let access = HashMap::from([(ADMIN, vec![SHOWS, MORE]), (RESTRICTED, vec![SHOWS])]);
        Self { items: items.into(), access: access.into(), played: RefCell::default(), members: RefCell::default(), files: RefCell::default(), log: RefCell::default(), status: Cell::new(200) }
    }

    pub fn requests(&self) -> Vec<String> {
        std::mem::take(&mut self.log.borrow_mut())
    }

    fn answer(&self, path: &str) -> Option<Value> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let q: HashMap<&str, &str> = query.split('&').filter_map(|p| p.split_once('=')).collect();
        let access = self.access.borrow();
        let user = q.get("userId").map(|u| u.parse::<Id>().unwrap());
        let may = |i: &Value| user.is_none_or(|u| access[&u].contains(&serde_json::from_value(i["library"].clone()).unwrap()));
        let items = self.items.borrow();
        let find = |id: &str| items.iter().find(|i| i["Id"] == id).filter(|i| may(i));
        let shown = |i: &Value| {
            let mut i = i.clone();
            if user.is_some() {
                i["UserData"] = json!({"Played": self.played.borrow().iter().any(|p| i["Id"] == p.to_string())});
            }
            i
        };
        let list = |found: Vec<Value>| Some(json!({"TotalRecordCount": found.len(), "Items": found}));
        match path.trim_start_matches('/').split('/').collect::<Vec<_>>()[..] {
            ["Users"] => Some(json!([{"Id": RESTRICTED, "Policy": {"IsAdministrator": false}}, {"Id": ADMIN, "Policy": {"IsAdministrator": true}}])),
            ["Plugins"] => Some(json!([])),
            ["Items"] if q.contains_key("parentId") => list(self.members(q["parentId"].parse().unwrap()).iter().map(|m| json!({"Id": m})).collect()),
            ["Items", id, "Images"] => Some(items.iter().find(|i| i["Id"] == id)?["images"].clone()).map(|i| if i.is_null() { json!([]) } else { i }),
            ["Items", _, "Images", _] => Some(json!("picture")),
            ["Users", id] => {
                let folders = access.get(&id.parse().ok()?)?;
                Some(json!({"Id": id, "Policy": {"EnableAllFolders": false, "EnabledFolders": folders, "IsDisabled": folders.is_empty()}}))
            }
            // The leak: ids are not checked against the user.
            ["Items"] if q.contains_key("ids") => list(items.iter().filter(|i| q["ids"].split(',').any(|id| i["Id"] == id)).map(shown).collect()),
            // With a collection, a request that names no user gets that in place of its members (here: everything).
            ["Items"] if user.is_none() && q.get("collapseBoxSetItems") != Some(&"false") && find(&BOX.to_string()).is_some() => list(items.iter().filter(|i| i["Type"] == "BoxSet").map(shown).collect()),
            ["Items"] => list(items.iter().filter(|i| may(i) && q["includeItemTypes"].split(',').any(|t| i["Type"] == t)).map(shown).collect()),
            ["Items", id] => find(id).map(shown),
            ["Shows", id, "Episodes"] => find(id).and_then(|_| list(items.iter().filter(|i| i["SeriesId"] == id).map(shown).collect())),
            ["Shows", id, "Seasons"] => find(id).and_then(|s| {
                let season = |n: u128| json!({"Id": Id(id.parse::<Id>().unwrap().0 + 0x1000 + n), "Type": "Season", "Name": format!("{} {n}", s["Name"]), "IndexNumber": n});
                list((0..=1).map(season).collect())
            }),
            ["Library", "VirtualFolders"] => Some(json!([{"ItemId": SHOWS, "Locations": ["/shows"]}, {"ItemId": MORE, "Locations": ["/mor", "/more/"]}])),
            _ => panic!("unexpected request {path}"),
        }
    }
}

impl Fetch for Server {
    fn send(&self, method: &str, path: &str, body: Option<(&str, &[u8])>) -> Result<(u16, Vec<u8>), String> {
        self.log.borrow_mut().push(if method == "GET" { path.into() } else { format!("{method} {path}") });
        if self.status.get() != 200 {
            return Ok((self.status.get(), vec![]));
        }
        if method != "GET" {
            return Ok(self.write(method, path, body.map_or(&[], |b| b.1)));
        }
        Ok(self.answer(path).map_or((404, vec![]), |v| (200, serde_json::to_vec(&v).unwrap())))
    }

    fn download(&self, url: &str) -> Result<(u16, Vec<u8>), String> {
        Ok(self.files.borrow().get(url).map_or((404, vec![]), |f| (200, f.clone())))
    }
}

impl Server {
    pub fn item(&self, id: Id) -> Value {
        self.items.borrow().iter().find(|i| i["Id"] == id.to_string()).cloned().unwrap_or_default()
    }

    pub fn members(&self, id: Id) -> Vec<Id> {
        self.members.borrow().get(&id).cloned().unwrap_or_default()
    }

    // Collections, items and images, as far as the plugin writes them.
    fn write(&self, method: &str, path: &str, body: &[u8]) -> (u16, Vec<u8>) {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let q: HashMap<&str, &str> = query.split('&').filter_map(|p| p.split_once('=')).collect();
        let ids = || q["ids"].split(',').map(|i| i.parse::<Id>().unwrap());
        let mut items = self.items.borrow_mut();
        fn at<'a>(items: &'a mut [Value], id: &str) -> &'a mut Value {
            items.iter_mut().find(|i| i["Id"] == id).expect("an item that exists")
        }
        match (method, &path.trim_start_matches('/').split('/').collect::<Vec<_>>()[..]) {
            ("POST", ["Collections"]) => {
                let id = Id(0x9000 + items.len() as u128);
                let name = q["name"].replace("%20", " ").replace("%5B", "[").replace("%5D", "]");
                items.push(json!({"Id": id, "Type": "BoxSet", "Name": name, "Path": format!("/data/collections/{name} [boxset]"), "ProviderIds": {}, "Overview": "kept", "library": BOXES}));
                return (200, json!({"Id": id}).to_string().into_bytes());
            }
            ("POST", ["Collections", id, "Items"]) => self.members.borrow_mut().entry(id.parse().unwrap()).or_default().extend(ids()),
            ("DELETE", ["Collections", id, "Items"]) => self.members.borrow_mut().entry(id.parse().unwrap()).or_default().retain(|m| !ids().any(|i| i == *m)),
            ("POST", ["Items", id]) => {
                let new: Value = serde_json::from_slice(body).unwrap();
                assert_eq!(new["library"], at(&mut items, id)["library"], "the whole item has to be sent back");
                *at(&mut items, id) = new;
            }
            ("DELETE", ["Items", id]) => items.retain(|i| i["Id"] != *id),
            ("POST", ["Items", id, "Images", kind]) => {
                let tag = json!(format!("tag{}", body.len()));
                if *kind == "Primary" { at(&mut items, id)["ImageTags"] = json!({"Primary": tag}) } else { at(&mut items, id)["BackdropImageTags"] = json!([tag]) }
            }
            ("DELETE", ["Items", id, "Images", kind]) => drop(at(&mut items, id).as_object_mut().unwrap().remove(if *kind == "Primary" { "ImageTags" } else { "BackdropImageTags" })),
            _ => panic!("unexpected request {method} {path}"),
        }
        (204, vec![])
    }
}

/// Main, with the film after episode 2 and its special after episode 3, then Next's special and Next.
pub fn franchise() -> Franchise {
    let doc = serde_json::from_value(document()).unwrap();
    assert_eq!(validate(&doc), Ok(()));
    doc
}

pub fn document() -> Value {
    let source = |id: u128, kind: &str, item: Id, path: &str, provider: Value| json!({"id": Id(id), "ref": {"kind": kind, "lastItemId": item, "path": path, "providerIds": provider}});
    let anchor = |episode: i32| json!({"sourceId": Id(1), "season": 1, "episode": episode, "placement": "After"});
    json!({"schemaVersion": 3, "id": Id(9), "revision": 1, "name": "Saga",
        "sources": [
            source(1, "Series", MAIN, "/shows/Main", json!({"Tvdb": "1"})), source(2, "Series", NEXT, "/more/Next", json!({"Tvdb": "2"})), source(3, "Movie", FILM, "/more/Film.mkv", json!({"Tmdb": "3"})),
            source(4, "Episode", Id(MAIN.0 + 1), "/Main/0x1", json!({"Tvdb": "Main01"})), source(5, "Episode", Id(NEXT.0 + 1), "/Next/0x1", json!({"Tvdb": "Next01"}))],
        "views": [{"id": Id(10), "name": "Order", "presentation": "Flat", "sectionOverrides": [], "nodes": [
            {"type": "season", "id": Id(11), "sourceId": Id(1), "seasonNumber": 1},
            {"type": "item", "id": Id(12), "sourceId": Id(3), "category": "Movie", "anchor": anchor(2)},
            {"type": "item", "id": Id(13), "sourceId": Id(4), "category": "Special", "anchor": anchor(3)},
            {"type": "item", "id": Id(14), "sourceId": Id(5), "category": "Special"},
            {"type": "season", "id": Id(15), "sourceId": Id(2), "seasonNumber": 1}]}]})
}
