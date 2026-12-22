//! What a user gets to see, against a server that leaks as Ferrofin 1.6.0 does: `/Items?ids=` and `/Items?parentId=` with an
//! administrator's key ignore the access of the user they name.

use franchise_core::browse::{Browser, Library};
use franchise_core::model::*;
use franchise_core::validate::validate;
use franchise_core::{Error, ErrorKind, Id};
use franchise_rest::{Cache, Fetch, UserLibrary};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

const ADMIN: Id = Id(0xa0);
const RESTRICTED: Id = Id(0xa1);
const SHOWS: Id = Id(0xf1);
const MORE: Id = Id(0xf2);
const MAIN: Id = Id(0x100);
const NEXT: Id = Id(0x200);
const FILM: Id = Id(0x300);

struct Server {
    items: RefCell<Vec<Value>>,
    /// Libraries each user may open.
    access: RefCell<HashMap<Id, Vec<Id>>>,
    played: RefCell<Vec<Id>>,
    log: RefCell<Vec<String>>,
    status: Cell<u16>,
}

fn episode(series: Id, name: &str, library: Id, season: i32, n: i32, date: &str) -> Value {
    json!({"Id": Id(series.0 + (season as u128) * 0x10 + n as u128), "Type": "Episode", "Name": format!("{name} {season}x{n}"), "SeriesId": series, "SeasonId": Id(series.0 + 0x1000 + season as u128),
        "ParentIndexNumber": season, "IndexNumber": n, "PremiereDate": date, "Path": format!("/{name}/{season}x{n}"), "ProviderIds": {"Tvdb": format!("{name}{season}{n}")}, "library": library})
}

impl Server {
    fn new() -> Self {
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
        Self { items: items.into(), access: access.into(), played: RefCell::default(), log: RefCell::default(), status: Cell::new(200) }
    }

    fn requests(&self) -> Vec<String> {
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
            ["Users", id] => {
                let folders = access.get(&id.parse().ok()?)?;
                Some(json!({"Id": id, "Policy": {"EnableAllFolders": false, "EnabledFolders": folders, "IsDisabled": folders.is_empty()}}))
            }
            // The leak: ids are not checked against the user.
            ["Items"] if q.contains_key("ids") => list(items.iter().filter(|i| q["ids"].split(',').any(|id| i["Id"] == id)).map(shown).collect()),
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
    fn get(&self, path: &str) -> Result<(u16, Vec<u8>), String> {
        self.log.borrow_mut().push(path.into());
        if self.status.get() != 200 {
            return Ok((self.status.get(), vec![]));
        }
        Ok(self.answer(path).map_or((404, vec![]), |v| (200, serde_json::to_vec(&v).unwrap())))
    }
}

/// Main, with the film after episode 2 and its special after episode 3, then Next's special and Next.
fn franchise() -> Franchise {
    let source = |id: u128, kind: &str, item: Id, path: &str, provider: Value| json!({"id": Id(id), "ref": {"kind": kind, "lastItemId": item, "path": path, "providerIds": provider}});
    let anchor = |episode: i32| json!({"sourceId": Id(1), "season": 1, "episode": episode, "placement": "After"});
    let doc = json!({"schemaVersion": 3, "id": Id(9), "revision": 1, "name": "Saga",
        "sources": [
            source(1, "Series", MAIN, "/shows/Main", json!({"Tvdb": "1"})), source(2, "Series", NEXT, "/more/Next", json!({"Tvdb": "2"})), source(3, "Movie", FILM, "/more/Film.mkv", json!({"Tmdb": "3"})),
            source(4, "Episode", Id(MAIN.0 + 1), "/Main/0x1", json!({"Tvdb": "Main01"})), source(5, "Episode", Id(NEXT.0 + 1), "/Next/0x1", json!({"Tvdb": "Next01"}))],
        "views": [{"id": Id(10), "name": "Order", "presentation": "Flat", "sectionOverrides": [], "nodes": [
            {"type": "season", "id": Id(11), "sourceId": Id(1), "seasonNumber": 1},
            {"type": "item", "id": Id(12), "sourceId": Id(3), "category": "Movie", "anchor": anchor(2)},
            {"type": "item", "id": Id(13), "sourceId": Id(4), "category": "Special", "anchor": anchor(3)},
            {"type": "item", "id": Id(14), "sourceId": Id(5), "category": "Special"},
            {"type": "season", "id": Id(15), "sourceId": Id(2), "seasonNumber": 1}]}]});
    let doc = serde_json::from_value(doc).unwrap();
    assert_eq!(validate(&doc), Ok(()));
    doc
}

fn timeline(server: &Server, cache: &Cache, user: Id, doc: &Franchise) -> Result<Vec<(String, bool)>, Error> {
    let library = UserLibrary::new(cache, server, user)?;
    library.prefetch(doc)?;
    let page = Browser::new(&library, doc, library.timelines())?.timeline(Id(10), None, 0, 200, None)?;
    assert_eq!(page.total_record_count, page.items.len());
    Ok(page.items.into_iter().filter_map(|e| e.item).map(|i| (i.name().unwrap().to_owned(), i.played())).collect())
}

fn names(entries: Result<Vec<(String, bool)>, Error>) -> Vec<String> {
    entries.unwrap().into_iter().map(|e| e.0).collect()
}

const ALL: [&str; 9] = ["Main 1x1", "Main 1x2", "Film", "Main 1x3", "Main 0x1", "Main 1x4", "Next 0x1", "Next 1x1", "Next 1x2"];
const SHOWN: [&str; 5] = ["Main 1x1", "Main 1x2", "Main 1x3", "Main 0x1", "Main 1x4"];

#[test]
fn everyone_gets_their_own_part_in_order_with_watched_state() {
    let (server, cache, doc) = (Server::new(), Cache::new("t".into()), franchise());
    server.played.borrow_mut().push(FILM);
    let all = timeline(&server, &cache, ADMIN, &doc).unwrap();
    assert_eq!(all.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), ALL);
    assert_eq!(all.iter().filter(|e| e.1).map(|e| e.0.as_str()).collect::<Vec<_>>(), ["Film"]);
    assert_eq!(names(timeline(&server, &cache, RESTRICTED, &doc)), SHOWN);
}

