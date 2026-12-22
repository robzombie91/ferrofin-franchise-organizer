//! Turns a franchise view into sections, a timeline, an outline and "next up" for one user, with the JSON shapes of the C#
//! plugin's API. The library's hierarchy is not used for placement; only visibility is.

use crate::model::*;
use crate::timeline::*;
use crate::{Date, Error, ErrorKind, Id, Result};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const MAX_LIMIT: usize = 200;
const MAX_CACHED_TIMELINES: usize = 32;
const TIMELINE_AGE: Duration = Duration::from_secs(5 * 60);

/// An item exactly as the server's API returned it, with the user's data.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(transparent)]
pub struct Item(pub Map<String, Value>);

impl Item {
    pub fn id(&self) -> Id {
        self.0.get("Id").and_then(Value::as_str).and_then(|s| s.parse().ok()).unwrap_or_default()
    }

    pub fn name(&self) -> Option<&str> {
        self.0.get("Name")?.as_str()
    }

    pub fn index_number(&self) -> Option<i32> {
        self.0.get("IndexNumber")?.as_i64()?.try_into().ok()
    }

    pub fn played(&self) -> bool {
        self.0.get("UserData").is_some_and(|d| d["Played"] == true)
    }

    pub fn has_primary_image(&self) -> bool {
        self.0.get("ImageTags").is_some_and(|t| t["Primary"].is_string())
    }

    pub fn has_backdrop(&self) -> bool {
        self.0.get("BackdropImageTags").and_then(Value::as_array).is_some_and(|t| !t.is_empty())
    }

    pub fn overview(&self) -> Option<&str> {
        self.0.get("Overview")?.as_str().filter(|s| !s.trim().is_empty())
    }
}

/// Name, series name (episodes) and kind of an item, for searching.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub name: String,
    pub series: Option<String>,
    pub kind: String,
}

