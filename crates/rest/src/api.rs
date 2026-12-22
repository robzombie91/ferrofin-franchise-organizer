//! The plugin's routes, with the paths and JSON of the C# API. No WASM: the host's services are the traits [`Fetch`] and
//! [`Store`], so sign-in and access are tested by plain `cargo test`.
//!
//! The server lets anyone reach these routes. Every one checks who is asking before anything is read, and answers for that
//! user only; the id comes from the server's own authentication, never from the request.

use crate::settings::Settings;
use crate::{Cache, Fetch, Lookup, UserLibrary};
use franchise_core::browse::{check_paging, visible_members, visible_sources, Browser, Item, Library};
use franchise_core::model::Franchise;
use franchise_core::timeline::Order;
use franchise_core::validate::validate;
use franchise_core::{Error, ErrorKind, Id, Result};
use serde::Serialize;
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

/// The plugin's own key/value state.
pub trait Store {
    fn get(&self, key: &str) -> Option<Vec<u8>>;
    fn set(&self, key: &str, value: Option<Vec<u8>>) -> std::result::Result<(), String>;
}

pub struct Request<'a> {
    pub method: &'a str,
    /// Relative to the plugin's own URL space, with the leading slash.
    pub path: &'a str,
    pub query: &'a str,
    pub body: &'a [u8],
    /// The signed-in user. An API key has none.
    pub user: Option<Id>,
    pub is_admin: bool,
    pub is_authenticated: bool,
}

#[derive(Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    /// JSON, or nothing.
    pub body: Vec<u8>,
    /// For the server's log, when the caller is not told everything.
    pub log: Option<String>,
}

impl Response {
    fn ok(value: &impl Serialize) -> Self {
        Self { status: 200, body: serde_json::to_vec(value).unwrap_or_default(), log: None }
    }

    fn refused(status: u16, detail: &str) -> Self {
        Self { status, body: json!({"Status": status, "Detail": detail}).to_string().into_bytes(), log: None }
    }

    fn error(e: &Error) -> Self {
        if e.kind != ErrorKind::Unavailable {
            return Self::refused(e.status(), &e.message);
        }
        let told = "The library could not be read. The server's log says why.";
        Self { log: Some(e.message.clone()), ..Self::refused(e.status(), told) }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Summary<'a> {
    id: Id,
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    collection_id: Option<Id>,
    /// Only Viewing Order is ported; the page hides the other modes itself when told so.
    hidden_modes: [&'static str; 3],
    default_mode: &'static str,
    inline_viewer: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct PageInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    poster_item_id: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    backdrop_item_id: Option<Id>,
    member_ids: Vec<Id>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct LibraryEntry<'a> {
    franchise_id: Id,
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    collection_id: Option<Id>,
    library_ids: Vec<Id>,
    image_item_id: Id,
    hide_originals: bool,
    /// What the card replaces in listings: only filled when the originals are hidden.
    member_ids: Vec<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sort_name: Option<&'a str>,
    members: Vec<Id>,
}

const INDEX: &str = "franchises";
const SETTINGS: &str = "settings";

fn key(id: Id) -> String {
    format!("franchise:{id}")
}

type Documents = Rc<Vec<Rc<Franchise>>>;

pub struct Api {
    pub cache: Cache,
    documents: RefCell<Option<Documents>>,
    settings: RefCell<Option<Rc<Settings>>>,
}

struct Query<'a>(&'a str);

impl Query<'_> {
    fn text(&self, name: &str) -> Option<String> {
        self.0.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| decode(v))
    }

    fn number(&self, name: &str) -> Result<Option<i64>> {
        let invalid = |_| Error::new(ErrorKind::Invalid, format!("{name} must be a number."));
        self.text(name).filter(|v| !v.is_empty()).map(|v| v.parse::<i32>().map(i64::from).map_err(invalid)).transpose()
    }

    fn page(&self) -> Result<(usize, usize)> {
        check_paging(self.number("startIndex")?.unwrap_or(0), self.number("limit")?.unwrap_or(50))
    }

    /// One of two words, in any letter case. `None` if absent.
    fn choice(&self, name: &str, yes: &str, no: &str) -> Result<Option<bool>> {
        match self.text(name) {
            None => Ok(None),
            Some(v) if v.eq_ignore_ascii_case(yes) => Ok(Some(true)),
            Some(v) if v.eq_ignore_ascii_case(no) => Ok(Some(false)),
            _ => Err(Error::new(ErrorKind::Invalid, format!("{name} must be {no} or {yes}."))),
        }
    }

    fn order(&self) -> Result<Option<Order>> {
        Ok(self.choice("order", "chronological", "manual")?.map(|c| if c { Order::Chronological } else { Order::Manual }))
    }
}

