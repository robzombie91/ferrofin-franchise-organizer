//! The plugin's routes, with the paths and JSON of the C# API. No WASM: the host's services are the traits [`Fetch`] and
//! [`Store`], so sign-in and access are tested by plain `cargo test`.
//!
//! The server lets anyone reach these routes. Every one checks who is asking before anything is read, and answers for that
//! user only; the id comes from the server's own authentication, never from the request.

use crate::admin::Admin;
use crate::artwork::{self, Slot, Staging};
use crate::community::Community;
use crate::store::{Memory, Repository, Stored};
use crate::{Cache, Fetch, Lookup, UserLibrary};
use franchise_core::browse::{check_paging, visible_members, visible_sources, Browser, Item, Library};
use franchise_core::json::request;
use franchise_core::model::Franchise;
use franchise_core::preferences::{Change, Choice};
use franchise_core::settings::{CustomImage, Settings};
use franchise_core::timeline::Order;
use franchise_core::validate::validate;
use franchise_core::{Error, ErrorKind, Id, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

/// The plugin's own key/value state.
pub trait Store {
    fn get(&self, key: &str) -> Option<Vec<u8>>;
    fn set(&self, key: &str, value: Option<Vec<u8>>) -> std::result::Result<(), String>;
}

#[derive(Default)]
pub struct Request<'a> {
    pub method: &'a str,
    /// Relative to the plugin's own URL space, with the leading slash.
    pub path: &'a str,
    pub query: &'a str,
    pub body: &'a [u8],
    /// The `If-Match` header.
    pub if_match: Option<&'a str>,
    /// The signed-in user. An API key has none.
    pub user: Option<Id>,
    pub is_admin: bool,
    pub is_authenticated: bool,
}

#[derive(Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub kind: String,
    pub body: Vec<u8>,
    pub etag: Option<String>,
    /// Never changes under this address, so a browser may keep it.
    pub is_final: bool,
    /// For the server's log, when the caller is not told everything.
    pub log: Option<String>,
}

impl Response {
    pub(crate) fn raw(kind: &str, body: Vec<u8>) -> Self {
        Self { status: 200, kind: kind.into(), body, etag: None, is_final: false, log: None }
    }

    pub(crate) fn ok(value: &impl Serialize) -> Self {
        Self::raw("application/json; charset=utf-8", serde_json::to_vec(value).unwrap_or_default())
    }

    pub(crate) fn empty(status: u16) -> Self {
        Self { status, ..Self::raw("application/json; charset=utf-8", vec![]) }
    }

    pub(crate) fn tagged(self, etag: &str) -> Self {
        Self { etag: Some(etag.into()), ..self }
    }

    fn refused(status: u16, detail: &str) -> Self {
        Self { status, ..Self::ok(&json!({"Status": status, "Detail": detail})) }
    }

    fn error(e: &Error, is_admin: bool) -> Self {
        if e.kind != ErrorKind::Unavailable {
            return Self::refused(e.status(), &e.message);
        }
        let told = if is_admin { &e.message } else { "The library could not be read. The server's log says why." };
        Self { log: Some(e.message.clone()), ..Self::refused(e.status(), told) }
    }
}

pub struct Api {
    pub cache: Cache,
    pub(crate) memory: Memory,
    pub(crate) staging: Staging,
    pub(crate) community: Community,
    /// Franchises an import brought, for artwork that comes in a later part of it.
    pub(crate) restored: RefCell<HashSet<Id>>,
}

pub struct Query<'a>(&'a str);

impl Query<'_> {
    pub(crate) fn text(&self, name: &str) -> Option<String> {
        self.0.split('&').filter_map(|p| p.split_once('=')).find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| decode(v))
    }

    fn number(&self, name: &str) -> Result<Option<i64>> {
        let invalid = |_| Error::invalid(format!("{name} must be a number."));
        self.text(name).filter(|v| !v.is_empty()).map(|v| v.parse::<i32>().map(i64::from).map_err(invalid)).transpose()
    }

    pub(crate) fn page(&self) -> Result<(usize, usize)> {
        check_paging(self.number("startIndex")?.unwrap_or(0), self.number("limit")?.unwrap_or(50))
    }

    /// One of two words, in any letter case. `None` if absent.
    fn choice(&self, name: &str, yes: &str, no: &str) -> Result<Option<bool>> {
        match self.text(name) {
            None => Ok(None),
            Some(v) if v.eq_ignore_ascii_case(yes) => Ok(Some(true)),
            Some(v) if v.eq_ignore_ascii_case(no) => Ok(Some(false)),
            _ => Err(Error::invalid(format!("{name} must be {no} or {yes}."))),
        }
    }

    fn order(&self) -> Result<Option<Order>> {
        Ok(self.choice("order", "chronological", "manual")?.map(|c| if c { Order::Chronological } else { Order::Manual }))
    }

    fn is_true(&self, name: &str) -> bool {
        self.text(name).is_some_and(|v| v.eq_ignore_ascii_case("true"))
    }
}

