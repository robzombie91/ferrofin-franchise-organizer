//! The routes: who may ask, for whom they answer, and the JSON the web client reads.
mod common;
use common::*;
use franchise_core::Id;
use franchise_rest::api::{Api, Request, Store};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Default)]
struct State(RefCell<HashMap<String, Vec<u8>>>);

impl Store for State {
    fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.0.borrow().get(key).cloned()
    }
    fn set(&self, key: &str, value: Option<Vec<u8>>) -> Result<(), String> {
        match value {
            Some(v) if v.len() > 1 << 20 => return Err("too large".into()),
            Some(v) => self.0.borrow_mut().insert(key.into(), v),
            None => self.0.borrow_mut().remove(key),
        };
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Who {
    Nobody,
    Key,
    User(Id),
}

struct Host {
    api: Api,
    server: Server,
    state: State,
    /// Sent once, with the next request.
    if_match: RefCell<Option<String>>,
}

impl Host {
    fn empty() -> Self {
        Self { api: Api::new("t".into()), server: Server::new(), state: State::default(), if_match: RefCell::default() }
    }

    fn new() -> Self {
        let host = Self::empty();
        let (status, answer) = host.ask("POST", "/Import", Who::Key, &document().to_string());
        assert_eq!((status, &answer["Name"]), (200, &json!("Saga")));
        host
    }

    fn ask(&self, method: &str, url: &str, who: Who, body: &str) -> (u16, Value) {
        let (path, query) = url.split_once('?').unwrap_or((url, ""));
        let user = if let Who::User(id) = who { Some(id) } else { None };
        let is_admin = matches!(who, Who::Key) || user == Some(ADMIN);
        let if_match = self.if_match.take();
        let r = Request { method, path, query, body: body.as_bytes(), user, is_admin, is_authenticated: !matches!(who, Who::Nobody), if_match: if_match.as_deref() };
        let answer = self.api.handle(&r, &self.server, &self.state);
        (answer.status, if answer.body.is_empty() { Value::Null } else { serde_json::from_slice(&answer.body).unwrap() })
    }

    fn get(&self, url: &str, user: Id) -> (u16, Value) {
        self.ask("GET", url, Who::User(user), "")
    }
}

fn routes() -> Vec<String> {
    let doc = format!("/Franchises/{}", Id(9));
    let view = format!("{doc}/Views/{}", Id(10));
    let items = format!("{view}/Sections/{}/Items", Id(11));
    vec![
        "/Franchises".into(), doc.clone(), format!("{doc}/Views"), format!("{view}/Timeline"), format!("{view}/Timeline/Outline"), format!("{view}/Timeline/Next"),
        format!("{view}/Sections?presentation=flat"), items, format!("/PageInfo/{}", Id(9)), format!("/Preferences/{}", Id(9)), "/LibraryEntries".into(),
    ]
}

#[test]
fn every_route_wants_a_signed_in_user_and_reads_nothing_before() {
    let host = Host::new();
    host.server.requests();
    for url in routes().into_iter().chain(["/Health".into(), "/nothing".into(), "/".into()]) {
        assert_eq!(host.ask("GET", &url, Who::Nobody, "").0, 401, "{url}");
    }
    for url in routes() {
        let refusal = if url.starts_with("/Preferences") { 400 } else { 403 };
        assert_eq!(host.ask("GET", &url, Who::Key, "").0, refusal, "{url}");
    }
    for (method, url) in [("GET", "/Health".to_owned()), ("POST", "/Import".into()), ("DELETE", format!("/Import/{}", Id(9)))] {
        assert_eq!(host.ask(method, &url, Who::Nobody, "").0, 401, "{url}");
        assert_eq!(host.ask(method, &url, Who::User(RESTRICTED), "").0, 403, "{url}");
    }
    assert_eq!(host.ask("PUT", &format!("/Preferences/{}", Id(9)), Who::Nobody, "{}").0, 401);
    assert_eq!(host.server.requests(), Vec::<String>::new());
    for url in routes() {
        assert_eq!(host.get(&url, ADMIN).0, 200, "{url}");
    }
}

#[test]
fn nothing_hidden_from_the_user_appears_in_any_answer() {
    let host = Host::new();
    for url in routes() {
        host.get(&url, ADMIN); // fills every shared cache
    }
    let hidden: Vec<String> = host.server.items.borrow().iter().filter(|i| i["library"] == MORE.to_string()).flat_map(|i| [i["Id"].as_str().unwrap().to_owned(), i["Name"].as_str().unwrap().to_owned()]).chain([MORE.to_string()]).collect();
    assert_eq!(hidden.len(), 11);
    let leaks = |user: Id| -> usize {
        let count = |url: &String| {
            let (status, answer) = host.get(url, user);
            assert_eq!(status, 200, "{url}");
            let text = answer.to_string();
            hidden.iter().filter(|h| text.contains(&format!("\"{h}\""))).count()
        };
        routes().iter().map(count).sum()
    };
    assert_eq!(leaks(RESTRICTED), 0);
    assert!(leaks(ADMIN) > 10); // the check itself sees them

    // Asking for the hidden part by name says it is not there or empty.
    for node in [Id(12), Id(14), Id(15)] {
        let (status, answer) = host.get(&format!("/Franchises/{}/Views/{}/Sections/{node}/Items", Id(9), Id(10)), RESTRICTED);
        assert!(status == 404 || answer["Items"] == json!([]), "{node}: {status} {answer}");
    }
}

#[test]
fn a_franchise_of_only_hidden_items_does_not_exist() {
    let host = Host::new();
    host.server.access.borrow_mut().insert(RESTRICTED, vec![Id(0xf3)]);
    for url in routes() {
        let (status, answer) = host.get(&url, RESTRICTED);
        match url.as_str() {
            "/Franchises" => assert_eq!((status, &answer["TotalRecordCount"]), (200, &json!(0))),
            "/LibraryEntries" => assert_eq!((status, &answer["Franchises"]), (200, &json!([]))),
            _ => assert_eq!(status, 404, "{url}"),
        }
    }
    // The answer for one that is not there at all is the same.
    let absent = host.get(&format!("/Franchises/{}", Id(77)), RESTRICTED);
    assert_eq!(host.get(&format!("/Franchises/{}", Id(9)), RESTRICTED), absent);
}

#[test]
fn answers_have_the_shape_of_the_csharp_api() {
    let host = Host::new();
    let ask = |url: &str| host.get(url, ADMIN).1;
    let franchise = json!({"Id": Id(9), "Name": "Saga", "InlineViewer": "all"});
    assert_eq!(ask("/Franchises?limit=200"), json!({"Items": [franchise], "TotalRecordCount": 1, "StartIndex": 0}));
    let doc = format!("/Franchises/{}", Id(9));
    assert_eq!(ask(&doc), franchise);
    assert_eq!(ask(&format!("{doc}/Views")), json!([{"Id": Id(10), "Name": "Order", "Presentation": "Flat", "IsDefault": true}]));
    assert_eq!(ask(&format!("/PageInfo/{}", Id(9))), json!({"MemberIds": [MAIN, NEXT, FILM]}));
    assert_eq!(ask(&format!("/Preferences/{}", Id(9))), json!({"Stale": false, "Rev": 0}));
    let entries = ask("/LibraryEntries");
    assert_eq!(entries["Franchises"][0], json!({"FranchiseId": Id(9), "Name": "Saga", "LibraryIds": [SHOWS, MORE], "ImageItemId": MAIN, "HideOriginals": false, "MemberIds": [], "Members": [MAIN, NEXT, FILM]}));
    let page = ask(&format!("{doc}/Views/{}/Timeline?startIndex=2&limit=1", Id(10)));
    assert_eq!((&page["TotalRecordCount"], &page["StartIndex"], &page["Items"][0]["Item"]["Name"]), (&json!(9), &json!(2), &json!("Film")));
}

#[test]
fn bad_requests_and_a_changed_library_are_told_apart() {
    let host = Host::new();
    let view = format!("/Franchises/{}/Views/{}", Id(9), Id(10));
    for bad in ["startIndex=-1", "limit=0", "limit=201", "limit=x", "order=random"] {
        let (status, answer) = host.get(&format!("{view}/Timeline?{bad}"), ADMIN);
        assert_eq!((status, &answer["Status"]), (400, &json!(400)), "{bad}");
    }
    assert_eq!(host.get("/Franchises/not-an-id", ADMIN).0, 400);
    let first = host.get(&format!("{view}/Timeline?limit=2"), ADMIN).1;
    let revision = first["Revision"].as_str().unwrap();
    let second = format!("{view}/Timeline?limit=2&startIndex=2&ifRevision={revision}");
    assert_eq!(host.get(&second, ADMIN).0, 200);
    host.api.cache.library_changed();
    assert_eq!(host.get(&second, ADMIN).0, 412);
}

#[test]
fn the_next_episode_follows_what_was_watched() {
    let host = Host::new();
    let next = format!("/Franchises/{}/Views/{}/Timeline/Next", Id(9), Id(10));
    assert_eq!(host.get(&next, ADMIN).1["Item"]["Name"], "Main 1x1");
    host.server.played.borrow_mut().extend([Id(MAIN.0 + 0x11), Id(MAIN.0 + 0x12)]);
    assert_eq!(host.get(&next, ADMIN).1["Item"]["Name"], "Film");
    let all: Vec<Id> = host.server.items.borrow().iter().map(|i| serde_json::from_value(i["Id"].clone()).unwrap()).collect();
    host.server.played.borrow_mut().extend(all);
    assert_eq!(host.get(&next, ADMIN), (204, Value::Null));
}

#[test]
fn imports_are_checked_kept_replaced_and_removed() {
    let host = Host::empty();
    assert_eq!(host.get("/Franchises", ADMIN).1["TotalRecordCount"], 0);
    let mut broken = document();
    broken["views"][0]["nodes"][0]["sourceId"] = json!(Id(99));
    let mut newer = document();
    newer["schemaVersion"] = json!(5);
    for body in ["", "{}", "[]", &broken.to_string(), &newer.to_string()] {
        assert_eq!(host.ask("POST", "/Import", Who::User(ADMIN), body).0, 400, "{body}");
    }
    assert!(host.state.0.borrow().is_empty());
    let mut doc = document();
    assert_eq!(host.ask("POST", "/Import", Who::User(ADMIN), &doc.to_string()).0, 200);
    doc["name"] = json!("Renamed");
    // What is there may have been edited since, so it is only replaced when asked.
    assert_eq!(host.ask("POST", "/Import", Who::User(ADMIN), &doc.to_string()).1["Imported"], false);
    assert_eq!(host.get("/Franchises", ADMIN).1["Items"][0]["Name"], "Saga");
    assert_eq!(host.ask("POST", "/Import?replace=true", Who::User(ADMIN), &doc.to_string()).1["Imported"], true);
    // A new instance of the plugin, after a restart, reads what was stored.
    let host = Host { api: Api::new("u".into()), ..host };
    let list = host.get("/Franchises", ADMIN).1;
    assert_eq!((&list["TotalRecordCount"], &list["Items"][0]["Name"]), (&json!(1), &json!("Renamed")));
    let import = format!("/Import/{}", Id(9));
    assert_eq!(host.ask("DELETE", &import, Who::Key, "").0, 204);
    assert_eq!(host.ask("DELETE", &import, Who::Key, "").0, 404);
    assert_eq!(host.get("/Franchises", ADMIN).1["TotalRecordCount"], 0);
}

#[test]
fn health_names_lost_items_and_a_refused_key_and_users_get_no_details() {
    let host = Host::new();
    host.server.items.borrow_mut().retain(|i| i["Id"] != FILM.to_string());
    let health = host.ask("GET", "/Health", Who::Key, "").1;
    assert_eq!((&health["Status"], health["Franchises"][0]["Unresolved"].as_array().unwrap().len()), (&json!("Ok"), 1));
    host.api.cache.library_changed();
    host.server.status.set(401);
    let health = host.ask("GET", "/Health", Who::Key, "").1;
    assert_eq!((&health["Status"], &health["Detail"]), (&json!("Failed"), &json!("The server refused the plugin's API key.")));
    let (status, answer) = host.get("/Franchises", RESTRICTED);
    assert_eq!(status, 502);
    assert!(!answer.to_string().contains("key"));
}

/// Saga with a collection both users can open, unless `access` says otherwise, and the given settings.
fn with_settings(settings: Value) -> Host {
    let host = Host::empty();
    host.server.items.borrow_mut().push(json!({"Id": BOX, "Type": "BoxSet", "Name": "Saga", "Path": "/boxes/Saga", "Overview": "Of the collection", "library": BOXES}));
    host.server.access.borrow_mut().values_mut().for_each(|a| a.push(BOXES));
    let mut doc = document();
    doc["collectionId"] = json!(BOX);
    assert_eq!(host.ask("POST", "/Import", Who::Key, &doc.to_string()).0, 200);
    assert_eq!(host.ask("POST", "/Settings", Who::Key, &settings.to_string()).0, 200);
    host
}

#[test]
fn originals_are_hidden_when_set_and_only_what_the_user_sees_is_named() {
    let host = with_settings(json!({"hideOriginals": ["00000000-0000-0000-0000-000000000009"], "sortNames": {"00000000-0000-0000-0000-000000000009": "Aaa"}, "somethingNew": {"a": 1}}));
    let entry = |user| host.get("/LibraryEntries", user).1["Franchises"][0].clone();
    assert_eq!((&entry(ADMIN)["HideOriginals"], &entry(ADMIN)["MemberIds"], &entry(ADMIN)["SortName"]), (&json!(true), &json!([MAIN, NEXT, FILM]), &json!("Aaa")));
    assert_eq!((&entry(RESTRICTED)["HideOriginals"], &entry(RESTRICTED)["MemberIds"]), (&json!(true), &json!([MAIN])));
    let health = host.ask("GET", "/Health", Who::Key, "").1;
    assert_eq!((&health["Franchises"][0]["HideOriginals"], &health["Franchises"][0]["Collection"]), (&json!(true), &json!("Found")));
    // Without the collection there is nothing to open instead, so nothing is hidden.
    host.server.access.borrow_mut().insert(RESTRICTED, vec![SHOWS]);
    assert_eq!((&entry(RESTRICTED)["HideOriginals"], &entry(RESTRICTED)["MemberIds"]), (&json!(false), &json!([])));
}

#[test]
fn originals_stay_unless_set_and_a_broken_settings_file_is_refused() {
    let host = with_settings(json!({"hideOriginals": null}));
    let entry = host.get("/LibraryEntries", ADMIN).1["Franchises"][0].clone();
    assert_eq!((&entry["HideOriginals"], &entry["MemberIds"], &entry["CollectionId"]), (&json!(false), &json!([]), &json!(BOX)));
    for body in ["", "[1", r#"{"hideOriginals": 5}"#] {
        assert_eq!(host.ask("POST", "/Settings", Who::Key, body).0, 400);
    }
    assert_eq!(host.ask("POST", "/Settings", Who::User(RESTRICTED), "{}").0, 403);
    assert_eq!(host.ask("POST", "/Settings", Who::Nobody, "{}").0, 401);
}

#[test]
fn cards_go_where_the_administrator_put_them() {
    let id = "00000000-0000-0000-0000-000000000009";
    let libraries = |settings: Value, user| host_libraries(&with_settings(settings), user);
    fn host_libraries(host: &Host, user: Id) -> Value {
        host.get("/LibraryEntries", user).1["Franchises"].as_array().unwrap().first().map_or(Value::Null, |f| f["LibraryIds"].clone())
    }
    assert_eq!(libraries(json!({"notInLibrary": [id]}), ADMIN), Value::Null);
    let only_more = json!({"displayLibraries": {id: [{"id": MORE}]}});
    assert_eq!(libraries(only_more.clone(), ADMIN), json!([MORE]));
    assert_eq!(libraries(only_more, RESTRICTED), Value::Null); // cannot open it: no card, and nothing hidden
    assert_eq!(libraries(json!({"displayLibraries": {id: [{"id": Id(5), "name": "Old", "locations": ["/shows"]}]}}), ADMIN), json!([SHOWS])); // renamed
    assert_eq!(libraries(json!({"displayLibraries": {id: [{"id": Id(5), "locations": ["/gone"]}]}}), ADMIN), json!([SHOWS, MORE])); // deleted
}

#[test]
fn an_own_description_comes_before_the_collections() {
    let page = |settings| with_settings(settings).get(&format!("/PageInfo/{}", Id(9)), ADMIN).1["Description"].clone();
    assert_eq!(page(json!({})), "Of the collection");
    assert_eq!(page(json!({"descriptions": {"00000000-0000-0000-0000-000000000009": "Own"}})), "Own");
}

#[test]
fn a_film_in_a_collection_is_still_found_when_its_id_is_lost() {
    let host = with_settings(json!({}));
    let mut doc = document();
    doc["collectionId"] = json!(BOX);
    doc["sources"][2]["ref"]["lastItemId"] = json!(Id(0xdead));
    assert_eq!(host.ask("POST", "/Import?replace=true", Who::Key, &doc.to_string()).0, 200);
    assert_eq!(host.ask("GET", "/Health", Who::Key, "").1["Franchises"][0]["Unresolved"], json!([]));
}
