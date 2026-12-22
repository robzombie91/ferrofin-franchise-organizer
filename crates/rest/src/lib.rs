//! The library as one user sees it, read through the server's own REST API with an administrator's API key.
//!
//! The key sees everything, and `userId` does not always narrow that. On Ferrofin 1.6.0, `/Items?ids=` and
//! `/Items?parentId=` return items the named user may not open. So nothing is shown because a request carried a user id. An
//! item must first be PROVEN visible by a request that does apply the user's access:
//!
//! * `/Items?userId=&recursive=true&includeItemTypes=Series,Movie` (no ids, no parent) and `/Items/{id}?userId=`,
//! * `/Shows/{id}/Episodes?userId=` and `/Shows/{id}/Seasons?userId=`, only for a series already proven visible.
//!
//! [`UserLibrary::describe`], the only call that asks for items by id, drops every id that is not proven.

mod admin;
pub mod api;
mod artwork;
mod collections;
mod community;
mod store;

use franchise_core::browse::{Item, Label, Library, TimelineCache};
use franchise_core::dates::{FactSource, Facts};
use franchise_core::edit::Access;
use franchise_core::model::{Franchise, MediaKind, MediaRef};
use franchise_core::resolve::{resolve, Identities, MediaItem, Resolution, IDENTITY_PROVIDERS};
use franchise_core::settings::DisplayLibrary;
use franchise_core::timeline::{EpisodeKey, SeasonInfo};
use franchise_core::{Date, Error, ErrorKind, Id, Result};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::Value;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub type Reply = std::result::Result<(u16, Vec<u8>), String>;

/// How the server and the internet are reached.
pub trait Fetch {
    /// Asks the server itself, for a path with its query. The transport adds the address and the key. `body`: type and bytes.
    fn send(&self, method: &str, path: &str, body: Option<(&str, &[u8])>) -> Reply;
    /// A file from a public address, without the key.
    fn download(&self, url: &str) -> Reply;

    fn get(&self, path: &str) -> Reply {
        self.send("GET", path, None)
    }
}

/// Everything cached is dropped after this long, in case an event was missed.
const MAX_AGE: Duration = Duration::from_secs(10 * 60);
/// Episodes held over all users, about 200 bytes each. The guest has 128 MiB.
const MAX_CACHED_EPISODES: usize = 200_000;
const IDS_PER_REQUEST: usize = 500;
const EPISODES_PER_REQUEST: usize = 5000;
/// Without the last one, a request with no user gets a collection in place of the series and films in it.
const NO_EXTRAS: &str = "enableUserData=false&enableImages=false&collapseBoxSetItems=false";
/// The fields the C# plugin asks for with every item it shows.
const FIELDS: &str = "fields=Overview,PrimaryImageAspectRatio,ProviderIds";

fn unavailable(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::Unavailable, message)
}

