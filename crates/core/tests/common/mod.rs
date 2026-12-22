//! An in-memory library, as the C# tests' `Lib`, `FakeLibrary` and `FakeUserLibrary` together.
#![allow(dead_code)]

use franchise_core::browse::{Item, Label, Library};
use franchise_core::dates::{FactSource, Facts};
use franchise_core::edit::Access;
use franchise_core::model::*;
use franchise_core::resolve::{resolve, Identities, MediaItem};
use franchise_core::timeline::*;
use franchise_core::{Date, Id, Result};
use serde_json::json;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

thread_local!(static NEXT: Cell<u128> = const { Cell::new(0) });

/// A new id. Scrambled, so that ids carry no order of their own.
pub fn id() -> Id {
    NEXT.with(|n| {
        n.set(n.get() + 1);
        Id(n.get().wrapping_mul(0x9E37_79B9_7F4A_7C15_F39C_C060_5CED_C835))
    })
}

pub fn day(y: i64, m: i64, d: i64) -> Date {
    Date::ymd(y, m, d)
}

#[derive(Default)]
pub struct Lib {
    /// Source to item, for engine tests; the browser goes through references instead.
    pub sources: HashMap<Id, Id>,
    pub media: Vec<Rc<MediaItem>>,
    pub seasons: HashMap<Id, Vec<SeasonInfo>>,
    pub episodes: HashMap<Id, Vec<EpisodeKey>>,
    pub dates: HashMap<Id, Date>,
    pub names: HashMap<Id, String>,
    pub hidden: HashSet<Id>,
    pub played: HashSet<Id>,
    pub version: u32,
    pub files: HashMap<Id, String>,
    /// Items described, to see that only what is needed is read.
    pub described: RefCell<usize>,
}

pub struct Series {
    pub item: Id,
    pub source: Id,
    pub ids: HashMap<(Option<i32>, i32), Id>,
}

impl Series {
    pub fn ep(&self, season: i32, episode: i32) -> Id {
        self.ids[&(Some(season), episode)]
    }

    pub fn eps(&self, season: i32, episodes: std::ops::RangeInclusive<i32>) -> Vec<Id> {
        episodes.map(|e| self.ep(season, e)).collect()
    }
}

impl Lib {
    pub fn source(&mut self, item: Id) -> Id {
        let s = id();
        self.sources.insert(s, item);
        s
    }

    /// A series with the given episodes per season (no number: an unnumbered season), dated by the function.
    pub fn series(&mut self, seasons: &[(Option<i32>, i32)], date: impl Fn(Option<i32>, i32) -> Option<Date>) -> Series {
        self.named("Show", seasons, date)
    }

    pub fn named(&mut self, name: &str, seasons: &[(Option<i32>, i32)], date: impl Fn(Option<i32>, i32) -> Option<Date>) -> Series {
        let item = self.add(name, MediaKind::Series);
        let mut ids = HashMap::new();
        for &(number, count) in seasons {
            let season = SeasonInfo { id: id(), number };
            self.names.insert(season.id, number.map_or_else(|| "Season Unknown".into(), |n| format!("Season {n}")));
            self.seasons.entry(item).or_default().push(season);
            let list = self.episodes.entry(item).or_default();
            for e in 1..=count {
                let key = EpisodeKey { id: id(), season_id: season.id, season: number, episode: Some(e), date: date(number, e), episode_end: None };
                self.names.insert(key.id, format!("{name} S{}E{e}", number.unwrap_or(-1)));
                ids.insert((number, e), key.id);
                list.push(key);
            }
        }
        Series { item, source: self.source(item), ids }
    }

    pub fn add(&mut self, name: &str, kind: MediaKind) -> Id {
        let item = MediaItem { id: id(), kind, name: name.into(), path: Some(format!("/media/{name}")), provider_ids: BTreeMap::from([("Tvdb".into(), format!("{kind:?} {name}"))]), year: None };
        self.names.insert(item.id, name.into());
        self.media.push(Rc::new(item));
        self.media.last().unwrap().id
    }