fn decode(value: &str) -> String {
    let mut out = Vec::with_capacity(value.len());
    let mut rest = value.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        let hex = |n: usize| tail.get(n).and_then(|c| (*c as char).to_digit(16));
        rest = tail;
        match (b, hex(0), hex(1)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                rest = &tail[2..];
            }
            (b'+', ..) => out.push(b' '),
            _ => out.push(b),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn id(text: &str) -> Result<Id> {
    text.parse().map_err(|()| Error::new(ErrorKind::Invalid, "That is not an ID."))
}

impl Api {
    pub fn new(instance: String) -> Self {
        Self { cache: Cache::new(instance), documents: RefCell::default(), settings: RefCell::default() }
    }

    pub fn handle(&self, r: &Request, fetch: &dyn Fetch, store: &dyn Store) -> Response {
        if !r.is_authenticated {
            return Response::refused(401, "Sign in first.");
        }
        let segments: Vec<&str> = r.path.trim_matches('/').split('/').collect();
        let result = match (r.method, segments[..].first().copied()) {
            (_, Some("Health" | "Import" | "Settings")) if !r.is_admin => return Response::refused(403, "Only an administrator can do this."),
            ("GET", Some("Health")) if segments.len() == 1 => self.health(fetch, store),
            ("POST", Some("Import")) if segments.len() == 1 => self.import(r.body, store),
            ("POST", Some("Settings")) if segments.len() == 1 => self.import_settings(r.body, store),
            ("DELETE", Some("Import")) if segments.len() == 2 => self.remove(segments[1], store),
            ("GET", _) => match r.user {
                Some(user) => self.read(&segments, &Query(r.query), user, fetch, store),
                None => return Response::refused(403, "An API key has no user, so there is nothing to show."),
            },
            _ => return Response::refused(405, "This is a read-only port."),
        };
        result.unwrap_or_else(|e| Response::error(&e))
    }

    fn read(&self, segments: &[&str], q: &Query, user: Id, fetch: &dyn Fetch, store: &dyn Store) -> Result<Response> {
        let known = matches!(segments, ["Franchises"] | ["Franchises", _] | ["LibraryEntries"] | ["PageInfo" | "Preferences", _] | ["Franchises", _, "Views", ..]);
        if !known {
            return Err(Error::not_found());
        }
        // Checked before anything is read, as in C#.
        let paged = matches!(segments, ["Franchises"] | ["Franchises", _, "Views", _, "Timeline" | "Sections"] | ["Franchises", _, "Views", _, "Sections", _, "Items"]);
        let (start, limit) = if paged { q.page()? } else { (0, 0) };
        let library = UserLibrary::new(&self.cache, fetch, user)?;
        let documents = self.documents(store)?;
        let find = |text: &str| -> Result<Rc<Franchise>> {
            let id = id(text)?;
            let doc = documents.iter().find(|d| d.id == id).cloned().ok_or_else(Error::not_found)?;
            library.prefetch(&doc)?;
            Ok(doc)
        };
        let shown = |doc: &Franchise| -> Result<bool> {
            library.prefetch(doc)?;
            Ok(!visible_sources(&library, doc)?.is_empty())
        };
        match segments {
            ["Franchises"] => {
                let mut visible = Vec::new();
                for doc in documents.iter() {
                    if shown(doc)? {
                        visible.push(doc);
                    }
                }
                let items = visible.iter().skip(start).take(limit).map(|d| summary(&library, d)).collect::<Result<Vec<_>>>()?;
                Ok(Response::ok(&json!({"Items": items, "TotalRecordCount": visible.len(), "StartIndex": start})))
            }
            ["Franchises", doc] => {
                let doc = find(doc)?;
                if !shown(&doc)? {
                    return Err(Error::not_found());
                }
                Ok(Response::ok(&summary(&library, &doc)?))
            }
            ["Preferences", doc] => {
                if !shown(&*find(doc)?)? {
                    return Err(Error::not_found());
                }
                // Saving is not ported; the page then keeps its choices for the visit.
                Ok(Response::ok(&json!({"Stale": false, "Rev": 0})))
            }
            ["PageInfo", doc] => page_info(&library, &*find(doc)?, &*self.settings(store)?),
            ["LibraryEntries"] => library_entries(&library, &documents, &*self.settings(store)?),
            ["Franchises", doc, "Views", rest @ ..] => {
                let doc = find(doc)?;
                let browser = Browser::new(&library, &doc, library.timelines())?;
                let if_revision = q.text("ifRevision");
                let if_revision = if_revision.as_deref();
                match rest {
                    [] => Ok(Response::ok(&browser.views())),
                    [view, "Timeline"] => Ok(Response::ok(&browser.timeline(id(view)?, q.order()?, start, limit, if_revision)?)),
                    [view, "Timeline", "Outline"] => Ok(Response::ok(&browser.outline(id(view)?, q.order()?)?)),
                    [view, "Timeline", "Next"] => Ok(match browser.next(id(view)?, q.order()?)? {
                        Some(next) => Response::ok(&next),
                        None => Response { status: 204, body: vec![], log: None },
                    }),
                    [view, "Sections"] => {
                        let flat = q.choice("presentation", "flat", "grouped")?;
                        Ok(Response::ok(&browser.sections(id(view)?, flat, start, limit, if_revision)?))
                    }
                    [view, "Sections", node, "Items"] => {
                        let season = q.number("season")?.map(|s| s as i32);
                        Ok(Response::ok(&browser.items(id(view)?, id(node)?, season, start, limit)?))
                    }
                    _ => Err(Error::not_found()),
                }
            }
            _ => Err(Error::not_found()),
        }
    }

    /// The imported franchises, by name.
    fn documents(&self, store: &dyn Store) -> Result<Documents> {
        if let Some(known) = &*self.documents.borrow() {
            return Ok(known.clone());
        }
        let damaged = |what: String| Error::new(ErrorKind::Unavailable, format!("Stored franchise data cannot be read: {what}"));
        let mut documents = Vec::new();
        for id in ids(store)? {
            let bytes = store.get(&key(id)).ok_or_else(|| damaged(id.to_string()))?;
            documents.push(Rc::new(serde_json::from_slice::<Franchise>(&bytes).map_err(|e| damaged(format!("{id}: {e}")))?));
        }
        documents.sort_by_key(|d: &Rc<Franchise>| (d.name.to_lowercase(), d.id));
        let documents = Rc::new(documents);
        *self.documents.borrow_mut() = Some(documents.clone());
        Ok(documents)
    }

    /// Takes a franchise file of the C# plugin as it is. Replaces an earlier import of the same franchise.
    fn import(&self, body: &[u8], store: &dyn Store) -> Result<Response> {
        let invalid = |m: String| Error::new(ErrorKind::Invalid, m);
        let doc: Franchise = serde_json::from_slice(body).map_err(|e| invalid(format!("This is not a franchise file this version can read: {e}")))?;
        validate(&doc).map_err(|m| invalid(m.into()))?;
        let lookup_ids = ids(store)?;
        self.write(store, &key(doc.id), Some(body.to_vec()))?;
        if !lookup_ids.contains(&doc.id) {
            self.write_ids(store, lookup_ids.into_iter().chain([doc.id]).collect())?;
        }
        Ok(Response::ok(&json!({"Id": doc.id, "Name": doc.name, "Sources": doc.sources.len(), "Views": doc.views.len()})))
    }

    /// Takes the C# plugin's settings.json as it is. Replaces an earlier import.
    fn import_settings(&self, body: &[u8], store: &dyn Store) -> Result<Response> {
        let settings: Settings = serde_json::from_slice(body).map_err(|e| Error::new(ErrorKind::Invalid, format!("This is not a settings file this version can read: {e}")))?;
        self.write(store, SETTINGS, Some(body.to_vec()))?;
        let hiding: Vec<Id> = self.documents(store)?.iter().map(|d| d.id).filter(|d| settings.hides_originals(*d)).collect();
        Ok(Response::ok(&json!({"HideOriginals": hiding})))
    }

    fn settings(&self, store: &dyn Store) -> Result<Rc<Settings>> {
        if let Some(known) = &*self.settings.borrow() {
            return Ok(known.clone());
        }
        let read = |b: Vec<u8>| serde_json::from_slice(&b).map_err(|e| Error::new(ErrorKind::Unavailable, format!("The stored settings cannot be read: {e}")));
        let settings: Rc<Settings> = Rc::new(store.get(SETTINGS).map(read).transpose()?.unwrap_or_default());
        *self.settings.borrow_mut() = Some(settings.clone());
        Ok(settings)
    }

    fn remove(&self, text: &str, store: &dyn Store) -> Result<Response> {
        let id = id(text)?;
        let mut known = ids(store)?;
        if !known.contains(&id) {
            return Err(Error::not_found());
        }
        known.retain(|k| *k != id);
        self.write_ids(store, known)?;
        self.write(store, &key(id), None)?;
        Ok(Response { status: 204, body: vec![], log: None })
    }

    fn write_ids(&self, store: &dyn Store, ids: Vec<Id>) -> Result<()> {
        self.write(store, INDEX, Some(serde_json::to_vec(&ids).unwrap_or_default()))
    }

    fn write(&self, store: &dyn Store, key: &str, value: Option<Vec<u8>>) -> Result<()> {
        // A file imported again may have the same revision, so nothing built from the old one is kept.
        self.documents.take();
        self.settings.take();
        self.cache.library_changed();
        store.set(key, value).map_err(|e| Error::new(ErrorKind::Invalid, format!("The server refused to store it: {e}")))
    }

    /// Whether the plugin can do its work, and which references no longer lead to an item. For administrators.
    fn health(&self, fetch: &dyn Fetch, store: &dyn Store) -> Result<Response> {
        let mut report = json!({"Status": "Ok", "Cache": self.cache.info(), "Franchises": []});
        let checked = || -> Result<Vec<serde_json::Value>> {
            let lookup = Lookup::new(&self.cache, fetch)?;
            let mut franchises = Vec::new();
            for doc in self.documents(store)?.iter() {
                lookup.prefetch(doc)?;
                let mut problems = Vec::new();
                for source in &doc.sources {
                    let found = lookup.resolve(&source.reference)?;
                    if found.item().is_none() {
                        problems.push(json!({"Source": source.id, "Title": source.reference.title, "Problem": format!("{found:?}")}));
                    }
                }
                let collection = match doc.collection_id {
                    None => "None",
                    Some(c) if lookup.exists(c)? => "Found",
                    Some(_) => "Missing",
                };
                // Originals are only hidden from a user who can open the collection.
                let hides = self.settings(store)?.hides_originals(doc.id);
                franchises.push(json!({"Id": doc.id, "Name": doc.name, "Sources": doc.sources.len(), "Unresolved": problems, "HideOriginals": hides, "Collection": collection}));
            }
            Ok(franchises)
        };
        match checked() {
            Ok(franchises) => report["Franchises"] = franchises.into(),
            Err(e) => {
                report["Status"] = "Failed".into();
                report["Detail"] = e.message.into();
            }
        }
        Ok(Response::ok(&report))
    }
}

fn ids(store: &dyn Store) -> Result<Vec<Id>> {
    let Some(bytes) = store.get(INDEX) else { return Ok(vec![]) };
    serde_json::from_slice(&bytes).map_err(|e| Error::new(ErrorKind::Unavailable, format!("The list of franchises cannot be read: {e}")))
}

fn collection(library: &UserLibrary, doc: &Franchise) -> Result<Option<Id>> {
    match doc.collection_id {
        Some(c) if library.can_see(c)? => Ok(Some(c)),
        _ => Ok(None),
    }
}

fn summary<'a>(library: &UserLibrary, doc: &'a Franchise) -> Result<Summary<'a>> {
    let hidden_modes = ["flat", "grouped", "chronological"];
    Ok(Summary { id: doc.id, name: &doc.name, collection_id: collection(library, doc)?, hidden_modes, default_mode: "manual", inline_viewer: "all" })
}

