//! Each franchise's collection in the library, through the server's REST API.
//!
//! Only a collection the plugin made is ever changed: it carries the franchise's id as a provider id, and its folder is
//! named after that id. The recorded id alone proves nothing.

use crate::artwork::{self, Slot};
use crate::store::Repository;
use crate::{get, rows, unavailable, Fetch, Lookup};
use base64::Engine;
use franchise_core::json::api;
use franchise_core::model::*;
use franchise_core::resolve::{is_never_matched, resolve, Resolution};
use franchise_core::{text, Date, Error, ErrorKind, Id, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

const MARKER: &str = "FranchiseOrganizer";
const TVDB_LIST: &str = "TvdbCollection";
const TVDB_PLUGIN: &str = "a677c0dafac54cde941a7134223f14c8";
const IDS_PER_WRITE: usize = 50;
/// A call may take 30 s; a run over all franchises stops well before and goes on with the next change or run.
const RUN_BUDGET: Duration = Duration::from_secs(18);

type Texts = BTreeMap<String, String>;

pub struct Collection {
    pub id: Id,
    name: String,
    provider_ids: Texts,
    /// Its folder is the plugin's: `Name [fo-<franchise>] [boxset]` in the server's collections folder.
    folder_of: Option<Id>,
    images: Images,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct Images {
    #[serde(deserialize_with = "or_default")]
    image_tags: Texts,
    #[serde(deserialize_with = "or_default")]
    backdrop_image_tags: Vec<String>,
}

fn or_default<'de, D: serde::Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> std::result::Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

impl Images {
    pub fn tag(&self, slot: Slot) -> Option<&str> {
        match slot {
            Slot::Poster => self.image_tags.get("Primary").map(String::as_str),
            Slot::Backdrop => self.backdrop_image_tags.first().map(String::as_str),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Row {
    id: Id,
    #[serde(rename = "Type")]
    kind: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    provider_ids: Option<BTreeMap<String, Option<String>>>,
    #[serde(flatten)]
    images: Images,
}

impl Collection {
    fn read(row: Row) -> Option<Self> {
        let path = row.path.unwrap_or_default();
        let mut parts = path.rsplit(['/', '\\']);
        let (folder, parent) = (parts.next()?, parts.next().unwrap_or_default());
        let marked = folder.strip_suffix(" [boxset]").and_then(|f| f.strip_suffix(']')).and_then(|f| f.rsplit_once("[fo-"));
        let folder_of = marked.filter(|_| parent == "collections").and_then(|(_, id)| id.parse().ok());
        let provider_ids = row.provider_ids.unwrap_or_default().into_iter().filter_map(|(k, v)| Some((k, v?))).collect();
        (row.kind == "BoxSet").then(|| Self { id: row.id, name: row.name.unwrap_or_default(), provider_ids, folder_of, images: row.images })
    }

    fn provider(&self, key: &str) -> Option<&str> {
        self.provider_ids.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str()).filter(|v| !v.trim().is_empty())
    }

    fn is_of(&self, franchise: Id) -> bool {
        self.folder_of == Some(franchise) && self.provider(MARKER) == Some(&franchise.to_string())
    }
}

/// The server's box sets, with the plugin's own among them.
pub struct Collections<'a> {
    pub fetch: &'a dyn Fetch,
}

const FIELDS: &str = "fields=ProviderIds,Path&enableUserData=false&collapseBoxSetItems=false";

impl Collections<'_> {
    fn write(&self, method: &str, path: &str, body: Option<(&str, &[u8])>) -> Result<Vec<u8>> {
        let what = path.split('?').next().unwrap_or(path);
        match self.fetch.send(method, path, body).map_err(|e| unavailable(format!("The server's API could not be reached: {e}")))? {
            (200..=299, answer) => Ok(answer),
            (status, _) => Err(unavailable(format!("The server answered {status} to {method} {what}."))),
        }
    }

    pub fn find(&self, id: Id) -> Result<Option<Collection>> {
        if id.is_empty() {
            return Ok(None);
        }
        let found = rows::<Row>(self.fetch, &format!("/Items?ids={id}&{FIELDS}"))?;
        Ok(found.into_iter().find(|r| r.id == id).and_then(Collection::read))
    }

    /// Those made for a franchise, whether or not they are recorded and marked.
    fn made_for(&self, franchise: Id) -> Result<Vec<Collection>> {
        let all = rows::<Row>(self.fetch, &format!("/Items?recursive=true&includeItemTypes=BoxSet&{FIELDS}"))?;
        let marker = franchise.to_string();
        Ok(all.into_iter().filter_map(Collection::read).filter(|c| c.folder_of == Some(franchise) || c.provider(MARKER) == Some(&marker)).collect())
    }

    fn members(&self, id: Id) -> Result<Vec<Id>> {
        Ok(rows::<crate::IdRow>(self.fetch, &format!("/Items?parentId={id}&{}", crate::NO_EXTRAS))?.into_iter().map(|r| r.id).collect())
    }

    /// Changes fields of an item and keeps all others: the server takes the whole item, and gives it only to a user.
    fn edit(&self, id: Id, change: impl FnOnce(&mut Map<String, Value>)) -> Result<()> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct User {
            id: Id,
            policy: Policy,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Policy {
            is_administrator: bool,
            #[serde(default)]
            is_disabled: bool,
        }
        let users = get::<Vec<User>>(self.fetch, "/Users")?.unwrap_or_default();
        let admin = users.iter().find(|u| u.policy.is_administrator && !u.policy.is_disabled).ok_or_else(|| unavailable("The server has no enabled administrator."))?;
        let mut item = get::<Map<String, Value>>(self.fetch, &format!("/Items/{id}?userId={}", admin.id))?.ok_or_else(|| unavailable("The collection is not visible to an administrator."))?;
        change(&mut item);
        self.write("POST", &format!("/Items/{id}"), Some(("application/json", &serde_json::to_vec(&item).unwrap_or_default()))).map(drop)
    }

    fn mark(&self, id: Id, franchise: &Franchise) -> Result<()> {
        self.edit(id, |item| {
            item.insert("Name".into(), json!(franchise.name));
            item.insert("LockData".into(), json!(true));
            let ids = item.entry("ProviderIds").or_insert_with(|| json!({}));
            ids[MARKER] = json!(franchise.id);
        })
    }

    fn create(&self, franchise: &Franchise) -> Result<Id> {
        // The folder, and so the id, come from the name: with the franchise's id in it, it can never be another's.
        let mut name = String::new();
        franchise.name.chars().take_while(|c| name.len() + c.len_utf8() <= 150).collect::<Vec<_>>().into_iter().for_each(|c| name.push(c));
        let name = encode(&format!("{name} [fo-{}]", franchise.id));
        let made: crate::IdRow = serde_json::from_slice(&self.write("POST", &format!("/Collections?name={name}&isLocked=true"), None)?).map_err(|e| unavailable(format!("The new collection's id could not be read: {e}")))?;
        self.mark(made.id, franchise)?;
        Ok(made.id)
    }

    fn change_members(&self, method: &str, id: Id, items: &[Id]) -> Result<()> {
        for some in items.chunks(IDS_PER_WRITE) {
            self.write(method, &format!("/Collections/{id}/Items?ids={}", crate::join(some)), None)?;
        }
        Ok(())
    }

    /// Deletes a franchise's own collection. The caller has made sure that it is.
    fn delete(&self, collection: &Collection, franchise: Id) -> Result<()> {
        if !collection.is_of(franchise) {
            return Err(Error::new(ErrorKind::Conflict, "The collection is not provably owned by this franchise. Nothing was deleted."));
        }
        self.write("DELETE", &format!("/Items/{}", collection.id), None).map(drop)
    }
}

fn encode(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

// ---- keeping collections as the franchises say

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Unresolved {
    pub source_id: Id,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Date>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Projection {
    pub status: &'static str,
    pub detail: Option<String>,
    pub writes: usize,
    pub unresolved: Vec<Unresolved>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    id: Id,
    name: String,
    status: String,
    detail: Option<String>,
    writes: usize,
    unresolved: Vec<Unresolved>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    completed_at: Date,
    franchises: Vec<State>,
    #[serde(default)]
    unreadable: Vec<Id>,
}

const SUSPENDED: &str = "suspended";
const STATUS: &str = "status";
const COPIES: &str = "collection-images";

/// Who made which image of which collection: slot name to the source and the tag it got.
type Copies = BTreeMap<String, (String, String)>;

pub struct Projector<'a> {
    pub repository: &'a Repository<'a>,
    pub collections: Collections<'a>,
    pub lookup: &'a Lookup<'a>,
}

fn is_listed(doc: &Franchise) -> HashSet<Id> {
    doc.views.iter().flat_map(View::all).filter_map(|n| n.source()).collect()
}

impl Projector<'_> {
    pub fn is_suspended(&self) -> bool {
        self.repository.store.get(SUSPENDED).is_some()
    }

    pub fn resume(&self) -> Result<()> {
        self.repository.put(SUSPENDED, None)
    }

    /// Makes the collection show the franchise. A failure is part of the answer: the franchise itself is stored.
    pub fn sync(&self, id: Id) -> Result<Projection> {
        let document = self.repository.require(id)?.document.clone();
        let mut run = Projection { status: "Failed", detail: None, writes: 0, unresolved: vec![] };
        match self.project(document, &mut run) {
            Ok((status, detail)) => (run.status, run.detail) = (status, detail),
            Err(e) => run.detail = Some(format!("The collection could not be written: {}", e.message)),
        }
        Ok(run)
    }

    fn project(&self, mut doc: Franchise, run: &mut Projection) -> Result<(&'static str, Option<String>)> {
        let says = |status, detail: &str| Ok((status, Some(detail.to_owned())));
        // A series that is only the target of an anchor is not a member.
        let listed = is_listed(&doc);
        let mut desired: Vec<Id> = Vec::new();
        let mut pins: HashMap<Id, MediaRef> = HashMap::new();
        self.lookup.prefetch(&doc)?;
        for s in &doc.sources {
            match resolve(self.lookup, &s.reference)? {
                Resolution::Resolved(item) => {
                    // A title that was missing and is now found stays with that item, whatever is added later.
                    if is_never_matched(&s.reference) {
                        pins.insert(s.id, item.to_ref());
                    }
                    if s.reference.kind != MediaKind::Episode && listed.contains(&s.id) && !desired.contains(&item.id) {
                        desired.push(item.id);
                    }
                }
                other => run.unresolved.push(Unresolved { source_id: s.id, reason: other.status().into(), since: None }),
            }
        }
        if !pins.is_empty() {
            let pin = |d: &mut Franchise| d.sources.iter_mut().for_each(|s| s.reference = pins.remove(&s.id).unwrap_or_else(|| s.reference.clone()));
            doc = self.repository.amend(doc.id, pin)?.document.clone();
        }
        if self.is_suspended() {
            return says("Suspended", "Projection is suspended.");
        }
        let recorded = doc.collection_id.map(|c| self.collections.find(c)).transpose()?.flatten();
        let mut state = match recorded {
            Some(c) if c.is_of(doc.id) => c,
            Some(_) => return says("Conflict", "The recorded collection does not carry this franchise's marker. It was not modified."),
            None => {
                let found = self.collections.made_for(doc.id)?;
                // Left by an interrupted creation, or of a franchise that was restored: its folder proves that it is ours.
                let id = match &found[..] {
                    [one] if one.folder_of == Some(doc.id) => {
                        self.collections.mark(one.id, &doc)?;
                        one.id
                    }
                    [] if desired.is_empty() => return says("Partial", "No source resolves, so no collection was created."),
                    [] => self.collections.create(&doc)?,
                    _ => return says("Conflict", "A collection carries this franchise's marker but is not the recorded one. It was not modified; delete it manually, then sync."),
                };
                run.writes += 1;
                doc = self.repository.amend(doc.id, |d| d.collection_id = Some(id))?.document.clone();
                match self.collections.find(id)? {
                    Some(c) if c.is_of(doc.id) => c,
                    _ => return says("Failed", "The new collection could not be verified. Nothing else was modified."),
                }
            }
        };
        // A write can silently do nothing, so look again, and retry once.
        for attempt in 0.. {
            let members = self.collections.members(state.id)?;
            let without = |a: &[Id], b: &[Id]| a.iter().filter(|i| !b.contains(i)).copied().collect::<Vec<Id>>();
            let add = without(&desired, &members);
            // While anything is unresolved, nothing is removed: it may only be away for now.
            let complete = run.unresolved.is_empty();
            let remove = if complete { without(&members, &desired) } else { vec![] };
            let rename = state.name != doc.name;
            if add.is_empty() && remove.is_empty() && !rename {
                break;
            }
            if attempt == 2 {
                return says("Failed", &format!("The collection did not reach the expected state ({} to add, {} to remove{}).", add.len(), remove.len(), if rename { ", rename" } else { "" }));
            }
            run.writes += 1;
            self.collections.change_members("POST", state.id, &add)?;
            self.collections.change_members("DELETE", state.id, &remove)?;
            if rename {
                self.collections.edit(state.id, |i| drop(i.insert("Name".into(), json!(doc.name))))?;
            }
            state = match self.collections.find(state.id)? {
                Some(c) if c.is_of(doc.id) => c,
                _ => return says("Failed", "The collection disappeared or changed owner during the write."),
            };
        }
        match run.unresolved.len() {
            0 => Ok(("InSync", None)),
            n => says("Partial", &format!("{n} source(s) unresolved.")),
        }
    }

    pub fn last_report(&self) -> Option<Report> {
        serde_json::from_slice(&self.repository.store.get(STATUS)?).ok()
    }

    /// Every franchise, one after the other. Answers how much was written.
    pub fn reconcile(&self, log: &mut dyn FnMut(String)) -> Result<Report> {
        let start = Instant::now();
        let before: HashMap<Id, State> = self.last_report().map(|r| r.franchises.into_iter().map(|f| (f.id, f)).collect()).unwrap_or_default();
        let now = Date::now();
        let mut franchises = Vec::new();
        for f in self.repository.all()?.iter() {
            let id = f.document.id;
            let old = before.get(&id);
            if start.elapsed() > RUN_BUDGET {
                franchises.extend(old.cloned());
                continue;
            }
            let mut p = self.sync(id)?;
            if !matches!(p.status, "Failed" | "Conflict" | "Suspended") {
                if let Err(e) = self.sync_images(id) {
                    log(format!("Franchise {id}: its collection's artwork could not be updated: {}", e.message));
                }
            }
            let known = |u: &Unresolved| old.and_then(|o| o.unresolved.iter().find(|x| x.source_id == u.source_id));
            for u in &mut p.unresolved {
                let was = known(u);
                if was.is_none_or(|w| w.reason != u.reason) {
                    log(format!("Franchise {id}: source {} is unresolved ({}). Its reference is kept.", u.source_id, u.reason));
                }
                u.since = Some(was.and_then(|w| w.since).unwrap_or(now));
            }
            if matches!(p.status, "Failed" | "Conflict") && old.is_none_or(|o| o.status != p.status) {
                log(format!("Franchise {id}: {}. {}", p.status, p.detail.as_deref().unwrap_or_default()));
            }
            franchises.push(State { id, name: f.document.name.clone(), status: p.status.into(), detail: p.detail, writes: p.writes, unresolved: p.unresolved });
        }
        let report = Report { completed_at: now, franchises, unreadable: vec![] };
        self.repository.put_json(STATUS, &report)?;
        Ok(report)
    }

    pub fn status(&self, report: Option<&Report>) -> Value {
        let mut status = json!({"Suspended": self.is_suspended(), "BackupProblems": []});
        if let Some(r) = report {
            status["Report"] = api(r);
        }
        status
    }

    /// Removes the collections the plugin made, and makes none until [`Projector::resume`].
    pub fn cleanup(&self) -> Result<Value> {
        self.repository.put(SUSPENDED, Some(b"true".to_vec()))?;
        let one = |doc: &Franchise| -> Result<&'static str> {
            let found = self.collections.made_for(doc.id)?;
            let own = found.iter().filter(|c| c.is_of(doc.id));
            let mut removed = false;
            for c in own {
                self.collections.delete(c, doc.id)?;
                removed = true;
            }
            Ok(if removed { "Removed" } else if found.is_empty() { "NothingToRemove" } else { "NotOwned" })
        };
        let results = self.repository.all()?.iter().map(|f| json!({"FranchiseId": f.document.id, "Outcome": one(&f.document).unwrap_or("Failed")})).collect();
        self.repository.put(COPIES, None)?;
        Ok(results)
    }

    /// Before a franchise is deleted, when its collection is to go with it.
    pub fn delete_collection(&self, doc: &Franchise) -> Result<()> {
        match doc.collection_id.map(|c| self.collections.find(c)).transpose()?.flatten() {
            Some(c) => self.collections.delete(&c, doc.id),
            None => Ok(()),
        }
    }

    // ---- artwork on the collection

    fn copies(&self) -> Result<BTreeMap<Id, Copies>> {
        self.repository.json(COPIES)
    }

    // Copies of the C# plugin are known by their file names, this plugin's by the tag the server gave them.
    fn is_copy(&self, collection: &Collection, slot: Slot, copies: &Copies) -> Result<bool> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Image {
            image_type: String,
            #[serde(default)]
            path: Option<String>,
        }
        let Some(tag) = collection.images.tag(slot) else { return Ok(false) };
        if copies.get(slot.name()).is_some_and(|(_, own)| own == tag) {
            return Ok(true);
        }
        let kind = if slot == Slot::Poster { "Primary" } else { "Backdrop" };
        let images = get::<Vec<Image>>(self.collections.fetch, &format!("/Items/{}/Images", collection.id))?.unwrap_or_default();
        let named = |i: &Image| i.path.as_deref().and_then(|p| p.rsplit(['/', '\\']).next()).is_some_and(|f| f.starts_with(&format!("fo-{}-", slot.name())));
        Ok(images.iter().find(|i| i.image_type == kind).is_some_and(named))
    }

    /// Gives a collection without artwork of its own the franchise's: the uploaded image, else that of the chosen member, else
    /// that of the first member that has one.
    pub fn sync_images(&self, id: Id) -> Result<usize> {
        let doc = self.repository.require(id)?.document.clone();
        let Some(collection) = doc.collection_id.map(|c| self.collections.find(c)).transpose()?.flatten().filter(|c| c.is_of(id)) else { return Ok(0) };
        let art = self.repository.settings()?.artwork(id);
        let listed = is_listed(&doc);
        let mut members: Vec<(Id, Id)> = Vec::new();
        for s in doc.sources.iter().filter(|s| s.reference.kind != MediaKind::Episode && listed.contains(&s.id)) {
            members.extend(resolve(self.lookup, &s.reference)?.item().map(|i| (s.id, i.id)));
        }
        let images = images_of(self.collections.fetch, &members.iter().map(|m| m.1).collect::<Vec<_>>())?;
        let mut all = self.copies()?;
        let mut copies = all.remove(&id).unwrap_or_default();
        let mut changed = 0;
        for slot in Slot::BOTH {
            let current = collection.images.tag(slot);
            if current.is_some() && !self.is_copy(&collection, slot, &copies)? {
                continue; // its own, from a match or an administrator
            }
            let of = |item: Id| images.get(&item).and_then(|i| i.tag(slot)).map(|tag| (item, tag));
            let chosen = slot.source(&art).and_then(|s| members.iter().find(|m| m.0 == s)).and_then(|m| of(m.1));
            let member = || chosen.or_else(|| members.iter().find_map(|m| of(m.1)));
            let custom = slot.custom(&art).and_then(|c| Some((c, artwork::read(self.repository, id, c)?)));
            if custom.is_none() && slot.custom(&art).is_some() {
                continue; // the upload is not here: whatever the collection shows is better than a guess
            }
            let source = match &custom {
                Some((c, _)) => format!("upload|{}", c.sha256),
                None => member().map_or_else(String::new, |(item, tag)| format!("{item}|{tag}")),
            };
            // A copy the Jellyfin plugin made is taken over as it is.
            if let (Some(tag), None) = (current, copies.get(slot.name())) {
                copies.insert(slot.name().to_owned(), (source, tag.to_owned()));
                changed += 1;
                continue;
            }
            let have = copies.get(slot.name()).filter(|(_, tag)| Some(tag.as_str()) == current).map(|(s, _)| s.as_str());
            if have.unwrap_or_default() == source && (current.is_some() || source.is_empty()) {
                continue;
            }
            let (path, kind) = if slot == Slot::Poster { ("Primary", "maxHeight=1500") } else { ("Backdrop", "maxWidth=1920") };
            if current.is_some() {
                self.collections.write("DELETE", &format!("/Items/{}/Images/{path}", collection.id), None)?;
            }
            copies.remove(slot.name());
            changed += 1;
            let data = match (custom, member()) {
                (Some((c, data)), _) => Some((c.content_type.clone(), data)),
                (None, Some((item, _))) => match self.collections.fetch.get(&format!("/Items/{item}/Images/{path}?{kind}&quality=90&format=Jpg")) {
                    Ok((200, data)) => Some(("image/jpeg".to_owned(), data)),
                    _ => None,
                },
                _ => None,
            };
            if let Some((kind, data)) = data {
                // The server takes images as base64 text.
                let text = base64::engine::general_purpose::STANDARD.encode(data);
                self.collections.write("POST", &format!("/Items/{}/Images/{path}", collection.id), Some((&kind, text.as_bytes())))?;
                let tag = self.collections.find(collection.id)?.and_then(|c| c.images.tag(slot).map(str::to_owned));
                copies.extend(tag.map(|t| (slot.name().to_owned(), (source, t))));
            }
        }
        if changed > 0 {
            if !copies.is_empty() {
                all.insert(id, copies);
            }
            self.repository.put_json(COPIES, &all)?;
        }
        Ok(changed)
    }

    // ---- metadata of the collection

    fn owned(&self, id: Id) -> Result<std::result::Result<Collection, &'static str>> {
        let doc = self.repository.require(id)?.document.clone();
        let Some(collection) = doc.collection_id else { return Ok(Err("The franchise has no collection yet. Sync the franchise to create it.")) };
        Ok(match self.collections.find(collection)? {
            None => Err("The franchise's collection no longer exists. Sync the franchise to create it again."),
            Some(c) if !c.is_of(id) => Err("The collection is not the franchise's own, so its metadata is left alone."),
            Some(c) => Ok(c),
        })
    }

    fn require_owned(&self, id: Id) -> Result<Collection> {
        self.owned(id)?.map_err(|why| Error::new(ErrorKind::Conflict, why))
    }

    pub fn metadata(&self, id: Id) -> Result<Value> {
        #[derive(Deserialize, Default)]
        #[serde(rename_all = "PascalCase", default)]
        struct More {
            overview: Option<String>,
            lock_data: Option<bool>,
        }
        let doc = self.repository.require(id)?.document.clone();
        let mut status = json!({"Available": false, "SearchName": doc.name, "ProviderIds": {}, "HasPoster": false, "HasBackdrop": false, "Locked": true});
        if let Some(c) = doc.collection_id {
            status["CollectionId"] = json!(c);
        }
        let c = match self.owned(id)? {
            Ok(c) => c,
            Err(why) => {
                status["Reason"] = json!(why);
                return Ok(status);
            }
        };
        let more: More = rows(self.collections.fetch, &format!("/Items?ids={}&fields=Overview,Settings", c.id))?.pop().unwrap_or_default();
        let copies = self.copies()?.remove(&id).unwrap_or_default();
        let own = |slot| Ok::<bool, Error>(c.images.tag(slot).is_some() && !self.is_copy(&c, slot, &copies)?);
        status["Available"] = json!(true);
        status["ProviderIds"] = json!(external(&c));
        status["HasPoster"] = json!(own(Slot::Poster)?);
        status["HasBackdrop"] = json!(own(Slot::Backdrop)?);
        status["Locked"] = json!(more.lock_data.unwrap_or(false));
        if let Some(o) = more.overview.filter(|o| !o.trim().is_empty()) {
            status["Overview"] = json!(o);
        }
        if let Some(list) = c.provider(TVDB_LIST) {
            status["TvdbList"] = json!(list);
        }
        Ok(status)
    }

    fn has_tvdb(&self) -> Result<bool> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Plugin {
            id: Id,
            status: String,
        }
        let plugins = get::<Vec<Plugin>>(self.collections.fetch, "/Plugins")?.unwrap_or_default();
        Ok(plugins.iter().any(|p| p.id.to_string() == TVDB_PLUGIN && p.status == "Active"))
    }

    pub fn tvdb_available(&self) -> bool {
        self.has_tvdb().unwrap_or(false)
    }

    /// Collections of TMDB, and lists of TheTVDB, that the members say they belong to.
    pub fn suggestions(&self, id: Id) -> Result<Value> {
        let doc = self.repository.require(id)?.document.clone();
        let mut ids = Vec::new();
        for s in &doc.sources {
            ids.extend(resolve(self.lookup, &s.reference)?.item().map(|i| i.id));
        }
        let mut members = Vec::new();
        for some in ids.chunks(IDS_PER_WRITE) {
            members.extend(rows::<Row>(self.collections.fetch, &format!("/Items?ids={}&{FIELDS}", crate::join(some)))?);
        }
        let of = |r: &Row, key: &str| r.provider_ids.iter().flatten().find(|(k, _)| k.eq_ignore_ascii_case(key)).and_then(|(_, v)| v.clone()).filter(|v| !v.trim().is_empty());
        let movies = members.iter().filter(|m| m.kind == "Movie").count();
        let mut tmdb: BTreeMap<String, usize> = BTreeMap::new();
        for set in members.iter().filter(|m| m.kind == "Movie").filter_map(|m| of(m, "TmdbCollection")) {
            *tmdb.entry(set.trim().into()).or_default() += 1;
        }
        let has_tvdb = self.tvdb_available();
        let mut lists: BTreeMap<String, usize> = BTreeMap::new();
        for value in members.iter().filter(|_| has_tvdb).filter_map(|m| of(m, TVDB_LIST)) {
            let own: HashSet<&str> = value.split(';').map(str::trim).filter(|v| is_list(v)).collect();
            own.into_iter().for_each(|l| *lists.entry(l.into()).or_default() += 1);
        }
        let by_count = |m: BTreeMap<String, usize>| {
            let mut all: Vec<_> = m.into_iter().collect();
            all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            all
        };
        let mut answer = json!({
            "Tmdb": by_count(tmdb).iter().map(|(id, n)| json!({"Id": id, "Members": n, "Movies": movies})).collect::<Vec<_>>(),
            "TvdbAvailable": has_tvdb,
            "TvdbLists": by_count(lists).iter().take(20).map(|(id, n)| json!({"Id": id, "Members": n, "Total": members.len(), "Url": format!("https://www.thetvdb.com/dereferrer/list/{id}")})).collect::<Vec<_>>(),
        });
        if let Ok(c) = self.owned(id)? {
            if let Some(list) = c.provider(TVDB_LIST) {
                answer["TvdbList"] = json!(list);
            }
        }
        Ok(answer)
    }

    pub fn search(&self, id: Id, name: Option<&str>, year: Option<i32>) -> Result<Value> {
        let name = name.map(str::trim).filter(|n| !n.is_empty()).ok_or_else(|| Error::invalid("Enter a name to search for."))?;
        if text::len16(name) > 200 || name.chars().any(char::is_control) {
            return Err(Error::invalid("The search must be at most 200 characters, without control characters."));
        }
        if year.is_some_and(|y| !(1800..=2200).contains(&y)) {
            return Err(Error::invalid("The year must be between 1800 and 2200."));
        }
        let c = self.require_owned(id)?;
        // By name, not by the present match or the marker.
        let query = json!({"SearchInfo": {"Name": name, "Year": year, "ProviderIds": {}}, "ItemId": c.id, "IncludeDisabledProviders": true});
        let answer = self.provider("POST", "/Items/RemoteSearch/BoxSet", &query)?;
        let found: Vec<Value> = serde_json::from_slice(&answer).map_err(|e| unavailable(format!("The search result could not be read: {e}")))?;
        let result = |r: Value| {
            let ids: Map<String, Value> = r["ProviderIds"].as_object().into_iter().flatten().filter(|(k, v)| !k.eq_ignore_ascii_case(MARKER) && v.as_str().is_some_and(|v| !v.trim().is_empty())).map(|(k, v)| (k.clone(), v.clone())).collect();
            let mut m = json!({"ProviderIds": ids});
            for (to, from) in [("Name", "Name"), ("Year", "ProductionYear"), ("ImageUrl", "ImageUrl"), ("Overview", "Overview"), ("Provider", "SearchProviderName")] {
                if !r[from].is_null() {
                    m[to] = r[from].clone();
                }
            }
            (!ids.is_empty()).then_some(m)
        };
        Ok(found.into_iter().filter_map(result).collect())
    }

    fn provider(&self, method: &str, path: &str, body: &Value) -> Result<Vec<u8>> {
        let failed = |e: Error| Error::new(ErrorKind::External, format!("The metadata provider could not be asked. {}", e.message));
        self.collections.write(method, path, Some(("application/json", &serde_json::to_vec(body).unwrap_or_default()))).map_err(failed)
    }

    /// Fills the collection from a provider's record, as the server's Identify does. Name and marker stay the franchise's.
    pub fn apply(&self, id: Id, found: Option<Match>, replace_images: bool) -> Result<Value> {
        let found = checked(found)?;
        let c = self.require_owned(id)?;
        let kept: Texts = [MARKER, TVDB_LIST].iter().filter_map(|k| Some((k.to_string(), c.provider(k)?.to_owned()))).collect();
        let mut ids = kept.clone();
        ids.extend(found.provider_ids.clone());
        self.forget_copies(id, &c)?;
        // A locked item is skipped by every provider.
        let set = |lock: bool| {
            let (ids, name) = (ids.clone(), c.name.clone());
            move |item: &mut Map<String, Value>| {
                item.insert("LockData".into(), json!(lock));
                item.insert("LockedFields".into(), json!(["Name"]));
                item.insert("ProviderIds".into(), json!(ids));
                item.insert("Name".into(), json!(name));
            }
        };
        self.collections.edit(c.id, set(false))?;
        let result = json!({"Name": found.name, "ProductionYear": found.year, "ImageUrl": found.image_url, "Overview": found.overview, "SearchProviderName": found.provider, "ProviderIds": ids});
        let applied = self.provider("POST", &format!("/Items/RemoteSearch/Apply/{}?replaceAllImages={replace_images}", c.id), &result);
        // Whatever the refresh did: without its marker the collection would no longer be the franchise's.
        let keep = kept;
        self.collections.edit(c.id, |item| {
            let ids = item.entry("ProviderIds").or_insert_with(|| json!({}));
            keep.iter().for_each(|(k, v)| ids[k] = json!(v));
            item.insert("Name".into(), json!(c.name));
        })?;
        applied?;
        let _ = self.sync_images(id); // where the match brought no image, the franchise's own goes back
        self.metadata(id)
    }

    /// The same record again.
    pub fn refresh(&self, id: Id) -> Result<Value> {
        let c = self.require_owned(id)?;
        let provider_ids: Texts = external(&c);
        if provider_ids.is_empty() {
            return Err(Error::new(ErrorKind::Conflict, "The collection has no metadata match to refresh; find a match first."));
        }
        self.apply(id, Some(Match { provider_ids, ..Match::default() }), false)
    }

    pub fn forget(&self, id: Id) -> Result<Value> {
        let c = self.require_owned(id)?;
        self.collections.edit(c.id, |item| {
            item.insert("LockData".into(), json!(true));
            item.insert("Overview".into(), json!(""));
            item.insert("ProviderIds".into(), json!({ MARKER: id }));
        })?;
        for (slot, path) in [(Slot::Poster, "Primary"), (Slot::Backdrop, "Backdrop")] {
            if c.images.tag(slot).is_some() {
                self.collections.write("DELETE", &format!("/Items/{}/Images/{path}", c.id), None)?;
            }
        }
        let _ = self.sync_images(id);
        self.metadata(id)
    }

    // The plugin's copies would keep a provider's images out.
    fn forget_copies(&self, id: Id, c: &Collection) -> Result<()> {
        let mut all = self.copies()?;
        let copies = all.remove(&id).unwrap_or_default();
        for (slot, path) in [(Slot::Poster, "Primary"), (Slot::Backdrop, "Backdrop")] {
            if self.is_copy(c, slot, &copies)? {
                self.collections.write("DELETE", &format!("/Items/{}/Images/{path}", c.id), None)?;
            }
        }
        self.repository.put_json(COPIES, &all)
    }

    pub fn set_tvdb_list(&self, id: Id, list: Option<&str>) -> Result<Value> {
        let list = list.map(str::trim).filter(|l| !l.is_empty());
        if list.is_some_and(|l| !is_list(l)) {
            return Err(Error::invalid("A TheTVDB list ID is a number."));
        }
        if list.is_some() && !self.has_tvdb()? {
            return Err(Error::new(ErrorKind::Conflict, "The TheTVDB plugin is not installed or not running."));
        }
        let c = self.require_owned(id)?;
        self.collections.edit(c.id, |item| {
            if let Some(ids) = item.entry("ProviderIds").or_insert_with(|| json!({})).as_object_mut() {
                ids.retain(|k, _| !k.eq_ignore_ascii_case(TVDB_LIST));
                ids.extend(list.map(|l| (TVDB_LIST.to_owned(), json!(l))));
            }
        })?;
        self.metadata(id)
    }

    /// For a new franchise: the TMDB collection that more than half of its films, and at least two, belong to.
    pub fn match_new(&self, id: Id) -> Result<()> {
        let status = self.metadata(id)?;
        if status["Available"] != true || status["ProviderIds"].as_object().is_some_and(|p| !p.is_empty()) {
            return Ok(());
        }
        let best = &self.suggestions(id)?["Tmdb"][0];
        let n = |k: &str| best[k].as_u64().unwrap_or(0);
        if n("Members") >= 2 && n("Members") * 2 > n("Movies") {
            let provider_ids = Texts::from([("Tmdb".into(), best["Id"].as_str().unwrap_or_default().into())]);
            self.apply(id, Some(Match { provider_ids, provider: Some("TheMovieDb".into()), ..Match::default() }), true)?;
        }
        Ok(())
    }
}