    pub fn movie(&mut self, name: &str, date: Option<Date>) -> Id {
        let item = self.add(name, MediaKind::Movie);
        self.dates.extend(date.map(|d| (item, d)));
        item
    }

    pub fn episode_mut(&mut self, series: Id, episode: Id) -> &mut EpisodeKey {
        self.episodes.get_mut(&series).unwrap().iter_mut().find(|e| e.id == episode).unwrap()
    }

    pub fn remove(&mut self, series: Id, episode: Id) {
        self.episodes.get_mut(&series).unwrap().retain(|e| e.id != episode);
    }

    /// Another order of the same episodes, as if the library returned them differently.
    pub fn shuffle(&mut self, seed: u64) {
        for list in self.episodes.values_mut() {
            let mut x = seed;
            for i in (1..list.len()).rev() {
                x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                list.swap(i, (x >> 33) as usize % (i + 1));
            }
        }
    }

    /// A stored source for an item.
    pub fn stored(&self, source: Id) -> Source {
        let item = self.media.iter().find(|m| m.id == self.sources[&source]).unwrap();
        Source {
            id: source,
            reference: MediaRef { kind: item.kind, last_item_id: item.id, path: item.path.clone(), provider_ids: item.provider_ids.clone(), title: None, year: None },
        }
    }

    pub fn franchise(&self, views: Vec<View>) -> Franchise {
        let mut used = HashSet::new();
        let of = |n: NodeRef| [n.source(), if let NodeRef::Item(i) = n { i.anchor.map(|a| a.source_id) } else { None }];
        let sources = views.iter().flat_map(View::all).flat_map(of).flatten().filter(|s| used.insert(*s)).map(|s| self.stored(s)).collect();
        Franchise { schema_version: 4, id: id(), revision: 1, name: "F".into(), collection_id: None, sources, views }
    }
}