/// The collection, then the members.
fn pictured(library: &UserLibrary, collection: Option<Id>, members: &[Id]) -> Result<Vec<Item>> {
    library.describe(&collection.into_iter().chain(members.iter().copied()).collect::<Vec<_>>())
}

fn page_info(library: &UserLibrary, doc: &Franchise, settings: &Settings) -> Result<Response> {
    let members = visible_members(library, doc)?;
    if members.is_empty() {
        return Err(Error::not_found());
    }
    let collection = collection(library, doc)?;
    let items = pictured(library, collection, &members)?;
    let first = |has: fn(&Item) -> bool| items.iter().find(|i| has(i)).map(Item::id);
    let of_collection = || items.iter().find(|i| Some(i.id()) == collection).and_then(|i| i.overview());
    let own = settings.description(doc.id).or_else(of_collection).map(Into::into);
    Ok(Response::ok(&PageInfo { description: own, poster_item_id: first(Item::has_primary_image), backdrop_item_id: first(Item::has_backdrop), member_ids: members }))
}

fn library_entries(library: &UserLibrary, documents: &[Rc<Franchise>], settings: &Settings) -> Result<Response> {
    let mut entries = Vec::new();
    for doc in documents.iter().filter(|d| settings.shows_card(d.id)) {
        let members = visible_members(library, doc)?;
        let mut library_ids = Vec::new();
        for member in &members {
            for id in library.libraries_of(*member)? {
                if !library_ids.contains(&id) {
                    library_ids.push(id);
                }
            }
        }
        // The card needs a library that holds something of it, wherever it is then placed. As in C#.
        if !library_ids.is_empty() {
            library_ids = library.placed(settings.display_libraries(doc.id))?.unwrap_or(library_ids);
        }
        if library_ids.is_empty() {
            continue;
        }
        let collection = collection(library, doc)?;
        let image_item_id = pictured(library, collection, &members)?.iter().find(|i| i.has_primary_image()).map_or(members[0], Item::id);
        // Never hidden without something to open instead.
        let hide_originals = settings.hides_originals(doc.id) && collection.is_some();
        let member_ids = if hide_originals { members.clone() } else { vec![] };
        let sort_name = settings.sort_name(doc.id);
        entries.push(LibraryEntry { franchise_id: doc.id, name: &doc.name, collection_id: collection, library_ids, image_item_id, hide_originals, member_ids, sort_name, members });
    }
    Ok(Response::ok(&json!({"Revision": library.revision()?, "Franchises": entries})))
}
