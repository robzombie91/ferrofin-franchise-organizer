//! Administration: editing, the collection that follows, settings, artwork, templates and backup.
mod common;
use common::*;
use franchise_core::Id;
use franchise_rest::api::{Api, Request, Response, Store};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

#[derive(Default)]
struct State(RefCell<HashMap<String, Vec<u8>>>, Cell<bool>);

impl Store for State {
    fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.0.borrow().get(key).cloned()
    }
    fn set(&self, key: &str, value: Option<Vec<u8>>) -> Result<(), String> {
        if self.1.get() && value.is_some() {
            return Err("over 8 MiB".into());
        }
        match value {
            Some(v) => self.0.borrow_mut().insert(key.into(), v),
            None => self.0.borrow_mut().remove(key),
        };
        Ok(())
    }
}

struct Host {
    api: Api,
    server: Server,
    state: State,
}

const DOC: Id = Id(9);
const VIEW: Id = Id(10);

impl Host {
    /// With Saga imported, everyone allowed into the collections, and its collection made.
    fn new() -> Self {
        let host = Self { api: Api::new("t".into()), server: Server::new(), state: State::default() };
        host.server.access.borrow_mut().values_mut().for_each(|a| a.push(BOXES));
        assert_eq!(host.ask("POST", "/Import", &document(), None).0, 200);
        assert_eq!(host.ask("POST", "/Admin/Reconciliation", &Value::Null, None).1["Report"]["Franchises"][0]["Status"], "InSync");
        host
    }

    fn raw(&self, method: &str, url: &str, body: &[u8], if_match: Option<&str>, user: Id) -> Response {
        let (path, query) = url.split_once('?').unwrap_or((url, ""));
        let r = Request { method, path, query, body, if_match, user: Some(user), is_admin: user == ADMIN, is_authenticated: true };
        self.api.handle(&r, &self.server, &self.state)
    }

    fn ask(&self, method: &str, url: &str, body: &Value, if_match: Option<&str>) -> (u16, Value) {
        self.ask_as(ADMIN, method, url, body, if_match)
    }

    fn ask_as(&self, user: Id, method: &str, url: &str, body: &Value, if_match: Option<&str>) -> (u16, Value) {
        let body = if body.is_null() { vec![] } else { body.to_string().into_bytes() };
        let r = self.raw(method, url, &body, if_match, user);
        (r.status, serde_json::from_slice(&r.body).unwrap_or_default())
    }

    fn get(&self, url: &str) -> Value {
        let (status, answer) = self.ask("GET", url, &Value::Null, None);
        assert_eq!(status, 200, "{url}: {answer}");
        answer
    }

    fn etag(&self) -> String {
        self.get(&format!("/Admin/Franchises/{DOC}"))["ETag"].as_str().unwrap().into()
    }

    /// An edit on the present version, which has to work.
    fn edit(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, answer) = self.ask(method, &format!("/Admin/Franchises/{DOC}{path}"), &body, Some(&self.etag()));
        assert!(status < 300, "{method} {path}: {status} {answer}");
        answer
    }

    fn collection(&self) -> Id {
        serde_json::from_value(self.get(&format!("/Admin/Franchises/{DOC}"))["CollectionId"].clone()).unwrap()
    }

    fn names(&self, user: Id) -> Vec<String> {
        let page = self.ask_as(user, "GET", &format!("/Franchises/{DOC}/Views/{VIEW}/Timeline"), &Value::Null, None).1;
        page["Items"].as_array().unwrap().iter().map(|e| e["Item"]["Name"].as_str().unwrap().to_owned()).collect()
    }
}