/// The library as ONE user sees it. Implementations are bound to that user and never return anything they may not see.
pub trait Library {
    /// The item a reference resolves to, if the user may see it.
    fn visible(&self, reference: &MediaRef) -> Result<Option<Id>>;
    /// Every season of a visible series, in Jellyfin's order. Empty if it is not visible. May be cached.
    fn seasons(&self, series: Id) -> Result<Rc<[SeasonInfo]>>;
    /// The same seasons as items with the user's data, read now.
    fn season_items(&self, series: Id) -> Result<Vec<Item>>;
    /// Every episode of a series the user can see, in Jellyfin's order. May be cached.
    fn episodes(&self, series: Id) -> Result<Rc<[EpisodeKey]>>;
    /// Premiere date of a visible movie or episode.
    fn date_of(&self, item: Id) -> Result<Option<Date>>;
    /// Items with the user's data, read now, in request order. Items the user cannot see are left out.
    fn describe(&self, ids: &[Id]) -> Result<Vec<Item>>;
    fn labels(&self, ids: &[Id]) -> Result<HashMap<Id, Label>>;
    /// Changes when episodes, seasons or series change and when the user's access changes.
    fn revision(&self) -> Result<String>;
    fn user(&self) -> Id;
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total_record_count: usize,
    pub start_index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct ViewSummary {
    pub id: Id,
    pub name: String,
    pub presentation: Presentation,
    pub is_default: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SectionKind {
    Series,
    Season,
    Item,
    Group,
}

/// One section. Names, artwork and numbers come from the library unless overridden.
#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Section {
    pub node_id: Id,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season_number: Option<i32>,
    pub kind: SectionKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<i32>,
    pub position: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<Category>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_kind: Option<GroupKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<Item>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode_count: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct TimelineEntry {
    pub index: usize,
    pub node_id: Id,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season_number: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode: Option<i32>,
    pub kind: EntryKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<Category>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<Date>,
    pub date_source: DateSource,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<Item>,
    /// Set by `next` only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section_node_id: Option<Id>,
    /// Set by `next` only, for manual order: the entry's position in its section's item list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section_index: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct OutlineEntry {
    pub index: usize,
    pub item_id: Id,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode: Option<i32>,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    pub section_node_id: Id,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Outline {
    pub entries: Vec<OutlineEntry>,
    pub total: usize,
    pub revision: String,
}

/// The visible timelines of stored views, by everything they depend on. Bounded and short-lived. No playback state.
#[derive(Default)]
pub struct TimelineCache(RefCell<HashMap<TimelineKey, (Instant, Rc<[Entry]>)>>);

type TimelineKey = (Id, Id, i64, Id, Order, String);

impl TimelineCache {
    fn get(&self, key: &TimelineKey) -> Option<Rc<[Entry]>> {
        self.0.borrow().get(key).filter(|(at, _)| at.elapsed() < TIMELINE_AGE).map(|(_, e)| e.clone())
    }

    fn put(&self, key: TimelineKey, entries: Rc<[Entry]>) {
        let mut map = self.0.borrow_mut();
        map.retain(|_, (at, _)| at.elapsed() < TIMELINE_AGE);
        while map.len() >= MAX_CACHED_TIMELINES {
            let Some(oldest) = map.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone()) else { break };
            map.remove(&oldest);
        }
        map.insert(key, (Instant::now(), entries));
    }

    pub fn len(&self) -> usize {
        self.0.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Forgets everything (a franchise was replaced or removed).
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

/// Everything of the library a view needs, loaded for one request.
#[derive(Default)]
pub struct Loaded {
    visible: HashMap<Id, Id>,
    seasons: HashMap<Id, Rc<[SeasonInfo]>>,
    episodes: HashMap<Id, Rc<[EpisodeKey]>>,
    dates: HashMap<Id, Date>,
}

impl TimelineSource for Loaded {
    fn visible_item(&self, source: Id) -> Option<Id> {
        self.visible.get(&source).copied()
    }

    fn seasons(&self, series: Id) -> &[SeasonInfo] {
        self.seasons.get(&series).map_or(&[], |s| s)
    }

    fn episodes(&self, series: Id) -> &[EpisodeKey] {
        self.episodes.get(&series).map_or(&[], |s| s)
    }

    fn date_of(&self, item: Id) -> Option<Date> {
        self.dates.get(&item).copied()
    }
}

/// Loads what the engine needs to know about a view, given the visible item of each source.
pub fn load(library: &impl Library, visible: &HashMap<Id, Id>, view: &View) -> Result<Loaded> {
    let mut loaded = Loaded { visible: visible.clone(), ..Loaded::default() };
    for node in view.all() {
        let series = match node {
            NodeRef::Group(_) => None,
            NodeRef::Item(i) => {
                if let Some(&item) = visible.get(&i.source_id) {
                    if let Some(date) = library.date_of(item)? {
                        loaded.dates.insert(item, date);
                    }
                }
                i.anchor.map(|a| a.source_id)
            }
            _ => node.source(),
        };
        if let Some(&item) = series.and_then(|s| visible.get(&s)).filter(|i| !loaded.episodes.contains_key(i)) {
            loaded.seasons.insert(item, library.seasons(item)?);
            loaded.episodes.insert(item, library.episodes(item)?);
        }
    }
    Ok(loaded)
}

/// One franchise as one user sees it. Creating it fails with "not found" when nothing of it is visible.
pub struct Browser<'a, L: Library> {
    library: &'a L,
    doc: &'a Franchise,
    cache: &'a TimelineCache,
    visible: HashMap<Id, Id>,
}

/// The visible item of every source of a franchise.
pub fn visible_sources(library: &impl Library, doc: &Franchise) -> Result<HashMap<Id, Id>> {
    let mut visible = HashMap::new();
    for source in &doc.sources {
        if let Some(item) = library.visible(&source.reference)? {
            visible.insert(source.id, item);
        }
    }
    Ok(visible)
}

/// The series and movies a franchise lists that the user can see, in source order. A series used only as an anchor's
/// target is not a member.
pub fn visible_members(library: &impl Library, doc: &Franchise) -> Result<Vec<Id>> {
    let listed: HashSet<Id> = doc.views.iter().flat_map(View::all).filter_map(|n| n.source()).collect();
    let mut members = Vec::new();
    for source in doc.sources.iter().filter(|s| s.reference.kind != MediaKind::Episode && listed.contains(&s.id)) {
        if let Some(item) = library.visible(&source.reference)?.filter(|i| !members.contains(i)) {
            members.push(item);
        }
    }
    Ok(members)
}

pub fn check_paging(start: i64, limit: i64) -> Result<(usize, usize)> {
    match (usize::try_from(start), usize::try_from(limit)) {
        (Ok(start), Ok(limit @ 1..=MAX_LIMIT)) => Ok((start, limit)),
        _ => Err(Error::new(ErrorKind::Invalid, format!("startIndex must be 0 or more and limit between 1 and {MAX_LIMIT}."))),
    }
}

fn page_of<T: Clone>(all: &[T], start: usize, limit: usize) -> &[T] {
    let start = start.min(all.len());
    &all[start..all.len().min(start + limit)]
}

impl<'a, L: Library> Browser<'a, L> {
    pub fn new(library: &'a L, doc: &'a Franchise, cache: &'a TimelineCache) -> Result<Self> {
        let visible = visible_sources(library, doc)?;
        // The same answer for "absent" and "nothing visible".
        if visible.is_empty() { Err(Error::not_found()) } else { Ok(Self { library, doc, cache, visible }) }
    }

    pub fn views(&self, include_hidden: bool) -> Vec<ViewSummary> {
        let shown = self.doc.views.iter().enumerate().filter(|(_, v)| include_hidden || !v.hidden);
        shown.map(|(i, v)| ViewSummary { id: v.id, name: v.name.clone(), presentation: v.presentation, is_default: i == 0 }).collect()
    }

    fn view(&self, id: Id) -> Result<&'a View> {
        self.doc.views.iter().find(|v| v.id == id).ok_or_else(Error::not_found)
    }

    /// The revision of what the user's pages are built from: the document and the state of the library for them.
    pub fn revision(&self) -> Result<String> {
        Ok(format!("d{}.{}", self.doc.revision, self.library.revision()?))
    }

    fn checked_revision(&self, if_revision: Option<&str>) -> Result<String> {
        let revision = self.revision()?;
        if if_revision.is_some_and(|r| r != revision) {
            return Err(Error::new(ErrorKind::PreconditionFailed, "The franchise or library changed since the first page was read. Start again from the first page."));
        }
        Ok(revision)
    }

    fn load(&self, view: &View) -> Result<Loaded> {
        load(self.library, &self.visible, view)
    }

    fn item_of(&self, source: Id) -> Option<Id> {
        self.visible.get(&source).copied()
    }

    /// A view's visible timeline, from the cache when nothing it depends on has changed.
    fn entries(&self, view: &View, order: Order) -> Result<Rc<[Entry]>> {
        let key = (self.library.user(), self.doc.id, self.doc.revision, view.id, order, self.library.revision()?);
        if let Some(hit) = self.cache.get(&key) {
            return Ok(hit);
        }
        let loaded = self.load(view)?;
        let entries: Rc<[Entry]> = ViewContext::new(view, &loaded).build(order).into();
        self.cache.put(key, entries.clone());
        Ok(entries)
    }

    fn order_of(view: &View, order: Option<Order>) -> Order {
        order.unwrap_or(match view.ordering {
            Ordering::Manual => Order::Manual,
            Ordering::Chronological => Order::Chronological,
        })
    }

    pub fn timeline(&self, view: Id, order: Option<Order>, start: usize, limit: usize, if_revision: Option<&str>) -> Result<Page<TimelineEntry>> {
        let view = self.view(view)?;
        let revision = self.checked_revision(if_revision)?;
        let entries = self.entries(view, Self::order_of(view, order))?;
        let mut items = self.described(view, &entries, start, limit)?;
        items.retain(|e| e.item.is_some());
        Ok(Page { items, total_record_count: entries.len(), start_index: start, revision: Some(revision) })
    }

    fn described(&self, view: &View, entries: &[Entry], start: usize, limit: usize) -> Result<Vec<TimelineEntry>> {
        let page = page_of(entries, start, limit);
        let ids: Vec<Id> = page.iter().map(|e| e.item_id).collect();
        let mut items: HashMap<Id, Item> = self.library.describe(&ids)?.into_iter().map(|i| (i.id(), i)).collect();
        let categories: HashMap<Id, Category> = view.items().map(|n| (n.id, n.category)).collect();
        let describe = |(i, e): (usize, &Entry)| TimelineEntry {
            index: start + i,
            node_id: e.node_id,
            season_number: e.season_key,
            episode: e.episode,
            kind: e.kind,
            category: categories.get(&e.node_id).copied().filter(|_| e.kind == EntryKind::Item),
            date: e.date,
            date_source: e.source,
            item: items.remove(&e.item_id),
            revision: None,
            section_node_id: Some(e.section_node_id),
            section_index: None,
        };
        Ok(page.iter().enumerate().map(describe).collect())
    }

    /// The timeline of a document that is not stored: nothing is cached, and entries without an item are left out.
    pub fn preview(&self, view: Id, order: Option<Order>, start: usize, limit: usize) -> Result<Page<TimelineEntry>> {
        let view = self.doc.views.iter().find(|v| v.id == view).unwrap_or(&self.doc.views[0]);
        let entries = self.fresh_entries(view, Self::order_of(view, order))?;
        let mut items = self.described(view, &entries, start, limit)?;
        items.retain(|e| e.item.is_some());
        Ok(Page { items, total_record_count: entries.len(), start_index: start, revision: Some(self.revision()?) })
    }

    pub fn fresh_entries(&self, view: &View, order: Order) -> Result<Vec<Entry>> {
        let loaded = self.load(view)?;
        Ok(ViewContext::new(view, &loaded).build(order))
    }

    /// The first entry the user has not played, in timeline order.
    pub fn next(&self, view: Id, order: Option<Order>) -> Result<Option<TimelineEntry>> {
        let view = self.view(view)?;
        let revision = self.revision()?;
        let order = Self::order_of(view, order);
        let entries = self.entries(view, order)?;
        // Growing batches: usually the first is enough, and a long watched stretch takes few requests.
        let (mut start, mut size) = (0, 100);
        while start < entries.len() {
            let found = self.described(view, &entries, start, size)?.into_iter().find(|e| e.item.as_ref().is_some_and(|i| !i.played()));
            if let Some(mut next) = found {
                let entry = &entries[next.index];
                let in_section = entry.kind == EntryKind::Episode || entry.section_node_id != entry.node_id;
                next.section_index = (order == Order::Manual && in_section).then(|| {
                    entries[..next.index].iter().filter(|e| (e.section_node_id, e.season_key) == (entry.section_node_id, entry.season_key)).count()
                });
                next.revision = Some(revision);
                return Ok(Some(next));
            }
            start += size;
            size = (size * 2).min(800);
        }
        Ok(None)
    }

    /// The whole timeline as names and numbers, for search and jump: the same entries and indexes as the pages.
    pub fn outline(&self, view: Id, order: Option<Order>) -> Result<Outline> {
        let view = self.view(view)?;
        let revision = self.revision()?;
        let entries = self.entries(view, Self::order_of(view, order))?;
        let ids: Vec<Id> = entries.iter().map(|e| e.item_id).collect();
        let labels = self.library.labels(&ids)?;
        let mut names: HashMap<(Id, Option<i32>), Option<String>> = HashMap::new();
        for s in self.build_sections(view, true)? {
            names.entry((s.node_id, s.season_number)).or_insert(s.name);
        }
        let name = |node, season| names.get(&(node, season)).cloned().flatten();
        let categories: HashMap<Id, Category> = view.items().map(|n| (n.id, n.category)).collect();
        let entries: Vec<OutlineEntry> = entries
            .iter()
            .enumerate()
            .map(|(index, e)| {
                let label = labels.get(&e.item_id);
                let episode = e.kind == EntryKind::Episode;
                OutlineEntry {
                    index,
                    item_id: e.item_id,
                    name: label.map(|l| l.name.clone()).unwrap_or_default(),
                    series: label.and_then(|l| l.series.clone()),
                    season: e.season_key.filter(|_| episode),
                    episode: e.episode.filter(|_| episode),
                    kind: if episode { "Episode".into() } else { categories.get(&e.node_id).map_or_else(|| "Item".into(), |c| format!("{c:?}")) },
                    section: name(e.section_node_id, e.season_key).or_else(|| name(e.section_node_id, None)).or_else(|| name(e.node_id, None)),
                    section_node_id: e.section_node_id,
                }
            })
            .collect();
        Ok(Outline { total: entries.len(), entries, revision })
    }

    /// The sections of a view. Flat lists every season of every series directly.
    pub fn sections(&self, view: Id, flat: Option<bool>, start: usize, limit: usize, if_revision: Option<&str>) -> Result<Page<Section>> {
        let view = self.view(view)?;
        let revision = self.checked_revision(if_revision)?;
        let all = self.build_sections(view, flat.unwrap_or(view.presentation == Presentation::Flat))?;
        let total_record_count = all.len();
        Ok(Page { items: all.into_iter().skip(start).take(limit).collect(), total_record_count, start_index: start, revision: Some(revision) })
    }

    /// What a section holds: episodes of a season, the seasons of a series, an item, or a group's items.
    pub fn items(&self, view: Id, node_id: Id, season: Option<i32>, start: usize, limit: usize) -> Result<Page<Item>> {
        let view = self.view(view)?;
        let node = view.all().find(|n| n.id() == node_id).ok_or_else(Error::not_found)?;
        let loaded = self.load(view)?;
        let ctx = ViewContext::new(view, &loaded);
        if ctx.is_hidden(node_id, season) {
            return Err(Error::not_found());
        }
        let visible = |source| self.item_of(source).ok_or_else(Error::not_found);
        let ids: Vec<Id> = match node {
            NodeRef::Series(s) if season.is_none() => {
                let all = self.library.season_items(visible(s.source_id)?)?;
                return Ok(Page { total_record_count: all.len(), items: all.into_iter().skip(start).take(limit).collect(), start_index: start, revision: None });
            }
            NodeRef::Series(_) | NodeRef::Season(_) => {
                let (key, ranged) = match node {
                    NodeRef::Season(s) => (s.season_number, s.is_ranged()),
                    _ => (season.unwrap_or_default(), false),
                };
                // A season with anchored items, hidden episodes or a range is listed from the engine, so that the listing, the
                // timeline and the play queue agree; any other in the library's own order.
                let anchored = view.items().any(|n| n.anchor.is_some_and(|a| a.season == key) && ctx.host(n).is_some_and(|(_, h)| h.id() == node_id));
                let trimmed = view.entry_overrides.iter().any(|o| o.hidden && o.key.node_id == node_id && o.key.season == Some(key));
                if ranged || anchored || trimmed {
                    self.entries(view, Order::Manual)?.iter().filter(|e| e.section_node_id == node_id && e.season_key == Some(key)).map(|e| e.item_id).collect()
                } else {
                    let series = visible(node.source().unwrap_or_default())?;
                    let (season_id, _) = season_keys(loaded.seasons(series)).into_iter().find(|(_, k)| *k == key).ok_or_else(Error::not_found)?;
                    let in_season = |e: &&EpisodeKey| if key >= 0 { e.season == Some(key) } else { e.season_id == season_id };
                    loaded.episodes(series).iter().filter(in_season).map(|e| e.id).collect()
                }
            }
            NodeRef::Item(i) if !ctx.is_duplicate(i) => vec![visible(i.source_id)?],
            NodeRef::Item(_) => return Err(Error::not_found()),
            NodeRef::Group(g) => {
                let ids: Vec<Id> = g.children.iter().filter(|c| !ctx.is_hidden(c.id, None) && !ctx.is_duplicate(c)).filter_map(|c| self.item_of(c.source_id)).collect();
                if ids.is_empty() {
                    return Err(Error::not_found());
                }
                ids
            }
        };
        Ok(Page { items: self.library.describe(page_of(&ids, start, limit))?, total_record_count: ids.len(), start_index: start, revision: None })
    }

    // Order: sort position, then the node's place in the view, then the season.
    fn build_sections(&self, view: &View, flat: bool) -> Result<Vec<Section>> {
        let loaded = self.load(view)?;
        let ctx = ViewContext::new(view, &loaded);
        let entries = self.entries(view, Order::Manual)?;
        // Entries of each season section, and the episodes among them (the rest are anchored items).
        let mut counts: HashMap<(Id, Option<i32>), (usize, usize)> = HashMap::new();
        for e in entries.iter().filter(|e| e.kind == EntryKind::Episode || e.section_node_id != e.node_id) {
            let n = counts.entry((e.section_node_id, e.season_key)).or_default();
            n.0 += 1;
            n.1 += usize::from(e.kind == EntryKind::Episode);
        }
        // The items of all entries are read in one request, and the seasons of a series once.
        let single = |n: &Node| match n {
            Node::Item(i) => (ctx.host(i).is_none() && !ctx.is_duplicate(i)).then(|| self.item_of(i.source_id))?,
            Node::Series(s) if !flat => self.item_of(s.source_id),
            _ => None,
        };
        let ids: Vec<Id> = view.nodes.iter().filter_map(single).collect();
        let items: HashMap<Id, Item> = if ids.is_empty() { HashMap::new() } else { self.library.describe(&ids)?.into_iter().map(|i| (i.id(), i)).collect() };
        let mut season_items: HashMap<Id, Vec<Item>> = HashMap::new();
        let mut found: Vec<(Section, usize, i64)> = Vec::new();

        for (index, node) in view.nodes.iter().enumerate() {
            let mut add = |season: Option<i32>, order: i32, kind, native: Option<Item>, extra: Extra| {
                if let Some(section) = section(&ctx, index, season, kind, native, extra) {
                    found.push((section, index, season_order(order)));
                }
            };
            match node {
                Node::Series(s) if flat => {
                    let Some(series) = self.item_of(s.source_id) else { continue };
                    for (key, native) in self.keyed(series, &mut season_items)? {
                        let (all, episodes) = counts.get(&(s.id, Some(key))).copied().unwrap_or_default();
                        let native = self.own(view, &entries, native, s.id, key, false)?;
                        add(Some(key), key, SectionKind::Season, Some(native), Extra { count: Some(all), episodes: Some(episodes), ..Extra::default() });
                    }
                }
                Node::Series(s) => {
                    if let Some(series) = self.item_of(s.source_id) {
                        add(None, 0, SectionKind::Series, items.get(&series).cloned(), Extra::default());
                    }
                }
                Node::Season(s) => {
                    let Some(series) = self.item_of(s.source_id) else { continue };
                    let Some((key, native)) = self.keyed(series, &mut season_items)?.into_iter().find(|(k, _)| *k == s.season_number) else { continue };
                    let (all, episodes) = counts.get(&(s.id, Some(key))).copied().unwrap_or_default();
                    let native = self.own(view, &entries, native, s.id, key, s.is_ranged())?;
                    add(None, 0, SectionKind::Season, Some(native), Extra { count: Some(all), episodes: Some(episodes), range: s.range_label(), ..Extra::default() });
                }
                // An anchored item sits in its host's section; a repeated one is shown only once.
                Node::Item(i) => {
                    if let Some(item) = single(node) {
                        add(None, 0, SectionKind::Item, items.get(&item).cloned(), Extra { category: Some(i.category), ..Extra::default() });
                    }
                }
                Node::Group(g) => {
                    let count = g.children.iter().filter(|c| self.item_of(c.source_id).is_some() && !ctx.is_hidden(c.id, None) && !ctx.is_duplicate(c)).count();
                    if count > 0 {
                        add(None, 0, SectionKind::Group, None, Extra { count: Some(count), group: Some(g), ..Extra::default() });
                    }
                }
            }
        }
        found.sort_by(|a, b| a.0.position.total_cmp(&b.0.position).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        Ok(found.into_iter().map(|f| f.0).collect())
    }

    fn keyed(&self, series: Id, cache: &mut HashMap<Id, Vec<Item>>) -> Result<Vec<(i32, Item)>> {
        if !cache.contains_key(&series) {
            cache.insert(series, self.library.season_items(series)?);
        }
        let items = &cache[&series];
        let infos: Vec<SeasonInfo> = items.iter().map(|i| SeasonInfo { id: i.id(), number: i.index_number() }).collect();
        Ok(season_keys(&infos).into_iter().map(|(_, k)| k).zip(items.iter().cloned()).collect())
    }

    // The library's season item counts the whole season. A section that shows only some of its episodes gets a copy whose
    // watched state describes its own, so its badge says how many of THESE are left.
    fn own(&self, view: &View, entries: &[Entry], mut native: Item, node: Id, season: i32, ranged: bool) -> Result<Item> {
        let trimmed = view.entry_overrides.iter().any(|o| o.hidden && o.key.node_id == node && o.key.season == Some(season));
        if (!ranged && !trimmed) || !native.0.get("UserData").is_some_and(Value::is_object) {
            return Ok(native);
        }
        let episodes: Vec<Id> = entries.iter().filter(|e| e.kind == EntryKind::Episode && e.section_node_id == node && e.season_key == Some(season)).map(|e| e.item_id).collect();
        let total = episodes.len();
        let unplayed = if total == 0 { 0 } else { self.library.describe(&episodes)?.iter().filter(|i| !i.played()).count() };
        let data = &mut native.0["UserData"];
        data["UnplayedItemCount"] = json!(unplayed);
        data["Played"] = json!(total > 0 && unplayed == 0);
        if total > 0 {
            data["PlayedPercentage"] = json!(100.0 * (total - unplayed) as f64 / total as f64);
        } else if let Some(d) = data.as_object_mut() {
            d.shift_remove("PlayedPercentage");
        }
        native.0.insert("ChildCount".into(), json!(total));
        Ok(native)
    }
}

#[derive(Default)]
struct Extra<'a> {
    category: Option<Category>,
    group: Option<&'a GroupNode>,
    count: Option<usize>,
    episodes: Option<usize>,
    range: Option<String>,
}

fn section(ctx: &ViewContext, index: usize, season: Option<i32>, kind: SectionKind, native: Option<Item>, extra: Extra) -> Option<Section> {
    let key = SectionKey { node_id: ctx.view.nodes[index].id(), season_number: season };
    if ctx.is_hidden(key.node_id, key.season_number) {
        return None;
    }
    let over = ctx.view.section_overrides.iter().find(|o| o.key == key);
    let own = native.as_ref().and_then(Item::name).map(str::to_owned).or_else(|| extra.group.map(|g| g.name.clone()));
    let shown = match extra.range {
        None => own.clone(),
        Some(range) => Some(format!("{} \u{b7} {range}", own.as_deref().unwrap_or(""))),
    };
    Some(Section {
        node_id: key.node_id,
        season_number: season,
        kind,
        name: over.and_then(|o| o.display_name.clone()).or(shown),
        native_name: own,
        number: over.and_then(|o| o.display_number).or_else(|| native.as_ref()?.index_number()),
        position: over.and_then(|o| o.position).map_or(index as f64, rank),
        category: extra.category,
        group_kind: extra.group.map(|g| g.kind),
        item_count: extra.count,
        item: native,
        episode_count: extra.episodes,
    })
}