#[test]
fn a_hidden_item_is_never_even_asked_for_by_id_with_the_users_name() {
    let (server, cache, doc) = (Server::new(), Cache::new("t".into()), franchise());
    timeline(&server, &cache, ADMIN, &doc).unwrap();
    let library = UserLibrary::new(&cache, &server, RESTRICTED).unwrap();
    server.requests();
    let hidden = [NEXT, FILM, Id(NEXT.0 + 1), Id(NEXT.0 + 0x11)];
    assert!(library.describe(&hidden).unwrap().is_empty() && library.labels(&hidden).unwrap().is_empty());
    assert_eq!(server.requests(), Vec::<String>::new());
    for id in hidden {
        assert_eq!(library.can_see(id), Ok(false));
    }
    assert!(library.episodes(NEXT).unwrap().is_empty() && library.seasons(NEXT).unwrap().is_empty() && library.season_items(NEXT).unwrap().is_empty());
    assert!(library.libraries_of(NEXT).unwrap().is_empty());
    assert_eq!(library.libraries_of(MAIN), Ok(vec![SHOWS]));
}

#[test]
fn a_change_of_access_applies_at_once_without_an_event() {
    let (server, cache, doc) = (Server::new(), Cache::new("t".into()), franchise());
    assert_eq!(names(timeline(&server, &cache, ADMIN, &doc)), ALL);
    server.access.borrow_mut().insert(ADMIN, vec![SHOWS]);
    assert_eq!(names(timeline(&server, &cache, ADMIN, &doc)), SHOWN);
    server.access.borrow_mut().insert(RESTRICTED, vec![MORE]);
    assert_eq!(names(timeline(&server, &cache, RESTRICTED, &doc)), ["Film", "Next 0x1", "Next 1x1", "Next 1x2"]);
    // A disabled user, and one the server does not know.
    server.access.borrow_mut().insert(RESTRICTED, vec![]);
    for user in [RESTRICTED, Id(0xbad)] {
        assert_eq!(timeline(&server, &cache, user, &doc), Err(Error::not_found()));
    }
}

#[test]
fn a_cached_page_needs_two_requests_and_a_library_change_reads_again() {
    let (server, cache, doc) = (Server::new(), Cache::new("t".into()), franchise());
    timeline(&server, &cache, ADMIN, &doc).unwrap();
    server.requests();
    server.items.borrow_mut().push(episode(MAIN, "Main", SHOWS, 1, 5, "2001-01-01T00:00:00.0000000Z"));
    server.played.borrow_mut().push(FILM);
    let cached = timeline(&server, &cache, ADMIN, &doc).unwrap();
    assert_eq!((cached.len(), cached[2].1), (9, true)); // watched state is never cached
    let paths: Vec<_> = server.requests().iter().map(|r| r.split('?').next().unwrap().to_owned()).collect();
    assert_eq!(paths, [format!("/Users/{ADMIN}"), "/Items".into()]);
    cache.library_changed();
    assert_eq!(names(timeline(&server, &cache, ADMIN, &doc))[5..7], ["Main 1x4", "Main 1x5"]);
}

#[test]
fn an_episode_with_a_new_id_is_found_by_its_provider_id_at_its_old_path() {
    let (server, cache, mut doc) = (Server::new(), Cache::new("t".into()), franchise());
    doc.sources[3].reference.last_item_id = Id(0xdead);
    assert_eq!(names(timeline(&server, &cache, RESTRICTED, &doc)), SHOWN);
    // At another path it is not taken over silently.
    doc.revision += 1;
    doc.sources[3].reference.path = Some("/elsewhere".into());
    assert!(!names(timeline(&server, &cache, RESTRICTED, &doc)).contains(&"Main 0x1".to_owned()));
}

#[test]
fn a_refused_key_is_reported_and_nothing_is_kept_from_it() {
    let (server, cache, doc) = (Server::new(), Cache::new("t".into()), franchise());
    for status in [401, 403, 500] {
        server.status.set(status);
        let error = timeline(&server, &cache, ADMIN, &doc).unwrap_err();
        assert_eq!((error.kind, error.status()), (ErrorKind::Unavailable, 502));
    }
    server.status.set(200);
    assert_eq!(names(timeline(&server, &cache, ADMIN, &doc)), ALL);
}