/// The parsed answer, or `None` for "not found".
fn get<T: DeserializeOwned>(fetch: &dyn Fetch, path: &str) -> Result<Option<T>> {
    let short = path.split('?').next().unwrap_or(path);
    let (status, body) = fetch.get(path).map_err(|e| unavailable(format!("The server's API could not be reached: {e}")))?;
    match status {
        200 => serde_json::from_slice(&body).map(Some).map_err(|e| unavailable(format!("The server's answer to {short} could not be read: {e}"))),
        404 => Ok(None),
        401 | 403 => Err(unavailable("The server refused the plugin's API key.")),
        s => Err(unavailable(format!("The server answered {s} to {short}."))),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Rows<T> {
    items: Vec<T>,
    #[serde(default)]
    total_record_count: usize,
}

fn rows<T: DeserializeOwned>(fetch: &dyn Fetch, path: &str) -> Result<Vec<T>> {
    get::<Rows<T>>(fetch, path)?.map(|r| r.items).ok_or_else(|| unavailable("The server's item list was not found."))
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct IdRow {
    id: Id,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct IdentityRow {
    id: Id,
    #[serde(rename = "Type")]
    kind: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    provider_ids: Option<BTreeMap<String, Option<String>>>,
    #[serde(default)]
    premiere_date: Option<Date>,
    #[serde(default)]
    series_id: Option<Id>,
    #[serde(default)]
    production_year: Option<i32>,
    #[serde(default)]
    location_type: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpisodeRow {
    id: Id,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    sort_name: Option<String>,
    #[serde(default)]
    season_id: Option<Id>,
    #[serde(default)]
    parent_index_number: Option<i32>,
    #[serde(default)]
    index_number: Option<i32>,
    #[serde(default)]
    index_number_end: Option<i32>,
    #[serde(default)]
    premiere_date: Option<Date>,
    #[serde(default)]
    location_type: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SeasonRow {
    id: Id,
    #[serde(default)]
    index_number: Option<i32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct UserRow {
    policy: Policy,
}

/// What decides which items a user may see.
#[derive(Deserialize, Hash)]
#[serde(rename_all = "PascalCase")]
struct Policy {
    #[serde(default)]
    is_disabled: bool,
    enable_all_folders: bool,
    #[serde(default)]
    enabled_folders: Vec<Id>,
    #[serde(default)]
    max_parental_rating: Option<i64>,
    #[serde(default)]
    max_parental_sub_rating: Option<i64>,
    #[serde(default)]
    blocked_tags: Vec<String>,
    #[serde(default)]
    allowed_tags: Vec<String>,
    #[serde(default)]
    block_unrated_items: Vec<String>,
    #[serde(default)]
    blocked_media_folders: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct Folder {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub item_id: Option<Id>,
    #[serde(default)]
    pub locations: Vec<String>,
}

fn is_virtual(location: Option<&str>) -> bool {
    location == Some("Virtual")
}

struct Identity {
    item: Rc<MediaItem>,
    date: Option<Date>,
    series: Option<Id>,
}

impl Identity {
    fn read(row: IdentityRow) -> Option<Self> {
        let kind = match row.kind.as_str() {
            "Series" => MediaKind::Series,
            "Movie" => MediaKind::Movie,
            "Episode" => MediaKind::Episode,
            _ => return None,
        };
        if is_virtual(row.location_type.as_deref()) {
            return None;
        }
        let known = |k: &str| IDENTITY_PROVIDERS.iter().find(|p| p.eq_ignore_ascii_case(k));
        let ids = row.provider_ids.unwrap_or_default().into_iter();
        let provider_ids = ids.filter_map(|(k, v)| Some((known(&k)?.to_string(), v.filter(|v| !v.trim().is_empty())?))).collect();
        let item = MediaItem { id: row.id, kind, name: row.name.unwrap_or_default(), path: row.path, provider_ids, year: row.production_year };
        Some(Self { item: Rc::new(item), date: row.premiere_date, series: row.series_id })
    }
}

/// Who the items are, for the whole server. Says nothing about who may see them.
#[derive(Default)]
struct Catalog {
    /// Every series and movie, then the episodes looked up since. `None`: no such item.
    items: RefCell<HashMap<Id, Option<Rc<Identity>>>>,
    /// Every episode, read only when an episode reference can no longer be followed by its id.
    episodes: OnceCell<Vec<Rc<Identity>>>,
    folders: OnceCell<Vec<Folder>>,
}

struct SeriesIndex {
    seasons: Rc<[SeasonInfo]>,
    episodes: Rc<[EpisodeKey]>,
    names: HashMap<Id, Box<str>>,
    /// File names, read only for the date report.
    files: OnceCell<HashMap<Id, String>>,
}

/// One user's view of the library, for one revision of it.
struct UserState {
    revision: String,
    since: Instant,
    policy: Policy,
    /// Items a request that applies the user's access has returned. Nothing else is ever described.
    proven: RefCell<HashSet<Id>>,
    /// Items checked one by one, and not visible.
    refused: RefCell<HashSet<Id>>,
    series: RefCell<HashMap<Id, Rc<SeriesIndex>>>,
    timelines: TimelineCache,
}

/// What is remembered between requests. Lives as long as the plugin's instance.
pub struct Cache {
    /// Tells revisions of this instance apart from those of an earlier one.
    instance: String,
    version: Cell<u64>,
    catalog: RefCell<Option<(u64, Instant, Rc<Catalog>)>>,
    users: RefCell<HashMap<Id, Rc<UserState>>>,
}

/// Sizes, for the health report.
#[derive(serde::Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct CacheInfo {
    pub library_version: u64,
    pub users: usize,
    pub episodes: usize,
}

impl Cache {
    pub fn new(instance: String) -> Self {
        Self { instance, version: Cell::new(0), catalog: RefCell::default(), users: RefCell::default() }
    }

    /// The library changed: everything read so far is out of date.
    pub fn library_changed(&self) {
        self.version.set(self.version.get() + 1);
        self.catalog.take();
        self.users.take();
    }

    pub fn info(&self) -> CacheInfo {
        let users = self.users.borrow();
        CacheInfo { library_version: self.version.get(), users: users.len(), episodes: users.values().map(|u| u.episodes()).sum() }
    }

    fn catalog(&self, fetch: &dyn Fetch) -> Result<Rc<Catalog>> {
        let version = self.version.get();
        if let Some((v, at, c)) = &*self.catalog.borrow() {
            if *v == version && at.elapsed() < MAX_AGE {
                return Ok(c.clone());
            }
        }
        let path = format!("/Items?recursive=true&includeItemTypes=Series,Movie&fields=Path,ProviderIds&{NO_EXTRAS}");
        let items = rows::<IdentityRow>(fetch, &path)?.into_iter().map(|r| (r.id, Identity::read(r).map(Rc::new))).collect();
        let catalog = Rc::new(Catalog { items: RefCell::new(items), ..Catalog::default() });
        *self.catalog.borrow_mut() = Some((version, Instant::now(), catalog.clone()));
        Ok(catalog)
    }

    /// The state of a user, new when the library or the user's access changed. The access is read on every request, because
    /// a change of it raises no event that reaches a plugin.
    fn user(&self, fetch: &dyn Fetch, user: Id) -> Result<Rc<UserState>> {
        let policy = get::<UserRow>(fetch, &format!("/Users/{user}"))?.map(|u| u.policy).filter(|p| !p.is_disabled).ok_or_else(Error::not_found)?;
        let mut hash = DefaultHasher::new();
        policy.hash(&mut hash);
        let revision = format!("{}{}.{:012x}", self.instance, self.version.get(), hash.finish() >> 16);
        if let Some(known) = self.users.borrow().get(&user).filter(|u| u.revision == revision && u.since.elapsed() < MAX_AGE) {
            return Ok(known.clone());
        }
        let path = format!("/Items?userId={user}&recursive=true&includeItemTypes=Series,Movie&{NO_EXTRAS}");
        let proven = rows::<IdRow>(fetch, &path)?.into_iter().map(|r| r.id).collect();
        let state = Rc::new(UserState {
            revision,
            since: Instant::now(),
            policy,
            proven: RefCell::new(proven),
            refused: RefCell::default(),
            series: RefCell::default(),
            timelines: TimelineCache::default(),
        });
        let mut users = self.users.borrow_mut();
        if users.values().map(|u| u.episodes()).sum::<usize>() > MAX_CACHED_EPISODES {
            users.clear();
        }
        users.insert(user, state.clone());
        Ok(state)
    }
}

impl UserState {
    fn episodes(&self) -> usize {
        self.series.borrow().values().map(|s| s.episodes.len()).sum()
    }
}

/// Server-wide lookups for the resolver.
#[derive(Clone)]
pub struct Lookup<'a> {
    fetch: &'a dyn Fetch,
    catalog: Rc<Catalog>,
}

impl<'a> Lookup<'a> {
    pub fn new(cache: &Cache, fetch: &'a dyn Fetch) -> Result<Self> {
        Ok(Self { fetch, catalog: cache.catalog(fetch)? })
    }

    pub fn resolve(&self, reference: &MediaRef) -> Result<Resolution> {
        resolve(self, reference)
    }

    /// Looks up the episodes a franchise names on its own, in one request instead of one each.
    pub fn prefetch(&self, doc: &Franchise) -> Result<()> {
        let episodes = doc.sources.iter().map(|s| &s.reference).filter(|r| r.kind == MediaKind::Episode && !r.last_item_id.is_empty());
        let wanted: Vec<Id> = episodes.map(|r| r.last_item_id).filter(|id| !self.catalog.items.borrow().contains_key(id)).collect();
        for ids in wanted.chunks(IDS_PER_REQUEST) {
            self.look_up(ids)?;
        }
        Ok(())
    }

    fn look_up(&self, ids: &[Id]) -> Result<()> {
        let found = rows::<IdentityRow>(self.fetch, &format!("/Items?ids={}&fields=Path,ProviderIds&{NO_EXTRAS}", join(ids)))?;
        let mut items = self.catalog.items.borrow_mut();
        items.extend(ids.iter().map(|id| (*id, None)));
        items.extend(found.into_iter().map(|r| (r.id, Identity::read(r).map(Rc::new))));
        Ok(())
    }

    fn identity(&self, id: Id) -> Result<Option<Rc<Identity>>> {
        if !self.catalog.items.borrow().contains_key(&id) {
            self.look_up(&[id])?;
        }
        Ok(self.catalog.items.borrow().get(&id).cloned().flatten())
    }

    /// An item by id, asked for again if it was not there before: it may be new.
    pub fn fresh(&self, id: Id) -> Result<Option<Rc<MediaItem>>> {
        if id.is_empty() {
            return Ok(None);
        }
        if self.identity(id)?.is_none() {
            self.look_up(&[id])?;
        }
        Ok(self.identity(id)?.map(|i| i.item.clone()))
    }

    pub(crate) fn folders(&self) -> Result<&[Folder]> {
        if self.catalog.folders.get().is_none() {
            let folders = get::<Vec<Folder>>(self.fetch, "/Library/VirtualFolders")?.unwrap_or_default();
            let _ = self.catalog.folders.set(folders);
        }
        Ok(self.catalog.folders.get().map_or(&[], Vec::as_slice))
    }

    /// The libraries that were chosen, as they are now: by id, else (one was renamed) by the same media paths.
    pub(crate) fn placed(&self, chosen: &[DisplayLibrary]) -> Result<Vec<Id>> {
        let folders = self.folders()?;
        let sorted = |l: &[String]| {
            let mut l = l.to_vec();
            l.sort();
            l
        };
        let mut found = Vec::new();
        for c in chosen {
            let paths = c.locations.as_deref().unwrap_or_default();
            let same = |f: &&Folder| !paths.is_empty() && sorted(&f.locations) == sorted(paths);
            let now = folders.iter().find(|f| f.item_id == Some(c.id)).or_else(|| folders.iter().find(same));
            found.extend(now.and_then(|f| f.item_id).filter(|i| !found.contains(i)));
        }
        Ok(found)
    }

    fn all(&self, kind: MediaKind, wanted: impl Fn(&MediaItem) -> bool) -> Result<Vec<Rc<MediaItem>>> {
        if kind != MediaKind::Episode {
            let items = self.catalog.items.borrow();
            return Ok(items.values().flatten().map(|i| &i.item).filter(|i| i.kind == kind && wanted(i)).cloned().collect());
        }
        if self.catalog.episodes.get().is_none() {
            // The API has no search by provider id or path, so every episode is read, once per library version.
            let mut all = Vec::new();
            loop {
                let path = format!("/Items?recursive=true&includeItemTypes=Episode&fields=Path,ProviderIds&{NO_EXTRAS}&startIndex={}&limit={EPISODES_PER_REQUEST}", all.len());
                let page = get::<Rows<IdentityRow>>(self.fetch, &path)?.ok_or_else(|| unavailable("The server's episodes were not found."))?;
                let (read, total) = (page.items.len(), page.total_record_count);
                all.extend(page.items.into_iter().map(Identity::read));
                if read == 0 || all.len() >= total {
                    break;
                }
            }
            let _ = self.catalog.episodes.set(all.into_iter().flatten().map(Rc::new).collect());
        }
        let found: Vec<_> = self.catalog.episodes.get().into_iter().flatten().filter(|i| wanted(&i.item)).cloned().collect();
        self.catalog.items.borrow_mut().extend(found.iter().map(|i| (i.item.id, Some(i.clone()))));
        Ok(found.iter().map(|i| i.item.clone()).collect())
    }
}

impl Identities for Lookup<'_> {
    fn by_id(&self, _: MediaKind, id: Id) -> Result<Option<Rc<MediaItem>>> {
        Ok(self.identity(id)?.map(|i| i.item.clone()))
    }

    fn by_provider_ids(&self, kind: MediaKind, ids: &BTreeMap<String, String>) -> Result<Vec<Rc<MediaItem>>> {
        self.all(kind, |i| ids.iter().any(|(k, v)| i.provider_ids.iter().any(|(p, o)| p.eq_ignore_ascii_case(k) && o == v)))
    }

    fn by_path(&self, kind: MediaKind, path: &str) -> Result<Vec<Rc<MediaItem>>> {
        self.all(kind, |i| i.path.as_deref() == Some(path))
    }
}

fn join(ids: &[Id]) -> String {
    ids.iter().map(Id::to_string).collect::<Vec<_>>().join(",")
}

/// The library as one user sees it, for one request.
pub struct UserLibrary<'a> {
    lookup: Lookup<'a>,
    user: Id,
    state: Rc<UserState>,
}

impl<'a> UserLibrary<'a> {
    pub fn new(cache: &Cache, fetch: &'a dyn Fetch, user: Id) -> Result<Self> {
        let state = cache.user(fetch, user)?;
        Ok(Self { lookup: Lookup::new(cache, fetch)?, user, state })
    }

    pub fn prefetch(&self, doc: &Franchise) -> Result<()> {
        self.lookup.prefetch(doc)
    }

    pub fn timelines(&self) -> &TimelineCache {
        &self.state.timelines
    }

    /// Whether the user may see an item, by the server's own check. Episodes are proven by their series' list instead.
    pub fn can_see(&self, id: Id) -> Result<bool> {
        if self.state.proven.borrow().contains(&id) {
            return Ok(true);
        }
        if self.state.refused.borrow().contains(&id) {
            return Ok(false);
        }
        let seen = get::<IdRow>(self.lookup.fetch, &format!("/Items/{id}?userId={}", self.user))?.is_some_and(|r| r.id == id);
        if seen { &self.state.proven } else { &self.state.refused }.borrow_mut().insert(id);
        Ok(seen)
    }

    fn can_open(&self, library: &Id) -> bool {
        let policy = &self.state.policy;
        policy.enable_all_folders || policy.enabled_folders.contains(library)
    }

    /// The libraries that hold an item (by path) and that the user may open.
    pub fn libraries_of(&self, item: Id) -> Result<Vec<Id>> {
        let folders = self.lookup.folders()?;
        let Some(path) = self.lookup.identity(item)?.and_then(|i| i.item.path.clone()) else { return Ok(vec![]) };
        let holds = |l: &String| path.strip_prefix(l.trim_end_matches(['/', '\\'])).is_some_and(|rest| rest.starts_with(['/', '\\']));
        let holding = folders.iter().filter(|f| f.locations.iter().any(holds));
        Ok(holding.filter_map(|f| f.item_id).filter(|f| self.can_open(f)).collect())
    }

    /// Where an administrator placed a franchise's card, as far as the user may open it. `None` if none of the chosen
    /// libraries exists any more.
    pub fn placed(&self, chosen: &[DisplayLibrary]) -> Result<Option<Vec<Id>>> {
        let now = self.lookup.placed(chosen)?;
        Ok((!now.is_empty()).then(|| now.into_iter().filter(|f| self.can_open(f)).collect()))
    }

    /// Whether the user may see an item of any kind the franchises use.
    pub fn sees(&self, id: Id) -> Result<bool> {
        match self.lookup.identity(id)?.map(|i| (i.item.kind, i.series)) {
            // An episode is visible if the user's own list of its series has it.
            Some((MediaKind::Episode, Some(series))) => Ok(self.index(series)?.is_some_and(|i| i.names.contains_key(&id))),
            _ => self.can_see(id),
        }
    }

    // The seasons and episodes of a series the user may see; both requests apply the user's access.
    fn index(&self, series: Id) -> Result<Option<Rc<SeriesIndex>>> {
        if let Some(known) = self.state.series.borrow().get(&series) {
            return Ok(Some(known.clone()));
        }
        if !self.can_see(series)? {
            return Ok(None);
        }
        let of = |what: &str| format!("/Shows/{series}/{what}?userId={}&{NO_EXTRAS}", self.user);
        let Some(seasons) = get::<Rows<SeasonRow>>(self.lookup.fetch, &of("Seasons"))? else { return Ok(None) };
        let Some(episodes) = get::<Rows<EpisodeRow>>(self.lookup.fetch, &(of("Episodes") + "&isMissing=false&fields=SortName"))? else { return Ok(None) };
        let mut episodes = episodes.items;
        episodes.retain(|e| !is_virtual(e.location_type.as_deref()));
        // As the C# plugin asks for them: by season number, episode number, then name.
        episodes.sort_by(|a, b| {
            let key = |e: &EpisodeRow| (e.parent_index_number, e.index_number);
            key(a).cmp(&key(b)).then_with(|| a.sort_name.cmp(&b.sort_name)).then_with(|| a.id.cmp(&b.id))
        });
        let key = |e: &EpisodeRow| EpisodeKey {
            id: e.id,
            season_id: e.season_id.unwrap_or_default(),
            season: e.parent_index_number,
            episode: e.index_number,
            date: e.premiere_date,
            episode_end: e.index_number_end,
        };
        let index = Rc::new(SeriesIndex {
            seasons: seasons.items.iter().map(|s| SeasonInfo { id: s.id, number: s.index_number }).collect(),
            episodes: episodes.iter().map(key).collect(),
            names: episodes.into_iter().map(|e| (e.id, e.name.unwrap_or_default().into())).collect(),
            files: OnceCell::new(),
        });
        self.state.proven.borrow_mut().extend(index.episodes.iter().map(|e| e.id));
        self.state.series.borrow_mut().insert(series, index.clone());
        Ok(Some(index))
    }
}

impl Library for UserLibrary<'_> {
    fn visible(&self, reference: &MediaRef) -> Result<Option<Id>> {
        let resolution = self.lookup.resolve(reference)?;
        let Some(item) = resolution.item() else { return Ok(None) };
        let seen = self.sees(item.id)?;
        Ok(seen.then_some(item.id))
    }

    fn seasons(&self, series: Id) -> Result<Rc<[SeasonInfo]>> {
        Ok(self.index(series)?.map_or_else(|| Rc::from([]), |i| i.seasons.clone()))
    }

    fn season_items(&self, series: Id) -> Result<Vec<Item>> {
        if !self.can_see(series)? {
            return Ok(vec![]);
        }
        let seasons = get::<Rows<Value>>(self.lookup.fetch, &format!("/Shows/{series}/Seasons?userId={}&{FIELDS}", self.user))?;
        Ok(seasons.map(|s| s.items).unwrap_or_default().into_iter().filter_map(object).collect())
    }

    fn episodes(&self, series: Id) -> Result<Rc<[EpisodeKey]>> {
        Ok(self.index(series)?.map_or_else(|| Rc::from([]), |i| i.episodes.clone()))
    }

    fn date_of(&self, item: Id) -> Result<Option<Date>> {
        Ok(self.lookup.identity(item)?.and_then(|i| i.date))
    }

    fn describe(&self, ids: &[Id]) -> Result<Vec<Item>> {
        let proven: Vec<Id> = ids.iter().filter(|i| self.state.proven.borrow().contains(i)).copied().collect();
        let mut found: HashMap<Id, Item> = HashMap::new();
        for some in proven.chunks(IDS_PER_REQUEST) {
            let items = rows::<Value>(self.lookup.fetch, &format!("/Items?ids={}&userId={}&collapseBoxSetItems=false&{FIELDS}", join(some), self.user))?;
            found.extend(items.into_iter().filter_map(object).map(|i| (i.id(), i)));
        }
        Ok(proven.iter().filter_map(|i| found.remove(i)).collect())
    }

    fn labels(&self, ids: &[Id]) -> Result<HashMap<Id, Label>> {
        let mut labels = HashMap::new();
        for (series, index) in self.state.series.borrow().iter() {
            let name = self.lookup.identity(*series)?.map(|s| s.item.name.clone());
            let label = |i: &Id| Some((*i, Label { name: index.names.get(i)?.to_string(), series: name.clone(), kind: "Episode".into() }));
            labels.extend(ids.iter().filter_map(label));
        }
        for id in ids {
            if labels.contains_key(id) || !self.state.proven.borrow().contains(id) {
                continue;
            }
            if let Some(i) = self.lookup.identity(*id)? {
                labels.insert(*id, Label { name: i.item.name.clone(), series: None, kind: format!("{:?}", i.item.kind) });
            }
        }
        Ok(labels)
    }

    fn revision(&self) -> Result<String> {
        Ok(self.state.revision.clone())
    }

    fn user(&self) -> Id {
        self.user
    }
}

impl FactSource for UserLibrary<'_> {
    fn facts(&self, ids: &[Id]) -> Result<HashMap<Id, Facts>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Row {
            id: Id,
            #[serde(default)]
            path: Option<String>,
        }
        let file = |path: &str| path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned();
        let mut found = HashMap::new();
        let known: Vec<(Id, Rc<SeriesIndex>)> = self.state.series.borrow().iter().map(|(s, i)| (*s, i.clone())).collect();
        for (series, index) in known {
            let wanted: Vec<&EpisodeKey> = index.episodes.iter().filter(|e| ids.contains(&e.id)).collect();
            if wanted.is_empty() {
                continue;
            }
            if index.files.get().is_none() {
                let path = format!("/Shows/{series}/Episodes?userId={}&fields=Path&{NO_EXTRAS}", self.user);
                let rows = get::<Rows<Row>>(self.lookup.fetch, &path)?.map(|r| r.items).unwrap_or_default();
                let _ = index.files.set(rows.into_iter().filter_map(|r| Some((r.id, file(&r.path?)))).collect());
            }
            let series_name = self.lookup.identity(series)?.map(|s| s.item.name.clone());
            found.extend(wanted.into_iter().map(|e| {
                let facts = Facts {
                    name: index.names.get(&e.id).map(|n| n.to_string()).unwrap_or_default(),
                    series_name: series_name.clone(),
                    series_id: Some(series),
                    kind: "Episode".into(),
                    premiere: e.date,
                    file: index.files.get().and_then(|f| f.get(&e.id)).cloned(),
                    episode_end: e.episode_end,
                };
                (e.id, facts)
            }));
        }
        for id in ids {
            if found.contains_key(id) || !self.sees(*id)? {
                continue;
            }
            if let Some(i) = self.lookup.identity(*id)? {
                let series = i.series.map(|s| self.lookup.identity(s)).transpose()?.flatten();
                let kind = i.item.kind;
                let own = i.item.path.as_deref().filter(|_| kind != MediaKind::Series).map(file);
                found.insert(*id, Facts { name: i.item.name.clone(), series_name: series.map(|s| s.item.name.clone()), series_id: i.series, kind: format!("{kind:?}"), premiere: i.date, file: own, episode_end: None });
            }
        }
        Ok(found)
    }
}

/// Who administers: a user with their own view of the library, or an API key, which sees everything.
pub struct Viewer<'a> {
    pub lookup: Lookup<'a>,
    pub library: Option<UserLibrary<'a>>,
}