fn is_list(id: &str) -> bool {
    (1..=12).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

fn external(c: &Collection) -> Texts {
    c.provider_ids.iter().filter(|(k, v)| !k.eq_ignore_ascii_case(MARKER) && !k.eq_ignore_ascii_case(TVDB_LIST) && !v.trim().is_empty()).map(|(k, v)| (k.clone(), v.clone())).collect()
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Match {
    name: Option<String>,
    year: Option<i32>,
    image_url: Option<String>,
    overview: Option<String>,
    provider_ids: Texts,
    provider: Option<String>,
}

fn checked(found: Option<Match>) -> Result<Match> {
    let found = found.ok_or_else(|| Error::invalid("Choose a search result."))?;
    let mut ids = Texts::new();
    for (key, value) in &found.provider_ids {
        if key.eq_ignore_ascii_case(MARKER) {
            return Err(Error::invalid("The franchise's own ID cannot be part of a match."));
        }
        if value.trim().is_empty() || key.eq_ignore_ascii_case(TVDB_LIST) {
            continue; // the TheTVDB list is saved on its own
        }
        let valid = (1..=40).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b));
        if !valid || text::len16(value) > 100 || value.chars().any(char::is_control) {
            return Err(Error::invalid("The match has an invalid provider ID."));
        }
        ids.insert(key.clone(), value.trim().into());
    }
    if ids.is_empty() {
        return Err(Error::invalid("The match has no provider ID."));
    }
    if ids.len() > 10 {
        return Err(Error::invalid("The match has too many provider IDs."));
    }
    let short = |t: Option<String>, max| t.filter(|t| !t.trim().is_empty()).map(|t| text::clip(&t, max).to_owned());
    Ok(Match {
        name: short(found.name, 300),
        year: found.year.filter(|y| (1800..=2200).contains(y)),
        image_url: found.image_url.filter(|u| u.len() <= 2000 && (u.starts_with("https://") || u.starts_with("http://"))),
        overview: short(found.overview, 20000),
        provider_ids: ids,
        provider: found.provider.filter(|p| p.len() <= 100 && !p.chars().any(char::is_control)),
    })
}

/// The images of items, whoever may see them.
pub fn images_of(fetch: &dyn Fetch, ids: &[Id]) -> Result<HashMap<Id, Images>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Row {
        id: Id,
        #[serde(flatten)]
        images: Images,
    }
    let mut found = HashMap::new();
    for some in ids.chunks(200) {
        let path = format!("/Items?ids={}&enableUserData=false&collapseBoxSetItems=false", crate::join(some));
        found.extend(rows::<Row>(fetch, &path)?.into_iter().map(|r| (r.id, r.images)));
    }
    Ok(found)
}