#[test]
fn a_collection_is_made_marked_and_filled_and_follows_every_edit() {
    let host = Host::new();
    let c = host.collection();
    let item = host.server.item(c);
    assert_eq!((&item["Name"], &item["ProviderIds"]["FranchiseOrganizer"], &item["LockData"], &item["Overview"]), (&json!("Saga"), &json!(DOC), &json!(true), &json!("kept")));
    assert_eq!(host.server.members(c), [MAIN, NEXT, FILM]);
    // Nothing to do: nothing is written.
    host.server.requests();
    host.ask("POST", "/Admin/Reconciliation", &Value::Null, None);
    assert!(host.server.requests().iter().all(|r| r.starts_with('/')), "a quiet run writes nothing");

    let answer = host.edit("DELETE", &format!("/Views/{VIEW}/Nodes/{}", Id(12)), Value::Null);
    assert_eq!((&answer["Projection"]["Status"], answer["Franchise"]["Sources"].as_array().unwrap().len()), (&json!("InSync"), 4));
    assert_eq!(host.server.members(c), [MAIN, NEXT]);
    let sources: Vec<Value> = answer["Franchise"]["Sources"].as_array().unwrap().iter().map(|s| json!({"SourceId": s["SourceId"]})).collect();
    host.edit("PUT", "", json!({"Name": "New name", "Sources": sources}));
    assert_eq!(host.server.item(c)["Name"], "New name");
    assert!(!host.names(ADMIN).contains(&"Film".into()));
}

#[test]
fn a_missing_title_never_empties_the_collection_and_a_foreign_one_is_never_touched() {
    let host = Host::new();
    let c = host.collection();
    host.server.items.borrow_mut().retain(|i| i["Id"] != FILM.to_string());
    host.server.members.borrow_mut().get_mut(&c).unwrap().push(Id(0x777));
    let log = host.api.library_changed(&host.server, &host.state);
    assert!(log.iter().any(|l| l.contains("Missing")), "{log:?}");
    assert_eq!(host.server.members(c).len(), 4);
    let report = &host.get("/Admin/Reconciliation")["Report"]["Franchises"][0];
    assert_eq!((&report["Status"], &report["Unresolved"][0]["Reason"]), (&json!("Partial"), &json!("Missing")));

    // Someone else's collection under the recorded id.
    host.server.items.borrow_mut().iter_mut().find(|i| i["Id"] == c.to_string()).unwrap()["ProviderIds"] = json!({});
    host.server.requests();
    assert_eq!(host.edit("POST", "/Sync", Value::Null)["Projection"]["Status"], "Conflict");
    assert!(host.server.requests().iter().all(|r| r.starts_with('/')));
    let (status, _) = host.ask("DELETE", &format!("/Admin/Franchises/{DOC}?deleteCollection=true"), &Value::Null, Some(&host.etag()));
    assert_eq!(status, 409);
    assert!(!host.server.item(c).is_null());
}

#[test]
fn an_interrupted_creation_is_taken_up_again() {
    let host = Host::new();
    let c = host.collection();
    host.server.items.borrow_mut().iter_mut().find(|i| i["Id"] == c.to_string()).unwrap()["ProviderIds"] = json!({});
    // As if it had stopped before the collection was recorded.
    host.ask("POST", "/Import?replace=true", &document(), None);
    assert_eq!(host.edit("POST", "/Sync", Value::Null)["Projection"]["Status"], "InSync");
    assert_eq!(host.collection(), c);
}

#[test]
fn an_edit_needs_the_version_it_was_made_on() {
    let host = Host::new();
    let url = format!("/Admin/Franchises/{DOC}/Views/{VIEW}");
    let old = host.etag();
    assert_eq!(host.ask("PUT", &url, &json!({"Name": "A"}), None).0, 428);
    assert_eq!(host.ask("PUT", &url, &json!({"Name": "A"}), Some(&old)).0, 200);
    let (status, answer) = host.ask("PUT", &url, &json!({"Name": "B"}), Some(&old));
    assert_eq!((status, &answer["Detail"]), (412, &json!("The franchise changed since it was read.")));
    assert_eq!(host.get(&format!("/Franchises/{DOC}/Views"))[0]["Name"], "A");
}