impl TimelineSource for Lib {
    fn visible_item(&self, source: Id) -> Option<Id> {
        self.sources.get(&source).copied().filter(|i| !self.hidden.contains(i))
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

impl Identities for Lib {
    fn by_id(&self, _: MediaKind, id: Id) -> Result<Option<Rc<MediaItem>>> {
        Ok(self.media.iter().find(|m| m.id == id).cloned())
    }
    fn by_provider_ids(&self, kind: MediaKind, ids: &BTreeMap<String, String>) -> Result<Vec<Rc<MediaItem>>> {
        let shares = |m: &MediaItem| ids.iter().any(|(k, v)| m.provider_ids.get(k) == Some(v));
        Ok(self.media.iter().filter(|m| m.kind == kind && shares(m)).cloned().collect())
    }
    fn by_path(&self, kind: MediaKind, path: &str) -> Result<Vec<Rc<MediaItem>>> {
        Ok(self.media.iter().filter(|m| m.kind == kind && m.path.as_deref() == Some(path)).cloned().collect())
    }
}

impl Access for Lib {
    fn get(&self, id: Id) -> Result<Option<Rc<MediaItem>>> {
        self.by_id(MediaKind::Series, id)
    }
    fn can_see(&self, id: Id) -> Result<bool> {
        Ok(!self.hidden.contains(&id) && self.names.contains_key(&id))
    }
}

impl FactSource for Lib {
    fn facts(&self, ids: &[Id]) -> Result<HashMap<Id, Facts>> {
        let fact = |id: &Id| {
            let series = self.episodes.iter().find(|(_, e)| e.iter().any(|e| e.id == *id)).map(|(s, _)| *s);
            let kind = if series.is_some() { "Episode" } else if self.episodes.contains_key(id) { "Series" } else { "Movie" };
            Facts { name: self.names[id].clone(), series_name: series.map(|s| self.names[&s].clone()), series_id: series, kind: kind.into(), premiere: self.dates.get(id).copied(), file: self.files.get(id).cloned(), episode_end: None }
        };
        Ok(ids.iter().filter(|i| !self.hidden.contains(i)).map(|i| (*i, fact(i))).collect())
    }
}

impl Library for Lib {
    fn visible(&self, reference: &MediaRef) -> Result<Option<Id>> {
        Ok(resolve(self, reference)?.item().map(|i| i.id).filter(|i| !self.hidden.contains(i)))
    }
    fn seasons(&self, series: Id) -> Result<Rc<[SeasonInfo]>> {
        Ok(TimelineSource::seasons(self, series).into())
    }
    fn season_items(&self, series: Id) -> Result<Vec<Item>> {
        let unplayed = |s: Id| TimelineSource::episodes(self, series).iter().filter(|e| e.season_id == s && !self.played.contains(&e.id)).count();
        let item = |s: &SeasonInfo| json!({"Id": s.id, "Name": self.names[&s.id], "Type": "Season", "IndexNumber": s.number, "ImageTags": {"Primary": "tag"}, "UserData": {"UnplayedItemCount": unplayed(s.id), "Played": false}});
        Ok(TimelineSource::seasons(self, series).iter().map(|s| Item(item(s).as_object().unwrap().clone())).collect())
    }
    fn episodes(&self, series: Id) -> Result<Rc<[EpisodeKey]>> {
        let visible: Vec<_> = TimelineSource::episodes(self, series).iter().filter(|e| !self.hidden.contains(&e.id)).copied().collect();
        Ok(visible.into())
    }
    fn date_of(&self, item: Id) -> Result<Option<Date>> {
        Ok(TimelineSource::date_of(self, item))
    }
    fn describe(&self, ids: &[Id]) -> Result<Vec<Item>> {
        *self.described.borrow_mut() += ids.len();
        let item = |i: &Id| json!({"Id": i, "Name": self.names.get(i), "UserData": {"Played": self.played.contains(i)}});
        Ok(ids.iter().filter(|i| !self.hidden.contains(i)).map(|i| Item(item(i).as_object().unwrap().clone())).collect())
    }
    fn labels(&self, ids: &[Id]) -> Result<HashMap<Id, Label>> {
        Ok(ids.iter().map(|i| (*i, Label { name: self.names[i].clone(), series: None, kind: "Episode".into() })).collect())
    }
    fn revision(&self) -> Result<String> {
        Ok(format!("{}.{}", self.version, self.hidden.len()))
    }
    fn user(&self) -> Id {
        Id(1)
    }
}

pub fn view(nodes: Vec<Node>) -> View {
    View { id: id(), name: "v".into(), presentation: Presentation::Flat, nodes, section_overrides: vec![], ordering: Ordering::Manual, entry_overrides: vec![], hidden: false }
}

pub fn series_node(source_id: Id) -> Node {
    Node::Series(SeriesNode { id: id(), source_id })
}

pub fn season(source_id: Id, season_number: i32, first_episode: Option<i32>, last_episode: Option<i32>) -> Node {
    Node::Season(SeasonNode { id: id(), source_id, season_number, first_episode, last_episode })
}

pub fn item_node(source_id: Id, anchor: Option<Anchor>) -> ItemNode {
    ItemNode { id: id(), source_id, category: Category::Other, anchor }
}

pub fn single(source_id: Id) -> Node {
    Node::Item(item_node(source_id, None))
}

pub fn anchored(source_id: Id, series: Id, season: i32, episode: i32, placement: Placement) -> Node {
    Node::Item(item_node(source_id, Some(Anchor { source_id: series, season, episode, placement })))
}

pub fn group(name: &str, children: Vec<ItemNode>) -> Node {
    Node::Group(GroupNode { id: id(), name: name.into(), kind: GroupKind::Category, children })
}

pub fn section_override(node: Id, season_number: Option<i32>) -> SectionOverride {
    SectionOverride { key: SectionKey { node_id: node, season_number }, display_name: None, display_number: None, position: None, hidden: false }
}

pub fn build(view: &View, order: Order, lib: &Lib) -> Vec<Entry> {
    ViewContext::new(view, lib).build(order)
}

pub fn ids(entries: &[Entry]) -> Vec<Id> {
    entries.iter().map(|e| e.item_id).collect()
}
