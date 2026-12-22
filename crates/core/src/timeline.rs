//! Orders the entries of a view. The result is a strict total order that depends only on the document and the library
//! data: every comparison ends with the item id.

use crate::model::*;
use crate::{Date, Id};
use serde::Serialize;
use std::cmp::Ordering as Cmp;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Order {
    /// Sections in view order (with position overrides), entries within them.
    Manual,
    /// By date; the manual structure breaks ties.
    Chronological,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum EntryKind {
    Episode,
    Item,
}

/// Where an entry's sort date came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DateSource {
    None,
    Jellyfin,
    Override,
    Inherited,
}

/// An episode as the engine sees it: enough to order, nothing more.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EpisodeKey {
    pub id: Id,
    pub season_id: Id,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub date: Option<Date>,
    /// Last number of a multi-episode file (S01E05E06 has episode 5 and end 6).
    pub episode_end: Option<i32>,
}

impl EpisodeKey {
    fn last(&self) -> Option<i32> {
        self.episode.map(|first| first.max(self.episode_end.unwrap_or(first)))
    }

    pub fn covers(&self, number: i32) -> bool {
        self.episode.zip(self.last()).is_some_and(|(first, last)| (first..=last).contains(&number))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SeasonInfo {
    pub id: Id,
    pub number: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Entry {
    pub item_id: Id,
    /// The node that owns the entry.
    pub node_id: Id,
    /// The node whose section contains it (differs from the owner for an anchored item or a group's child).
    pub section_node_id: Id,
    pub season_key: Option<i32>,
    pub episode: Option<i32>,
    pub kind: EntryKind,
    pub date: Option<Date>,
    pub source: DateSource,
}

/// What the engine needs from the library, for one user. Everything is already loaded, so nothing here can fail.
pub trait TimelineSource {
    /// The item a source resolves to, if the user may see it.
    fn visible_item(&self, source: Id) -> Option<Id>;
    /// Every season of a series, in Jellyfin's order.
    fn seasons(&self, series: Id) -> &[SeasonInfo];
    /// Every episode the user can see.
    fn episodes(&self, series: Id) -> &[EpisodeKey];
    /// The premiere date of a standalone item.
    fn date_of(&self, item: Id) -> Option<Date>;
}

/// Season keys: a numbered season is its number; unnumbered seasons are -1, -2, ... in Jellyfin's order.
pub fn season_keys(seasons: &[SeasonInfo]) -> Vec<(Id, i32)> {
    let mut unnumbered = 0;
    let key = |s: &SeasonInfo| {
        s.number.unwrap_or_else(|| {
            unnumbered -= 1;
            unnumbered
        })
    };
    seasons.iter().map(|s| s.id).zip(seasons.iter().map(key).collect::<Vec<_>>()).collect()
}

/// The place of a season key: numbered seasons by number, then unnumbered ones in Jellyfin's order.
pub fn season_order(key: i32) -> i64 {
    if key >= 0 { key.into() } else { (1 << 20) - i64::from(key) }
}

/// A position as .NET's `(decimal)double` reads it, to 15 significant digits and 28 places, so that 0.1 + 0.2 ties with 0.3.
pub fn rank(position: f64) -> f64 {
    let read = |text: String| text.parse::<f64>().unwrap_or(position);
    read(format!("{:.28}", read(format!("{position:.14e}")))) + 0.0
}

/// What every presentation of a view must agree on, for one user: which sections are hidden, which item nodes repeat an
/// earlier one, and which node hosts an anchored item.
pub struct ViewContext<'a> {
    pub view: &'a View,
    pub source: &'a dyn TimelineSource,
    hidden: HashSet<SectionKey>,
    keys: HashMap<Id, HashMap<Id, i32>>,
    duplicates: HashSet<Id>,
    /// Item node to the index of its host in the view.
    hosts: HashMap<Id, usize>,
}

impl<'a> ViewContext<'a> {
    pub fn new(view: &'a View, source: &'a dyn TimelineSource) -> Self {
        let mut ctx = Self {
            view,
            source,
            hidden: view.section_overrides.iter().filter(|o| o.hidden).map(|o| o.key).collect(),
            keys: HashMap::new(),
            duplicates: HashSet::new(),
            hosts: HashMap::new(),
        };
        let series = view.all().filter_map(|n| match n {
            NodeRef::Item(i) => i.anchor.map(|a| a.source_id),
            NodeRef::Group(_) => None,
            _ => n.source(),
        });
        for item in series.filter_map(|s| source.visible_item(s)) {
            ctx.keys.entry(item).or_insert_with(|| season_keys(source.seasons(item)).into_iter().collect());
        }
        let mut seen = HashSet::new();
        for node in &view.nodes {
            let shown: &[ItemNode] = match node {
                _ if ctx.is_hidden(node.id(), None) => &[],
                Node::Group(g) => &g.children,
                Node::Item(i) => std::slice::from_ref(i),
                _ => &[],
            };
            for item in shown {
                if !ctx.is_hidden(item.id, None) && source.visible_item(item.source_id).is_some_and(|id| !seen.insert(id)) {
                    ctx.duplicates.insert(item.id);
                }
            }
        }
        ctx.hosts = view.items().filter_map(|n| Some((n.id, ctx.find_host(n)?))).collect();
        ctx
    }

    /// Whether a section is hidden. Hiding a series node with no season hides every season of it.
    pub fn is_hidden(&self, node: Id, season: Option<i32>) -> bool {
        let has = |season_number| self.hidden.contains(&SectionKey { node_id: node, season_number });
        has(season) || has(None)
    }

    /// The season key of an episode: its season item's key, else its own season number, else -1.
    pub fn season_key_of(&self, series: Id, episode: &EpisodeKey) -> i32 {
        self.keys.get(&series).and_then(|k| k.get(&episode.season_id)).copied().or(episode.season).unwrap_or(-1)
    }

    pub fn season_exists(&self, series: Id, season: i32) -> bool {
        self.keys.get(&series).is_some_and(|k| k.values().any(|v| *v == season))
    }

    /// Whether an item node repeats an item shown by an earlier one.
    pub fn is_duplicate(&self, node: &ItemNode) -> bool {
        self.duplicates.contains(&node.id)
    }

    /// The node whose section an anchored item joins, or `None` if it keeps its own place.
    pub fn host(&self, node: &ItemNode) -> Option<(usize, &'a Node)> {
        self.hosts.get(&node.id).map(|&i| (i, &self.view.nodes[i]))
    }

    /// The file that covers an anchor's episode. A multi-episode file is one entry.
    fn anchor_file(&self, series: Id, anchor: &Anchor) -> Option<&'a EpisodeKey> {
        self.source.episodes(series).iter().filter(|e| e.covers(anchor.episode) && self.season_key_of(series, e) == anchor.season).min_by_key(|e| e.episode)
    }

    // The first node, in view order, that shows the anchor's series and season to this user. Among ranges of a season, the
    // first that holds the anchor's episode; a range that does not hold it only when no entry does.
    fn find_host(&self, node: &ItemNode) -> Option<usize> {
        let anchor = node.anchor.as_ref()?;
        let series = self.source.visible_item(anchor.source_id)?;
        if !self.keys.get(&series)?.values().any(|k| *k == anchor.season) {
            return None;
        }
        let number = self.anchor_file(series, anchor).and_then(|e| e.episode).unwrap_or(anchor.episode);
        let mut outside = None;
        for (i, candidate) in self.view.nodes.iter().enumerate() {
            match candidate {
                Node::Series(s) if self.source.visible_item(s.source_id) == Some(series) && !self.is_hidden(s.id, Some(anchor.season)) => return Some(i),
                Node::Season(s) if s.season_number == anchor.season && self.source.visible_item(s.source_id) == Some(series) && !self.is_hidden(s.id, None) => {
                    if s.includes(Some(number)) {
                        return Some(i);
                    }
                    outside = outside.or(Some(i));
                }
                _ => {}
            }
        }
        outside
    }

    /// Builds the ordered, de-duplicated entries of the view.
    pub fn build(&self, order: Order) -> Vec<Entry> {
        let mut drafts = self.collect();
        match order {
            Order::Manual => drafts.sort_by(|a, b| a.rank.total_cmp(&b.rank).then_with(|| structure(a, b))),
            Order::Chronological => {
                fill_dates(&mut drafts);
                // Undated entries go last.
                drafts.sort_by(|a, b| a.entry.date.is_none().cmp(&b.entry.date.is_none()).then_with(|| a.entry.date.cmp(&b.entry.date)).then_with(|| structure(a, b)));
            }
        }
        let mut seen = HashSet::with_capacity(drafts.len());
        drafts.into_iter().map(|d| d.entry).filter(|e| seen.insert(e.item_id)).collect()
    }

    fn collect(&self) -> Vec<Draft> {
        let view = self.view;
        let positions: HashMap<SectionKey, f64> = view.section_overrides.iter().filter_map(|o| Some((o.key, rank(o.position?)))).collect();
        let overrides: HashMap<EntryKey, &EntryOverride> = view.entry_overrides.iter().map(|o| (o.key, o)).collect();
        let place = |node_id, season_number, fallback: usize| positions.get(&SectionKey { node_id, season_number }).copied().unwrap_or(fallback as f64);
        let mut drafts = Vec::new();

        for (index, node) in view.nodes.iter().enumerate() {
            // Series and season nodes: the episodes of the series that the node shows.
            let (id, source_id, season) = match node {
                Node::Series(s) => (s.id, s.source_id, None),
                Node::Season(s) if !self.is_hidden(s.id, None) => (s.id, s.source_id, Some(s)),
                Node::Item(i) if !self.is_hidden(i.id, None) => {
                    drafts.extend(self.item(i, index, None, 0, &overrides, &place));
                    continue;
                }
                Node::Group(g) if !self.is_hidden(g.id, None) => {
                    let children = g.children.iter().enumerate().filter(|(_, c)| !self.is_hidden(c.id, None));
                    drafts.extend(children.filter_map(|(at, c)| self.item(c, index, Some(g), at, &overrides, &place)));
                    continue;
                }
                _ => continue,
            };
            let Some(series) = self.source.visible_item(source_id) else { continue };
            for (ordinal, e) in self.source.episodes(series).iter().enumerate() {
                let key = self.season_key_of(series, e);
                let shown = match season {
                    None => !self.is_hidden(id, Some(key)),
                    Some(s) => key == s.season_number && s.includes(e.episode),
                };
                if !shown {
                    continue;
                }
                let over = override_of(&overrides, id, key, e);
                if over.is_some_and(|o| o.hidden) {
                    continue;
                }
                let (date, source) = dated(over, e.date);
                drafts.push(Draft {
                    entry: Entry { item_id: e.id, node_id: id, section_node_id: id, season_key: Some(key), episode: e.episode, kind: EntryKind::Episode, date, source },
                    stream: series,
                    node_index: index,
                    rank: place(id, season.is_none().then_some(key), index),
                    sub: i64::from(e.episode.unwrap_or(99999)) * 2,
                    own_index: (index, ordinal),
                });
            }
        }
        drafts
    }

    fn item(
        &self,
        node: &ItemNode,
        index: usize,
        group: Option<&GroupNode>,
        child: usize,
        overrides: &HashMap<EntryKey, &EntryOverride>,
        place: &impl Fn(Id, Option<i32>, usize) -> f64,
    ) -> Option<Draft> {
        let id = self.source.visible_item(node.source_id).filter(|_| !self.is_duplicate(node))?;
        let over = overrides.get(&EntryKey { node_id: node.id, season: None, episode: None }).copied();
        if over.is_some_and(|o| o.hidden) {
            return None;
        }
        let section = group.map_or(node.id, |g| g.id);
        let (date, source) = dated(over, self.source.date_of(id));
        let mut draft = Draft {
            entry: Entry { item_id: id, node_id: node.id, section_node_id: section, season_key: None, episode: None, kind: EntryKind::Item, date, source },
            stream: node.id,
            node_index: index,
            rank: place(section, None, index),
            sub: child as i64,
            own_index: (index, child),
        };
        // Anchored: join the stream of the host the user can see, at the anchor's place. Without one it keeps its own place.
        if let (None, Some(anchor), Some((host_index, host))) = (group, &node.anchor, self.host(node)) {
            let series = self.source.visible_item(host.as_ref().source()?)?;
            draft.entry.section_node_id = host.id();
            draft.entry.season_key = Some(anchor.season);
            draft.entry.episode = Some(anchor.episode);
            draft.node_index = host_index;
            draft.stream = series;
            draft.rank = place(host.id(), matches!(host, Node::Series(_)).then_some(anchor.season), host_index);
            // "Before N" goes before the file that covers N, "after N" after it.
            let at = self.anchor_file(series, anchor).and_then(|e| e.episode).unwrap_or(anchor.episode);
            draft.sub = i64::from(at) * 2 + if anchor.placement == Placement::After { 1 } else { -1 };
        }
        Some(draft)
    }
}

fn dated(over: Option<&EntryOverride>, own: Option<Date>) -> (Option<Date>, DateSource) {
    match (over.and_then(|o| o.date), own) {
        (Some(d), _) => (Some(d), DateSource::Override),
        (None, Some(d)) => (Some(d), DateSource::Jellyfin),
        (None, None) => (None, DateSource::None),
    }
}

/// The override that applies to an episode file: the one on the lowest number it covers.
pub fn override_of<'a>(overrides: &HashMap<EntryKey, &'a EntryOverride>, node_id: Id, season: i32, episode: &EpisodeKey) -> Option<&'a EntryOverride> {
    let (first, last) = episode.episode.zip(episode.last())?;
    if overrides.is_empty() {
        return None;
    }
    (first..=last.min(first.saturating_add(1000))).find_map(|n| overrides.get(&EntryKey { node_id, season: Some(season), episode: Some(n) }).copied())
}