#[test]
fn a_draft_is_previewed_without_being_saved_and_saved_as_a_whole() {
    let host = Host::new();
    let etag = host.etag();
    let base = format!("/Admin/Franchises/{DOC}/Draft");
    let remove = json!({"Op": "removeNode", "ViewId": VIEW, "NodeId": Id(12)});
    let (_, preview) = host.ask("POST", &format!("{base}/Preview"), &json!({"Operations": [remove], "BaseETag": etag, "Limit": 100}), None);
    assert_eq!((&preview["Valid"], &preview["Stale"], &preview["Timeline"]["TotalRecordCount"]), (&json!(true), &json!(false), &json!(8)));
    assert_eq!((host.etag(), host.names(ADMIN).len()), (etag.clone(), 9));
    let bad = json!({"Op": "removeNode", "ViewId": VIEW, "NodeId": Id(0xbad)});
    let (_, preview) = host.ask("POST", &format!("{base}/Preview"), &json!({"Operations": [remove, bad]}), None);
    assert_eq!((&preview["Valid"], &preview["Problems"][0]["Message"]), (&json!(false), &json!("Change 2 (removeNode) cannot be applied: Node not found.")));
    assert_eq!(host.ask("POST", &base, &json!({"Operations": [remove, bad]}), Some(&etag)).0, 400);
    assert_eq!(host.etag(), etag, "nothing of it was saved");
    assert_eq!(host.ask("POST", &base, &json!({"Operations": [remove]}), Some(&etag)).0, 200);
    assert_eq!(host.names(ADMIN).len(), 8);
}

#[test]
fn dates_are_reported_with_file_names() {
    let host = Host::new();
    let (status, r) = host.ask("POST", &format!("/Admin/Franchises/{DOC}/Dates"), &json!({"Search": "main 1x2"}), None);
    assert_eq!((status, &r["Report"]["Total"], &r["Report"]["Rows"][0]["FileName"], &r["Report"]["Rows"][0]["Original"]), (200, &json!(1), &json!("1x2"), &json!("2001-01-01")));
}

#[test]
fn a_new_franchise_starts_with_the_defaults_and_goes_with_all_its_traces() {
    let host = Host::new();
    let (status, s) = host.ask("PUT", "/Admin/Settings/Defaults", &json!({"ShowInLibrary": true, "HideOriginals": true, "DisplayLibraryIds": [MORE], "HiddenModes": ["flat"], "DefaultMode": "manual", "InlineViewer": "all"}), None);
    assert_eq!((status, &s["CustomDefaults"], &s["Defaults"]["DisplayLibraryIds"]), (200, &json!(true), &json!([MORE])));
    let (status, made) = host.ask("POST", "/Admin/Franchises", &json!({"Name": "Second", "SeriesIds": [NEXT]}), None);
    assert_eq!((status, &made["Projection"]["Status"]), (201, &json!("InSync")));
    let id = made["Franchise"]["Id"].as_str().unwrap();
    let entry = host.get("/LibraryEntries")["Franchises"].as_array().unwrap().iter().find(|f| f["FranchiseId"] == id).cloned().unwrap();
    assert_eq!((&entry["HideOriginals"], &entry["LibraryIds"], &entry["MemberIds"]), (&json!(true), &json!([MORE]), &json!([NEXT])));
    assert_eq!(host.get(&format!("/Franchises/{id}"))["DefaultMode"], "manual");
    host.ask("PUT", &format!("/Preferences/{id}"), &json!({"Mode": "manual", "IfRev": 0}), None);

    let c = made["Franchise"]["CollectionId"].as_str().unwrap().parse().unwrap();
    let url = format!("/Admin/Franchises/{id}");
    let etag = host.get(&url)["ETag"].as_str().unwrap().to_owned();
    assert_eq!(host.ask("DELETE", &format!("{url}?deleteCollection=true"), &Value::Null, Some(&etag)).0, 204);
    assert!(host.server.item(c).is_null());
    let left: Vec<String> = host.state.0.borrow().iter().filter(|(k, v)| k.contains(id) || String::from_utf8_lossy(v).replace('-', "").contains(id)).map(|(k, _)| k.clone()).collect();
    assert!(left.iter().all(|k| k == "collection-images" || k == "status"), "{left:?}");
}

#[test]
fn preferences_are_each_users_own_and_never_overwrite_newer_ones() {
    let host = Host::new();
    let url = format!("/Preferences/{DOC}");
    let (_, saved) = host.ask("PUT", &url, &json!({"ViewId": VIEW, "Mode": "manual", "IfRev": 0, "Layouts": {"inline.manual": "grid"}}), None);
    assert_eq!((&saved["Rev"], &saved["ViewId"], &saved["Layouts"]["inline.manual"]), (&json!(1), &json!(VIEW), &json!("grid")));
    assert_eq!(host.ask_as(RESTRICTED, "GET", &url, &Value::Null, None).1, json!({"Stale": false, "Rev": 0}));
    let (status, now) = host.ask("PUT", &url, &json!({"Mode": "flat", "IfRev": 0}), None);
    assert_eq!((status, &now["Mode"]), (409, &json!("manual")));
    assert_eq!(host.ask("PUT", &url, &json!({"Mode": "flat"}), None).0, 428);
    assert_eq!(host.ask("PUT", &url, &json!({"Mode": "sideways", "IfRev": 1}), None).0, 400);
    assert_eq!(host.ask("PUT", &url, &json!({"ViewId": Id(0xbad), "IfRev": 1}), None).0, 400);
    assert_eq!(host.ask("DELETE", &format!("{url}?ifRev=1"), &Value::Null, None).1, json!({"Stale": false, "Rev": 2}));
}