impl<'a> Viewer<'a> {
    pub fn new(cache: &Cache, fetch: &'a dyn Fetch, user: Option<Id>) -> Result<Self> {
        let library = user.map(|u| UserLibrary::new(cache, fetch, u)).transpose()?;
        let lookup = library.as_ref().map_or_else(|| Lookup::new(cache, fetch), |l| Ok(l.lookup.clone()))?;
        Ok(Self { lookup, library })
    }
}

impl Identities for Viewer<'_> {
    fn by_id(&self, kind: MediaKind, id: Id) -> Result<Option<Rc<MediaItem>>> {
        self.lookup.by_id(kind, id)
    }

    fn by_provider_ids(&self, kind: MediaKind, ids: &BTreeMap<String, String>) -> Result<Vec<Rc<MediaItem>>> {
        self.lookup.by_provider_ids(kind, ids)
    }

    fn by_path(&self, kind: MediaKind, path: &str) -> Result<Vec<Rc<MediaItem>>> {
        self.lookup.by_path(kind, path)
    }
}

impl Access for Viewer<'_> {
    fn get(&self, id: Id) -> Result<Option<Rc<MediaItem>>> {
        self.lookup.fresh(id)
    }

    fn can_see(&self, id: Id) -> Result<bool> {
        self.lookup.fresh(id)?;
        self.library.as_ref().map_or(Ok(true), |l| l.sees(id))
    }
}

fn object(v: Value) -> Option<Item> {
    if let Value::Object(o) = v { Some(Item(o)) } else { None }
}
