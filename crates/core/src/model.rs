//! One franchise as the C# plugin stores it (schema 1 to 4), read and written as is. References only, never media metadata.
//! Unknown members are refused, as in the C# plugin: a document from a newer build must not be half understood.

use crate::{Date, Id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const OLDEST_SCHEMA: i32 = 1;
pub const CURRENT_SCHEMA: i32 = 4;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Franchise {
    pub schema_version: i32,
    pub id: Id,
    #[serde(default)]
    pub revision: i64,
    pub name: String,
    #[serde(default)]
    pub collection_id: Option<Id>,
    pub sources: Vec<Source>,
    pub views: Vec<View>,
}

/// A media item the franchise draws from.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Source {
    pub id: Id,
    #[serde(rename = "ref")]
    pub reference: MediaRef,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub enum MediaKind {
    Series,
    Movie,
    Episode,
}

/// Durable reference to a library item.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaRef {
    pub kind: MediaKind,
    /// The last known item id: a hint that must be verified.
    pub last_item_id: Id,
    #[serde(default)]
    pub path: Option<String>,
    pub provider_ids: BTreeMap<String, String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub year: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum Presentation {
    Grouped,
    Flat,
}

/// A viewing order over the franchise's sources.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct View {
    pub id: Id,
    pub name: String,
    pub presentation: Presentation,
    pub nodes: Vec<Node>,
    pub section_overrides: Vec<SectionOverride>,
    #[serde(default)]
    pub ordering: Ordering,
    #[serde(default)]
    pub entry_overrides: Vec<EntryOverride>,
    /// Left out of the selector that users see. A presentation choice, not access control.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
pub enum Ordering {
    #[default]
    Manual,
    Chronological,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum Placement {
    After,
    Before,
}

/// Places an item between the episodes of a series by number, so it stays put when episodes are renamed, added or missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Anchor {
    pub source_id: Id,
    /// Negative for an unnumbered season.
    pub season: i32,
    pub episode: i32,
    pub placement: Placement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EntryKey {
    pub node_id: Id,
    #[serde(default)]
    pub season: Option<i32>,
    #[serde(default)]
    pub episode: Option<i32>,
}

/// A sort date, or a hidden flag, for one entry.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EntryOverride {
    pub key: EntryKey,
    #[serde(default)]
    pub date: Option<Date>,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Node {
    Series(SeriesNode),
    Season(SeasonNode),
    Item(ItemNode),
    Group(GroupNode),
}

/// All seasons of one series source, discovered at run time.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeriesNode {
    pub id: Id,
    pub source_id: Id,
}

/// One season of a series source, or a range of its episodes.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeasonNode {
    pub id: Id,
    pub source_id: Id,
    pub season_number: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_episode: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_episode: Option<i32>,
}

impl SeasonNode {
    pub fn is_ranged(&self) -> bool {
        self.first_episode.is_some() || self.last_episode.is_some()
    }

    /// Whether an episode file belongs to this entry: by its first number, so a multi-episode file is never split. A file
    /// without a number belongs only to an entry for the whole season.
    pub fn includes(&self, episode: Option<i32>) -> bool {
        !self.is_ranged() || episode.is_some_and(|n| self.first_episode.is_none_or(|from| n >= from) && self.last_episode.is_none_or(|to| n <= to))
    }