// The smallest valid PNG of a size: header, one data chunk, end. Its pixels are not checked.
fn png(side: u32, seed: u8) -> Vec<u8> {
    fn chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
        let body = [kind, data].concat();
        let crc = !body.iter().fold(!0u32, |c, b| (0..8).fold(c ^ u32::from(*b), |c, _| if c & 1 != 0 { 0xedb8_8320 ^ c >> 1 } else { c >> 1 }));
        [&(data.len() as u32).to_be_bytes()[..], &body, &crc.to_be_bytes()].concat()
    }
    let header = [&side.to_be_bytes()[..], &side.to_be_bytes(), &[8, 2, 0, 0, 0]].concat();
    [b"\x89PNG\r\n\x1a\n".to_vec(), chunk(b"IHDR", &header), chunk(b"IDAT", &[seed]), chunk(b"IEND", &[])].concat()
}

#[test]
fn uploaded_artwork_is_shown_to_those_who_see_the_franchise_and_goes_when_replaced() {
    let host = Host::new();
    let base = format!("/Admin/Franchises/{DOC}");
    let stage = |data: &[u8]| host.raw("POST", &format!("{base}/Artwork/Staging"), data, None, ADMIN);
    assert_eq!(stage(b"<svg/>").status, 400);
    assert_eq!(stage(&png(50, 0)).status, 400);
    let token = |data: &[u8]| serde_json::from_slice::<Value>(&stage(data).body).unwrap()["Token"].clone();
    let save = |body: Value| host.ask("PUT", &format!("{base}/Presentation"), &body, None);
    let first = png(200, 1);
    let (status, p) = save(json!({"PosterMode": "custom", "PosterUpload": token(&first)}));
    assert_eq!((status, &p["PosterMode"], &p["PosterCustom"]["Width"], &p["PosterCustom"]["Available"]), (200, &json!("custom"), &json!(200), &json!(true)));
    let version = p["PosterCustom"]["Version"].clone();
    assert_eq!(host.get(&format!("/PageInfo/{DOC}"))["CustomPoster"], version);
    assert_eq!(host.get("/LibraryEntries")["Franchises"][0]["CustomPoster"], version);
    let picture = |user| host.raw("GET", &format!("/Artwork/{DOC}/Poster"), &[], None, user);
    assert_eq!((picture(RESTRICTED).status, picture(RESTRICTED).kind.as_str(), picture(RESTRICTED).body), (200, "image/png", first));
    // The collection got it as well.
    assert!(host.server.item(host.collection())["ImageTags"]["Primary"].is_string());
    host.server.access.borrow_mut().insert(RESTRICTED, vec![Id(0xf3)]);
    assert_eq!(picture(RESTRICTED).status, 404);

    let images = || host.state.0.borrow().keys().filter(|k| k.starts_with("artwork:")).count();
    assert_eq!(save(json!({"PosterMode": "custom", "PosterUpload": token(&png(300, 2))})).0, 200);
    assert_eq!(images(), 1);
    // A save that is refused keeps the old image and leaves nothing of the new one.
    assert_eq!(save(json!({"PosterMode": "custom", "PosterUpload": token(&png(400, 3)), "InlineViewer": "x"})).0, 400);
    assert_eq!((images(), host.get(&format!("{base}/Presentation"))["PosterCustom"]["Width"].clone()), (1, json!(300)));
    assert_eq!(save(json!({"PosterMode": "auto"})).1["PosterMode"], "auto");
    assert_eq!(images(), 0);
}