struct Draft {
    entry: Entry,
    stream: Id,
    node_index: usize,
    rank: f64,
    /// Twice the episode number, so an anchored item fits on either side.
    sub: i64,
    /// Jellyfin's own order within the node.
    own_index: (usize, usize),
}

fn structure(a: &Draft, b: &Draft) -> Cmp {
    let key = |d: &Draft| (d.node_index, season_order(d.entry.season_key.unwrap_or(0)), d.sub, d.own_index, d.entry.item_id);
    key(a).cmp(&key(b))
}

// Undated episodes take the date of the entry before them in the same series, across every node that shows it (the first
// dated one, if they lead).
fn fill_dates(drafts: &mut [Draft]) {
    let mut streams: HashMap<Id, Vec<usize>> = HashMap::new();
    for (i, d) in drafts.iter().enumerate() {
        if d.entry.kind == EntryKind::Episode || d.entry.section_node_id != d.entry.node_id {
            streams.entry(d.stream).or_default().push(i);
        }
    }
    for mut stream in streams.into_values() {
        stream.sort_by_key(|&i| {
            let d = &drafts[i];
            (season_order(d.entry.season_key.unwrap_or(0)), d.sub, d.node_index, d.own_index, d.entry.item_id)
        });
        let mut last = stream.iter().find_map(|&i| drafts[i].entry.date);
        for i in stream {
            let e = &mut drafts[i].entry;
            if e.date.is_some() {
                last = e.date;
            } else if last.is_some() {
                e.date = last;
                e.source = DateSource::Inherited;
            }
        }
    }
}