pub(crate) fn decode(value: &str) -> String {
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

pub(crate) fn id(text: &str) -> Result<Id> {
    text.parse().map_err(|()| Error::invalid("That is not an ID."))
}

pub(crate) fn no_route<T>() -> Result<T> {
    Err(Error::not_found())
}

impl Api {
    pub fn new(instance: String) -> Self {
        Self { cache: Cache::new(instance), memory: Memory::default(), staging: Staging::default(), community: Community::default(), restored: RefCell::default() }
    }

    pub fn handle(&self, r: &Request, fetch: &dyn Fetch, store: &dyn Store) -> Response {
        if !r.is_authenticated {
            return Response::refused(401, "Sign in first.");
        }
        let segments: Vec<&str> = r.path.trim_matches('/').split('/').collect();
        let repository = Repository { store, memory: &self.memory };
        let result = match segments[..] {
            ["Admin" | "Health" | "Import" | "Settings", ..] if !r.is_admin => return Response::refused(403, "Only an administrator can do this."),
            ["Admin", ref rest @ ..] => Admin { api: self, fetch, repository, request: r, query: Query(r.query) }.handle(rest),
            ["Health"] if r.method == "GET" => self.health(fetch, &repository),
            ["Import", ref rest @ ..] => self.bring(r, rest, &repository),
            ["Settings"] if r.method == "POST" => self.bring_settings(r, &repository),
            ["Preferences", _] if r.user.is_none() => Err(Error::invalid("Preferences belong to a signed-in user; an API key has none.")),
            _ => match r.user {
                Some(user) => self.read(&segments, r, user, fetch, &repository),
                None => return Response::refused(403, "An API key has no user, so there is nothing to show."),
            },
        };
        result.unwrap_or_else(|e| Response::error(&e, r.is_admin))
    }

    /// The library changed: collections may have to follow. Lines for the server's log come back.
    pub fn library_changed(&self, fetch: &dyn Fetch, store: &dyn Store) -> Vec<String> {
        self.cache.library_changed();
        self.reconcile(fetch, store).unwrap_or_else(|e| vec![format!("Collections were not checked: {}", e.message)])
    }

    pub fn reconcile(&self, fetch: &dyn Fetch, store: &dyn Store) -> Result<Vec<String>> {
        let repository = Repository { store, memory: &self.memory };
        let mut log = Vec::new();
        if !repository.all()?.is_empty() {
            let request = Request::default();
            let admin = Admin { api: self, fetch, repository, request: &request, query: Query("") };
            admin.with_projector(|p| p.reconcile(&mut |line| log.push(line)))?;
        }
        Ok(log)
    }

    fn read(&self, segments: &[&str], r: &Request, user: Id, fetch: &dyn Fetch, repository: &Repository) -> Result<Response> {
        let q = Query(r.query);
        let known = matches!(segments, ["Franchises"] | ["Franchises", _] | ["Franchises", _, "Sources" | "Views", ..] | ["LibraryEntries" | "HiddenMembers"] | ["PageInfo" | "Preferences", _] | ["Artwork", _, _]);
        if !known || (r.method != "GET" && segments[0] != "Preferences") {
            return no_route();
        }
        // Checked before anything is read, as in C#.
        let paged = matches!(segments, ["Franchises"] | ["Franchises", _, "Sources", ..] | ["Franchises", _, "Views", _, "Timeline" | "Sections"] | ["Franchises", _, "Views", _, "Sections", _, "Items"]);
        let (start, limit) = if paged { q.page()? } else { (0, 0) };
        let library = UserLibrary::new(&self.cache, fetch, user)?;
        let documents = repository.all()?;
        let settings = repository.settings()?;
        let find = |text: &str| -> Result<Rc<Stored>> {
            let id = id(text)?;
            let doc = documents.iter().find(|d| d.document.id == id).cloned().ok_or_else(Error::not_found)?;
            library.prefetch(&doc.document)?;
            Ok(doc)
        };
        let is_shown = |doc: &Franchise| -> Result<bool> {
            library.prefetch(doc)?;
            Ok(!visible_sources(&library, doc)?.is_empty())
        };
        // The same answer for "absent" and "nothing visible".
        let shown = |text: &str| find(text).and_then(|d| if is_shown(&d.document)? { Ok(d) } else { Err(Error::not_found()) });
        match segments {
            ["Franchises"] => {
                let mut visible = Vec::new();
                for doc in documents.iter() {
                    if is_shown(&doc.document)? {
                        visible.push(&doc.document);
                    }
                }
                let items = visible.iter().skip(start).take(limit).map(|d| summary(&library, d, &settings)).collect::<Result<Vec<_>>>()?;
                Ok(Response::ok(&json!({"Items": items, "TotalRecordCount": visible.len(), "StartIndex": start})))
            }
            ["Franchises", doc] => Ok(Response::ok(&summary(&library, &shown(doc)?.document, &settings)?)),
            ["Franchises", doc, "Sources", rest @ ..] => sources(&library, &shown(doc)?.document, rest, start, limit),
            ["Preferences", doc] => preferences(&library, &find(doc)?.document, r, &q, user, repository),
            ["PageInfo", doc] => page_info(&library, &find(doc)?.document, &settings),
            ["Artwork", doc, slot] => {
                let doc = find(doc)?;
                let art = settings.artwork(doc.document.id);
                // For those who are shown the franchise's page.
                if visible_members(&library, &doc.document)?.is_empty() {
                    return no_route();
                }
                let image = Slot::parse(slot).and_then(|s| s.custom(&art)).ok_or_else(Error::not_found)?;
                let data = artwork::read(repository, doc.document.id, image).ok_or_else(Error::not_found)?;
                Ok(Response { is_final: true, ..Response::raw(&image.content_type, data) })
            }
            ["LibraryEntries"] => library_entries(&library, &documents, &settings, repository.generation()),
            ["HiddenMembers"] => hidden_members(&library, &documents, &settings, repository.generation()),
            ["Franchises", doc, "Views", rest @ ..] => {
                let doc = find(doc)?;
                let browser = Browser::new(&library, &doc.document, library.timelines())?;
                let if_revision = q.text("ifRevision");
                let if_revision = if_revision.as_deref();
                match rest {
                    [] => Ok(Response::ok(&browser.views(false))),
                    [view, "Timeline"] => Ok(Response::ok(&browser.timeline(id(view)?, q.order()?, start, limit, if_revision)?)),
                    [view, "Timeline", "Outline"] => Ok(Response::ok(&browser.outline(id(view)?, q.order()?)?)),
                    [view, "Timeline", "Next"] => Ok(browser.next(id(view)?, q.order()?)?.map_or_else(|| Response::empty(204), |next| Response::ok(&next))),
                    [view, "Sections"] => {
                        let flat = q.choice("presentation", "flat", "grouped")?;
                        Ok(Response::ok(&browser.sections(id(view)?, flat, start, limit, if_revision)?))
                    }
                    [view, "Sections", node, "Items"] => {
                        let season = q.number("season")?.map(|s| s as i32);
                        Ok(Response::ok(&browser.items(id(view)?, id(node)?, season, start, limit)?))
                    }
                    _ => no_route(),
                }
            }
            _ => no_route(),
        }
    }

    // ---- bringing the Jellyfin plugin's files, for import.sh

    /// `POST Import`: a franchise file as it is. One that is there already stays, unless `replace=true`.
    /// `POST Import/Artwork/{franchise}/{slot}`: the image its settings refer to. `DELETE Import/{id}` removes a franchise.
    fn bring(&self, r: &Request, path: &[&str], repository: &Repository) -> Result<Response> {
        match (r.method, path) {
            ("POST", []) => {
                let doc: Franchise = serde_json::from_slice(r.body).map_err(|e| Error::invalid(format!("This is not a franchise file this version can read: {e}")))?;
                validate(&doc).map_err(Error::invalid)?;
                let (id, name) = (doc.id, doc.name.clone());
                let replace = Query(r.query).is_true("replace");
                let stored = repository.restore(doc, replace)?;
                // It may have the revision of what it replaced.
                self.cache.library_changed();
                Ok(Response::ok(&json!({"Id": id, "Name": name, "Imported": stored.is_some()})))
            }
            ("POST", ["Artwork", franchise, slot]) => {
                let (id, slot) = (id(franchise)?, Slot::parse(slot).ok_or_else(Error::not_found)?);
                let art = repository.settings()?.artwork(id);
                let expected = slot.custom(&art).ok_or_else(|| Error::invalid("The franchise's settings use no such image."))?;
                if franchise_core::text::sha256(r.body) != expected.sha256 {
                    return Err(Error::invalid("This is not the image the franchise's settings use."));
                }
                artwork::import(repository, id, slot, r.body)?;
                Ok(Response::ok(&json!({"Imported": true})))
            }
            ("DELETE", [franchise]) => {
                let id = id(franchise)?;
                repository.require(id)?;
                repository.delete(id)?;
                Ok(Response::empty(204))
            }
            _ => no_route(),
        }
    }

    /// The Jellyfin plugin's settings.json as it is.
    fn bring_settings(&self, r: &Request, repository: &Repository) -> Result<Response> {
        let settings: Settings = serde_json::from_slice(r.body).map_err(|e| Error::invalid(format!("This is not a settings file this version can read: {e}")))?;
        let imported = Query(r.query).is_true("replace") || !repository.has_settings();
        if imported {
            repository.set_settings(&settings)?;
        }
        Ok(Response::ok(&json!({"Imported": imported})))
    }

    /// Whether the plugin can do its work, and which references no longer lead to an item.
    fn health(&self, fetch: &dyn Fetch, repository: &Repository) -> Result<Response> {
        let mut report = json!({"Status": "Ok", "Cache": self.cache.info(), "Franchises": []});
        let checked = || -> Result<Vec<Value>> {
            let lookup = Lookup::new(&self.cache, fetch)?;
            let collections = crate::collections::Collections { fetch };
            let settings = repository.settings()?;
            let mut franchises = Vec::new();
            for doc in repository.all()?.iter().map(|s| &s.document) {
                lookup.prefetch(doc)?;
                let mut problems = Vec::new();
                for source in &doc.sources {
                    let found = lookup.resolve(&source.reference)?;
                    if found.item().is_none() {
                        problems.push(json!({"Source": source.id, "Title": source.reference.title, "Problem": found.status()}));
                    }
                }
                let collection = match doc.collection_id {
                    None => "None",
                    Some(c) if collections.find(c)?.is_some() => "Found",
                    Some(_) => "Missing",
                };
                // Originals are only hidden from a user who can open the collection.
                franchises.push(json!({"Id": doc.id, "Name": doc.name, "Sources": doc.sources.len(), "Unresolved": problems, "HideOriginals": settings.hides_originals(doc.id), "Collection": collection}));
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

fn collection(library: &UserLibrary, doc: &Franchise) -> Result<Option<Id>> {
    match doc.collection_id {
        Some(c) if library.can_see(c)? => Ok(Some(c)),
        _ => Ok(None),
    }
}

fn with(mut value: Value, key: &str, extra: impl Serialize) -> Value {
    let extra = json!(extra);
    if !extra.is_null() {
        value[key] = extra;
    }
    value
}

fn summary(library: &UserLibrary, doc: &Franchise, settings: &Settings) -> Result<Value> {
    let modes = settings.modes(doc.id);
    let s = with(json!({"Id": doc.id, "Name": doc.name, "InlineViewer": settings.inline_viewer(doc.id)}), "CollectionId", collection(library, doc)?);
    let s = with(s, "HiddenModes", (!modes.hidden.is_empty()).then_some(modes.hidden));
    Ok(with(s, "DefaultMode", modes.default))
}

/// The series and films themselves, and their seasons and episodes as the library has them.
fn sources(library: &UserLibrary, doc: &Franchise, path: &[&str], start: usize, limit: usize) -> Result<Response> {
    let visible = visible_sources(library, doc)?;
    let page = |all: Vec<Value>, total: usize| Ok(Response::ok(&json!({"Items": all, "TotalRecordCount": total, "StartIndex": start})));
    let series = |text: &str| -> Result<Id> { visible.get(&id(text)?).copied().ok_or_else(Error::not_found) };
    match path {
        [] => {
            let shown: Vec<(Id, Id)> = doc.sources.iter().filter_map(|s| Some((s.id, *visible.get(&s.id)?))).collect();
            let some: Vec<(Id, Id)> = shown.iter().skip(start).take(limit).copied().collect();
            let items = library.describe(&some.iter().map(|s| s.1).collect::<Vec<_>>())?;
            let find = |i: Id| items.iter().find(|x| x.id() == i);
            page(some.iter().filter_map(|(s, i)| Some(json!({"SourceId": s, "Item": find(*i)?}))).collect(), shown.len())
        }
        [source, "Seasons"] => {
            let all = library.season_items(series(source)?)?;
            let total = all.len();
            page(all.iter().skip(start).take(limit).map(|i| json!(i)).collect(), total)
        }
        [source, "Seasons", season, "Episodes"] => {
            let (series, season) = (series(source)?, id(season)?);
            let info = library.seasons(series)?.iter().find(|s| s.id == season).copied().ok_or_else(Error::not_found)?;
            // By number: episodes of a series without season folders belong to no season item.
            let ids: Vec<Id> = library.episodes(series)?.iter().filter(|e| if info.number.is_some() { e.season == info.number } else { e.season_id == season }).map(|e| e.id).collect();
            let some: Vec<Id> = ids.iter().skip(start).take(limit).copied().collect();
            page(library.describe(&some)?.iter().map(|i| json!(i)).collect(), ids.len())
        }
        _ => no_route(),
    }
}

fn preferences(library: &UserLibrary, doc: &Franchise, r: &Request, q: &Query, user: Id, repository: &Repository) -> Result<Response> {
    let browser = Browser::new(library, doc, library.timelines())?;
    let has = |hidden: bool, id: Id| browser.views(hidden).iter().any(|v| v.id == id);
    let missing = |what: &str| Error::new(ErrorKind::PreconditionRequired, format!("Send ifRev: the revision this {what} is based on (from the last read)."));
    let mut file = repository.preferences(user);
    let answer = match r.method {
        // A file that cannot be read is an empty one to read, and is not written to.
        "GET" => Ok(file.map(|f| f.get(doc.id)).unwrap_or_default()),
        "PUT" => {
            let change: Change = request(r.body)?;
            let rev = change.if_rev.ok_or_else(|| missing("choice"))?;
            if change.view_id.is_some_and(|v| !has(false, v)) {
                return Err(Error::invalid("That viewing order does not exist."));
            }
            let none = |m: &Option<_>| m.as_ref().is_none_or(|m: &std::collections::BTreeMap<String, String>| m.is_empty());
            if change.view_id.is_none() && change.mode.is_none() && none(&change.layouts) && none(&change.entries) {
                return Err(Error::invalid("Send a viewId, a mode, layouts or any of them."));
            }
            let file = file.as_mut().map_err(|e| e.clone())?;
            let written = file.set(doc.id, change, rev)?;
            if written.is_ok() {
                repository.set_preferences(user, file)?;
            }
            written
        }
        "DELETE" => {
            let rev = q.number("ifRev")?.ok_or_else(|| missing("reset"))?;
            let file = file.as_mut().map_err(|e| e.clone())?;
            let written = file.clear(doc.id, rev);
            if written.is_ok() {
                repository.set_preferences(user, file)?;
            }
            written
        }
        _ => return no_route(),
    };
    // An order an administrator has hidden is not reported, but remembered. Only one that no longer exists is stale.
    let describe = |c: &Choice| {
        if c.is_empty() {
            return json!({"Stale": false, "Rev": c.rev});
        }
        let shown = json!({"Stale": c.view_id.is_some_and(|v| !has(true, v)), "Rev": c.rev});
        let shown = with(with(with(shown, "ViewId", c.view_id.filter(|v| has(false, *v))), "Mode", &c.mode), "Updated", c.updated);
        with(with(shown, "Layouts", &c.layouts), "Entries", &c.entries)
    };
    Ok(match answer {
        Ok(c) => Response::ok(&describe(&c)),
        Err(c) => Response { status: 409, ..Response::ok(&describe(&c)) },
    })
}

/// The pictures of a franchise for a user: the member an administrator chose, the collection, the first member, as far as
/// they have one. A choice never leads to an item the user cannot see.
struct Pictures {
    items: Vec<Item>,
    collection: Option<Id>,
    chosen: [Option<Id>; 2],
}

impl Pictures {
    fn new(library: &UserLibrary, doc: &Franchise, settings: &Settings, members: &[Id]) -> Result<Self> {
        let collection = collection(library, doc)?;
        let items = library.describe(&collection.into_iter().chain(members.iter().copied()).collect::<Vec<_>>())?;
        let art = settings.artwork(doc.id);
        let mut chosen = [None, None];
        for (slot, chosen) in Slot::BOTH.into_iter().zip(&mut chosen) {
            if let Some(source) = slot.source(&art).and_then(|s| doc.source(s)) {
                *chosen = library.visible(&source.reference)?.filter(|i| members.contains(i));
            }
        }
        Ok(Self { items, collection, chosen })
    }

    fn of(&self, slot: Slot) -> Option<Id> {
        let has = |i: &&Item| if slot == Slot::Poster { i.has_primary_image() } else { i.has_backdrop() };
        let chosen = self.chosen[if slot == Slot::Poster { 0 } else { 1 }];
        self.items.iter().filter(has).find(|i| Some(i.id()) == chosen).or_else(|| self.items.iter().find(has)).map(Item::id)
    }
}

fn page_info(library: &UserLibrary, doc: &Franchise, settings: &Settings) -> Result<Response> {
    let members = visible_members(library, doc)?;
    if members.is_empty() {
        return no_route();
    }
    let pictures = Pictures::new(library, doc, settings, &members)?;
    let of_collection = || pictures.items.iter().find(|i| Some(i.id()) == pictures.collection).and_then(|i| i.overview());
    let art = settings.artwork(doc.id);
    let info = with(json!({"MemberIds": members}), "Description", settings.description(doc.id).or_else(of_collection));
    let info = with(with(info, "PosterItemId", pictures.of(Slot::Poster)), "BackdropItemId", pictures.of(Slot::Backdrop));
    let info = with(info, "CustomPoster", art.poster_custom.as_ref().map(CustomImage::version));
    Ok(Response::ok(&with(info, "CustomBackdrop", art.backdrop_custom.as_ref().map(CustomImage::version))))
}

fn library_entries(library: &UserLibrary, documents: &[Rc<Stored>], settings: &Settings, generation: u64) -> Result<Response> {
    let mut entries = Vec::new();
    for doc in documents.iter().map(|d| &d.document).filter(|d| settings.shows_card(d.id)) {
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
        let pictures = Pictures::new(library, doc, settings, &members)?;
        // Never hidden without something to open instead.
        let hides = settings.hides_originals(doc.id) && pictures.collection.is_some();
        let entry = json!({
            "FranchiseId": doc.id, "Name": doc.name, "LibraryIds": library_ids, "ImageItemId": pictures.of(Slot::Poster).unwrap_or(members[0]), "HideOriginals": hides,
            "MemberIds": if hides { members.as_slice() } else { &[] }, "Members": members,
        });
        let entry = with(with(entry, "CollectionId", pictures.collection), "SortName", settings.sort_name(doc.id));
        entries.push(with(entry, "CustomPoster", settings.artwork(doc.id).poster_custom.as_ref().map(CustomImage::version)));
    }
    Ok(Response::ok(&json!({"Revision": format!("{}.{generation}", library.revision()?), "Franchises": entries})))
}

fn hidden_members(library: &UserLibrary, documents: &[Rc<Stored>], settings: &Settings, generation: u64) -> Result<Response> {
    let mut found = Vec::new();
    for doc in documents.iter().map(|d| &d.document).filter(|d| settings.hides_originals(d.id)) {
        let members = visible_members(library, doc)?;
        if let (Some(c), false) = (collection(library, doc)?, members.is_empty()) {
            found.push(json!({"FranchiseId": doc.id, "Name": doc.name, "CollectionId": c, "MemberIds": members}));
        }
    }
    Ok(Response::ok(&json!({"Revision": format!("{}.{generation}", library.revision()?), "Franchises": found})))
}