#[test]
fn a_template_replaces_and_is_undone() {
    let host = Host::new();
    let t = host.get(&format!("/Admin/Templates/Export/{DOC}"))["Template"].clone();
    assert_eq!((&t["Name"], &t["Titles"][0]["Ids"]), (&json!("Saga"), &json!({"Tvdb": "1"})));
    // The page saves the file in the members' own case, and sends it back like that.
    let file = franchise_core::json::camel(t);
    let (_, preview) = host.ask("POST", "/Admin/Templates/Preview", &json!({"Template": file, "Mode": "Replace", "FranchiseId": DOC}), None);
    assert_eq!((&preview["Titles"][0]["Status"], &preview["Target"]["Name"]), (&json!("Found"), &json!("Saga")));
    let apply = |extra: &str| host.ask("POST", "/Admin/Templates/Apply", &json!({"Template": file, "Mode": "Replace", "FranchiseId": DOC, "Confirm": extra, "Choices": [{"Key": "movie", "Use": "Omit"}, {"Key": "episode", "Use": "Omit"}, {"Key": "episode-2", "Use": "Omit"}]}), Some(&host.etag()));
    assert_eq!(apply("wrong").0, 400);
    let before = host.names(ADMIN);
    let (status, done) = apply("Saga");
    assert_eq!(status, 200, "{done}");
    let views = host.get(&format!("/Admin/Franchises/{DOC}"))["Views"].clone();
    assert_eq!(views[0]["Id"], json!(VIEW), "users who chose the order stay on it");
    assert_eq!(host.names(ADMIN).len(), before.len() - 3);
    let undo = json!({"FranchiseId": DOC, "Before": done["Before"], "Applied": done["Applied"]});
    assert_eq!(host.ask("POST", "/Admin/Templates/Undo", &undo, None).0, 200);
    assert_eq!(host.names(ADMIN), before);
    assert_eq!(host.ask("POST", "/Admin/Templates/Undo", &undo, None).0, 412);
}

#[test]
fn an_export_restores_everything_on_another_server() {
    let host = Host::new();
    let token = host.raw("POST", &format!("/Admin/Franchises/{DOC}/Artwork/Staging"), &png(200, 1), None, ADMIN);
    let token = serde_json::from_slice::<Value>(&token.body).unwrap()["Token"].clone();
    host.ask("PUT", &format!("/Admin/Franchises/{DOC}/Presentation"), &json!({"PosterMode": "custom", "PosterUpload": token}), None);
    let file = host.get("/Admin/Export");
    assert_eq!(file["franchises"][0]["id"], "00000000-0000-0000-0000-000000000009", "as the Jellyfin plugin reads it");
    let other = Host { api: Api::new("o".into()), server: Server::new(), state: State::default() };
    other.server.access.borrow_mut().values_mut().for_each(|a| a.push(BOXES));
    // In two parts, as the page sends a large one.
    let mut images = file.clone();
    images["franchises"] = json!([]);
    let mut franchises = file.clone();
    franchises.as_object_mut().unwrap().remove("customArtwork");
    assert_eq!(other.ask("POST", "/Admin/Import", &franchises, None).1["Restored"], json!([DOC]));
    assert_eq!(other.ask("POST", "/Admin/Import", &images, None).1["ArtworkRestored"], 1);
    assert_eq!(other.names(ADMIN), host.names(ADMIN));
    assert_eq!(other.ask("POST", "/Admin/Import", &file, None).1, json!({"Restored": [], "Skipped": [DOC], "ArtworkRestored": 0, "ArtworkSkipped": 1}));
}

#[test]
fn cleanup_removes_only_the_plugins_collections_until_resumed() {
    let host = Host::new();
    let c = host.collection();
    host.server.items.borrow_mut().push(json!({"Id": BOX, "Type": "BoxSet", "Name": "Mine", "Path": "/data/collections/Mine [boxset]", "ProviderIds": {}, "library": BOXES}));
    assert_eq!(host.ask("POST", "/Admin/Cleanup", &json!({}), None).0, 400);
    assert_eq!(host.ask("POST", "/Admin/Cleanup", &json!({"Confirm": true}), None).1[0]["Outcome"], "Removed");
    assert!(host.server.item(c).is_null() && !host.server.item(BOX).is_null());
    assert_eq!(host.edit("POST", "/Sync", Value::Null)["Projection"]["Status"], "Suspended");
    assert_eq!(host.ask("POST", "/Admin/Resume", &Value::Null, None).1["Report"]["Franchises"][0]["Status"], "InSync");
}