    /// What a range adds to the season's name, such as "Episodes 1–12".
    pub fn range_label(&self) -> Option<String> {
        match (self.first_episode, self.last_episode) {
            (None, None) => None,
            (Some(a), Some(b)) if a == b => Some(format!("Episode {a}")),
            (Some(a), Some(b)) => Some(format!("Episodes {a}\u{2013}{b}")),
            (Some(a), None) => Some(format!("Episodes {a} onwards")),
            (None, Some(b)) => Some(format!("Episodes up to {b}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
pub enum Category {
    Movie,
    Special,
    Ova,
    Short,
    Featurette,
    #[default]
    Other,
}

/// One playable library item: a movie, or an episode such as a special, placed on its own.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemNode {
    pub id: Id,
    pub source_id: Id,
    #[serde(default)]
    pub category: Category,
    #[serde(default)]
    pub anchor: Option<Anchor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum GroupKind {
    Category,
    Arc,
    Era,
    VirtualSeason,
}

/// A named section holding items chosen from anywhere in the library. Groups do not nest.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GroupNode {
    pub id: Id,
    pub name: String,
    pub kind: GroupKind,
    // C# stores the children as item nodes, without a "type".
    pub children: Vec<ItemNode>,
}

/// A node of a view, with groups opened.
#[derive(Debug, Clone, Copy)]
pub enum NodeRef<'a> {
    Series(&'a SeriesNode),
    Season(&'a SeasonNode),
    Item(&'a ItemNode),
    Group(&'a GroupNode),
}

impl NodeRef<'_> {
    pub fn id(&self) -> Id {
        match self {
            Self::Series(n) => n.id,
            Self::Season(n) => n.id,
            Self::Item(n) => n.id,
            Self::Group(n) => n.id,
        }
    }

    pub fn source(&self) -> Option<Id> {
        match self {
            Self::Series(n) => Some(n.source_id),
            Self::Season(n) => Some(n.source_id),
            Self::Item(n) => Some(n.source_id),
            Self::Group(_) => None,
        }
    }
}

impl Node {
    pub fn as_ref(&self) -> NodeRef<'_> {
        match self {
            Self::Series(n) => NodeRef::Series(n),
            Self::Season(n) => NodeRef::Season(n),
            Self::Item(n) => NodeRef::Item(n),
            Self::Group(n) => NodeRef::Group(n),
        }
    }

    pub fn id(&self) -> Id {
        self.as_ref().id()
    }
}

impl View {
    /// Every node, including the children of groups.
    pub fn all(&self) -> impl Iterator<Item = NodeRef<'_>> {
        self.nodes.iter().flat_map(|n| {
            let children = if let Node::Group(g) = n { g.children.as_slice() } else { &[] };
            std::iter::once(n.as_ref()).chain(children.iter().map(NodeRef::Item))
        })
    }

    pub fn items(&self) -> impl Iterator<Item = &ItemNode> {
        self.all().filter_map(|n| if let NodeRef::Item(i) = n { Some(i) } else { None })
    }
}

/// Stable identity of a section of a flat view: the node, and the season number for a series node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SectionKey {
    pub node_id: Id,
    #[serde(default)]
    pub season_number: Option<i32>,
}

/// Virtual name, number, position and visibility of one section.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SectionOverride {
    pub key: SectionKey,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub display_number: Option<i32>,
    #[serde(default)]
    pub position: Option<f64>,
    #[serde(default)]
    pub hidden: bool,
}

impl Node {
    /// The same node under new ids.
    pub fn new_id(self) -> Self {
        match self {
            Self::Series(n) => Self::Series(SeriesNode { id: Id::random(), ..n }),
            Self::Season(n) => Self::Season(SeasonNode { id: Id::random(), ..n }),
            Self::Item(n) => Self::Item(ItemNode { id: Id::random(), ..n }),
            Self::Group(n) => {
                let children = n.children.into_iter().map(|c| ItemNode { id: Id::random(), ..c }).collect();
                Self::Group(GroupNode { id: Id::random(), children, ..n })
            }
        }
    }
}

impl Franchise {
    /// The oldest schema that can hold this content, so that a file is not raised further than it needs.
    pub fn required_schema(&self) -> i32 {
        let nodes = || self.views.iter().flat_map(View::all);
        if nodes().any(|n| matches!(n, NodeRef::Season(s) if s.is_ranged())) {
            4
        } else if self.views.iter().any(|v| v.ordering != Ordering::Manual || !v.entry_overrides.is_empty()) || nodes().any(|n| matches!(n, NodeRef::Item(i) if i.anchor.is_some())) {
            3
        } else if nodes().any(|n| !matches!(n, NodeRef::Series(_))) || self.sources.iter().any(|s| s.reference.kind == MediaKind::Episode) {
            2
        } else {
            1
        }
    }

    pub fn source(&self, id: Id) -> Option<&Source> {
        self.sources.iter().find(|s| s.id == id)
    }

    /// As the C# plugin writes it: older builds refuse members newer than the file's schema.
    pub fn to_json(&self) -> serde_json::Value {
        let mut root = crate::json::stored(self);
        if self.schema_version < 3 {
            for view in root["views"].as_array_mut().into_iter().flatten().filter_map(serde_json::Value::as_object_mut) {
                view.shift_remove("ordering");
                view.shift_remove("entryOverrides");
            }
        }
        root
    }
}