#[test]
fn a_full_store_is_said_and_loses_nothing() {
    let host = Host::new();
    let etag = host.etag();
    host.state.1.set(true);
    let (status, answer) = host.ask("PUT", &format!("/Admin/Franchises/{DOC}/Views/{VIEW}"), &json!({"Name": "A"}), Some(&etag));
    assert_eq!(status, 409);
    assert!(answer["Detail"].as_str().unwrap().contains("FERROFIN_WASM_STATE_LIMIT_MB"), "{answer}");
    host.state.1.set(false);
    assert_eq!(host.etag(), etag);
}

#[test]
fn shared_templates_are_checked_before_they_are_offered() {
    let host = Host::new();
    let list = || host.ask("GET", "/Admin/Templates/Community?refresh=true", &Value::Null, None);
    assert_eq!(list().0, 502);
    let base = "https://raw.githubusercontent.com/robzombie91/jellyfin-franchise-organizer/templates/";
    let file = franchise_core::json::camel(host.get(&format!("/Admin/Templates/Export/{DOC}"))["Template"].clone()).to_string();
    let entry = |slug: &str, sha: &str| json!({"slug": slug, "name": "Saga", "titles": 3, "orders": 1, "sha256": sha, "issue": 5, "votesUp": 2});
    let publish = |entry: Value| host.server.files.borrow_mut().insert(format!("{base}index.json"), json!({"format": "franchise-organizer-template-index", "indexVersion": 1, "generatedAt": "2026-01-01T00:00:00Z", "templates": [entry]}).to_string().into_bytes());
    host.server.files.borrow_mut().insert(format!("{base}templates/saga.json"), file.clone().into_bytes());
    publish(entry("../saga", "x"));
    assert_eq!(list().0, 502);
    publish(entry("saga", &franchise_core::text::sha256(file.as_bytes())));
    assert_eq!(list().1["Templates"][0]["Template"]["Name"], "Saga");
    assert_eq!(host.get("/Admin/Templates/Community/saga")["name"], "Saga");
    publish(entry("saga", &"0".repeat(64)));
    list();
    assert_eq!(host.ask("GET", "/Admin/Templates/Community/saga", &Value::Null, None).0, 409);
}

#[test]
fn all_of_it_is_for_administrators() {
    let host = Host::new();
    let urls = ["/Admin/Franchises", "/Admin/Franchises/Summaries", "/Admin/Settings", "/Admin/Export", "/Admin/Reconciliation", "/Admin/nothing", "/Admin"];
    host.server.requests();
    for url in urls {
        for method in ["GET", "POST", "PUT", "DELETE"] {
            assert_eq!(host.ask_as(RESTRICTED, method, url, &Value::Null, None).0, 403, "{method} {url}");
        }
    }
    assert!(host.server.requests().is_empty());
}

#[test]
fn artwork_the_jellyfin_plugin_put_on_a_collection_is_taken_over_and_foreign_artwork_left_alone() {
    let host = Host::new();
    let c = host.collection();
    let set = |id: Id, key: &str, value: Value| host.server.items.borrow_mut().iter_mut().find(|i| i["Id"] == id.to_string()).unwrap()[key] = value;
    let tag = || host.server.item(c)["ImageTags"]["Primary"].clone();
    let sync = || host.edit("POST", "/Sync", Value::Null);
    set(c, "ImageTags", json!({"Primary": "old"}));
    set(c, "images", json!([{"ImageType": "Primary", "Path": "/data/collections/x/fo-poster-0123.jpg"}]));
    set(MAIN, "ImageTags", json!({"Primary": "m1"}));
    sync();
    assert_eq!(tag(), "old", "nothing is replaced only because this plugin is new");
    set(MAIN, "ImageTags", json!({"Primary": "m2"}));
    sync();
    let ours = tag();
    assert_ne!(ours, "old", "but it follows the member from then on");
    sync();
    assert_eq!(tag(), ours);

    set(c, "ImageTags", json!({"Primary": "mine"}));
    set(c, "images", json!([{"ImageType": "Primary", "Path": "/data/collections/x/folder.jpg"}]));
    set(MAIN, "ImageTags", json!({"Primary": "m3"}));
    sync();
    assert_eq!(tag(), "mine");
}
