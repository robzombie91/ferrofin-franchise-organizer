//! Changes to a franchise document. Each takes a document and gives a new one; nothing is stored here.

use crate::model::*;
use crate::resolve::{resolve, Identities, MediaItem};
use crate::validate::{valid_name, valid_range, MAX_EPISODE, MAX_NAME_LENGTH};
use crate::{Date, Error, ErrorKind, Id, Result};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub const MAX_SOURCES: usize = 100;

/// The library as an editor needs it: every item, and whether the administrator who asks may see one.
pub trait Access: Identities {
    fn get(&self, id: Id) -> Result<Option<Rc<MediaItem>>>;
    fn can_see(&self, id: Id) -> Result<bool>;
}

/// What an operation of the editor may carry. Which members count depends on the operation.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Operation {
    pub op: Option<String>,
    pub view_id: Option<Id>,
    pub node_id: Option<Id>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub item_id: Option<Id>,
    pub season_number: Option<i32>,
    pub first_episode: Option<i32>,
    pub last_episode: Option<i32>,
    pub category: Option<Category>,
    pub name: Option<String>,
    pub group_kind: Option<GroupKind>,
    pub parent_group_id: Option<Id>,
    pub index: Option<i64>,
    pub anchor_series_item_id: Option<Id>,
    pub anchor_season: Option<i32>,
    pub anchor_episode: Option<i32>,
    pub anchor_placement: Option<Placement>,
    pub series_item_id: Option<Id>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub placement: Option<Placement>,
    pub display_name: Option<String>,
    pub display_number: Option<i32>,
    pub position: Option<f64>,
    pub hidden: Option<bool>,
    pub date: Option<Date>,
    pub copy_from_view_id: Option<Id>,
    pub presentation: Option<Presentation>,
    pub ordering: Option<Ordering>,
}

const UNNUMBERED: &str = "Unnumbered seasons (negative keys) are identified by their position, which changes when seasons are added or renamed, so they cannot be referenced by season entries, anchors or overrides. Existing references keep working but cannot be changed.";

fn require_numbered(season: Option<i32>) -> Result<()> {
    if season.is_some_and(|s| s < 0) { Err(Error::invalid(UNNUMBERED)) } else { Ok(()) }
}

fn require_range(first: Option<i32>, last: Option<i32>) -> Result<()> {
    if valid_range(first, last) {
        return Ok(());
    }
    Err(Error::invalid(format!("An episode range needs numbers from 0 to {MAX_EPISODE}, and the first episode cannot come after the last.")))
}

fn missing(what: &str) -> Error {
    Error::new(ErrorKind::NotFound, format!("{what} not found."))
}

fn named(name: Option<&str>, what: &str) -> Result<String> {
    match name {
        Some(n) if valid_name(n) => Ok(n.trim().to_owned()),
        _ => Err(Error::invalid(format!("A {what} of 1 to {MAX_NAME_LENGTH} characters is required."))),
    }
}

/// The node a source gets when it is added to a view.
pub fn node_for(source: &Source) -> Node {
    let (id, source_id) = (Id::random(), source.id);
    match source.reference.kind {
        MediaKind::Series => Node::Series(SeriesNode { id, source_id }),
        MediaKind::Movie => Node::Item(ItemNode { id, source_id, category: Category::Movie, anchor: None }),
        MediaKind::Episode => Node::Item(ItemNode { id, source_id, category: Category::Other, anchor: None }),
    }
}

/// Without the nodes, group children and anchors of sources that are not kept.
pub fn without_sources(nodes: Vec<Node>, keep: &HashSet<Id>) -> Vec<Node> {
    let unanchored = |mut i: ItemNode| {
        i.anchor = i.anchor.filter(|a| keep.contains(&a.source_id));
        i
    };
    let kept = nodes.into_iter().filter(|n| n.as_ref().source().is_none_or(|s| keep.contains(&s)));
    kept.map(|n| match n {
        Node::Group(mut g) => {
            g.children = g.children.into_iter().filter(|c| keep.contains(&c.source_id)).map(unanchored).collect();
            Node::Group(g)
        }
        Node::Item(i) => Node::Item(unanchored(i)),
        other => other,
    })
    .collect()
}

/// Without the overrides of nodes that are gone.
pub fn pruned(mut view: View) -> View {
    #[derive(PartialEq, Clone, Copy)]
    enum Shape {
        Series,
        Season,
        Item,
        Group,
    }
    let shape: HashMap<Id, Shape> = view
        .all()
        .map(|n| {
            let shape = match n {
                NodeRef::Series(_) => Shape::Series,
                NodeRef::Season(_) => Shape::Season,
                NodeRef::Item(_) => Shape::Item,
                NodeRef::Group(_) => Shape::Group,
            };
            (n.id(), shape)
        })
        .collect();
    view.section_overrides.retain(|o| shape.get(&o.key.node_id).is_some_and(|s| o.key.season_number.is_none() || *s == Shape::Series));
    view.entry_overrides.retain(|o| match shape.get(&o.key.node_id) {
        Some(Shape::Item) => o.key.season.is_none(),
        Some(Shape::Series | Shape::Season) => o.key.season.is_some(),
        _ => false,
    });
    view
}

pub fn without_unused_sources(mut doc: Franchise) -> Franchise {
    let anchor = |n: NodeRef| if let NodeRef::Item(i) = n { i.anchor.map(|a| a.source_id) } else { None };
    let used: HashSet<Id> = doc.views.iter().flat_map(View::all).flat_map(|n| [n.source(), anchor(n)]).flatten().collect();
    doc.sources.retain(|s| used.contains(&s.id));
    doc
}

fn find(doc: &Franchise, view: Id) -> Result<&View> {
    doc.views.iter().find(|v| v.id == view).ok_or_else(|| missing("View"))
}

fn view_mut(doc: &mut Franchise, view: Id) -> Result<&mut View> {
    doc.views.iter_mut().find(|v| v.id == view).ok_or_else(|| missing("View"))
}

/// Takes a node out of a view, wherever it is.
fn take(view: &mut View, id: Id) -> Option<Node> {
    if let Some(i) = view.nodes.iter().position(|n| n.id() == id) {
        return Some(view.nodes.remove(i));
    }
    view.nodes.iter_mut().find_map(|n| {
        let Node::Group(g) = n else { return None };
        let i = g.children.iter().position(|c| c.id == id)?;
        Some(Node::Item(g.children.remove(i)))
    })
}

fn item_mut(view: &mut View, id: Id) -> Option<&mut ItemNode> {
    view.nodes.iter_mut().find_map(|n| match n {
        Node::Item(i) if i.id == id => Some(i),
        Node::Group(g) => g.children.iter_mut().find(|c| c.id == id),
        _ => None,
    })
}

fn insert(view: &mut View, node: Node, parent: Option<Id>, index: Option<i64>) -> Result<()> {
    let at = |len: usize| index.map_or(len, |i| i.clamp(0, len as i64) as usize);
    let Some(parent) = parent else {
        view.nodes.insert(at(view.nodes.len()), node);
        return Ok(());
    };
    let Node::Item(item) = node else { return Err(Error::invalid("Only items can be placed in a group.")) };
    let group = view.nodes.iter_mut().find_map(|n| if let Node::Group(g) = n { (g.id == parent).then_some(g) } else { None });
    let group = group.ok_or_else(|| missing("Group"))?;
    group.children.insert(at(group.children.len()), item);
    Ok(())
}

pub struct Editor<'a, A: Access>(pub &'a A);

impl<A: Access> Editor<'_, A> {
    /// Applies one operation.
    pub fn apply(&self, mut doc: Franchise, op: &Operation) -> Result<Franchise> {
        let view = || op.view_id.ok_or_else(|| Error::invalid("This operation needs a view."));
        let node = || op.node_id.ok_or_else(|| Error::invalid("This operation needs an entry."));
        match op.op.as_deref().unwrap_or_default().to_ascii_lowercase().as_str() {
            "addnode" => self.add_node(doc, view()?, op),
            "removenode" => {
                let (view, node) = (view()?, node()?);
                let v = view_mut(&mut doc, view)?;
                take(v, node).ok_or_else(|| missing("Node"))?;
                *v = pruned(v.clone());
                Ok(without_unused_sources(doc))
            }
            "movenode" => {
                let (view, node) = (view()?, node()?);
                let v = view_mut(&mut doc, view)?;
                let taken = take(v, node).ok_or_else(|| missing("Node"))?;
                insert(v, taken, op.parent_group_id, op.index)?;
                Ok(doc)
            }
            "updatenode" => update_node(doc, view()?, node()?, op),
            "setoverride" => {
                let v = view_mut(&mut doc, view()?)?;
                let key = SectionKey { node_id: node()?, season_number: op.season_number };
                v.section_overrides.retain(|o| o.key != key);
                let display_name = op.display_name.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned);
                let hidden = op.hidden == Some(true);
                if display_name.is_some() || op.display_number.is_some() || op.position.is_some() || hidden {
                    require_numbered(op.season_number)?;
                    v.section_overrides.push(SectionOverride { key, display_name, display_number: op.display_number, position: op.position, hidden });
                }
                Ok(doc)
            }
            "setentryoverride" => {
                let v = view_mut(&mut doc, view()?)?;
                let key = EntryKey { node_id: node()?, season: op.season, episode: op.episode };
                v.entry_overrides.retain(|o| o.key != key);
                let hidden = op.hidden == Some(true);
                if op.date.is_some() || hidden {
                    require_numbered(op.season)?;
                    v.entry_overrides.push(EntryOverride { key, date: op.date, hidden });
                }
                Ok(doc)
            }
            "setanchor" => {
                let (view, node) = (view()?, node()?);
                let series = op.series_item_id.ok_or_else(|| Error::invalid("An anchor needs a series."))?;
                let season = op.season.ok_or_else(|| Error::invalid("An anchor needs a season."))?;
                let episode = op.episode.ok_or_else(|| Error::invalid("An anchor needs an episode."))?;
                let _ = item_mut(view_mut(&mut doc, view)?, node).ok_or_else(|| missing("Item entry"))?;
                require_numbered(Some(season))?;
                let source_id = self.ensure_source(&mut doc, Some(series), Some(MediaKind::Series))?;
                let anchor = Anchor { source_id, season, episode, placement: op.placement.unwrap_or(Placement::After) };
                item_mut(view_mut(&mut doc, view)?, node).ok_or_else(|| missing("Item entry"))?.anchor = Some(anchor);
                Ok(doc)
            }
            "clearanchor" => {
                item_mut(view_mut(&mut doc, view()?)?, node()?).ok_or_else(|| missing("Item entry"))?.anchor = None;
                Ok(without_unused_sources(doc))
            }
            "setepisoderange" => self.set_range(doc, view()?, node()?, op),
            "createview" => create_view(doc, op),
            "updateview" => update_view(doc, view()?, op),
            "deleteview" => delete_view(doc, view()?),
            "setdefaultview" => {
                let id = view()?;
                if find(&doc, id)?.hidden {
                    return Err(Error::invalid("A hidden order cannot be the default. Show it first."));
                }
                if let Some(i) = doc.views.iter().position(|v| v.id == id) {
                    doc.views[..=i].rotate_right(1);
                }
                Ok(doc)
            }
            _ => Err(Error::invalid(format!("Unknown operation \"{}\".", op.op.as_deref().unwrap_or_default()))),
        }
    }

    fn add_node(&self, mut doc: Franchise, view: Id, op: &Operation) -> Result<Franchise> {
        find(&doc, view)?;
        let id = op.node_id.unwrap_or_else(Id::random);
        let kind = op.kind.as_deref().unwrap_or_default().to_ascii_lowercase();
        let top_level = || if op.parent_group_id.is_some() { Err(Error::invalid("Only items can be placed in a group.")) } else { Ok(()) };
        let node = match kind.as_str() {
            "group" => {
                if op.parent_group_id.is_some() {
                    return Err(Error::invalid("Groups cannot be nested."));
                }
                Node::Group(GroupNode { id, name: named(op.name.as_deref(), "group name")?, kind: op.group_kind.unwrap_or(GroupKind::Category), children: vec![] })
            }
            "series" => {
                let source_id = self.ensure_source(&mut doc, op.item_id, Some(MediaKind::Series))?;
                top_level()?;
                Node::Series(SeriesNode { id, source_id })
            }
            "season" => {
                let source_id = self.ensure_source(&mut doc, op.item_id, Some(MediaKind::Series))?;
                let season_number = op.season_number.ok_or_else(|| Error::invalid("A season number is required."))?;
                require_numbered(Some(season_number))?;
                top_level()?;
                require_range(op.first_episode, op.last_episode)?;
                Node::Season(SeasonNode { id, source_id, season_number, first_episode: op.first_episode, last_episode: op.last_episode })
            }
            "item" => {
                let source_id = self.ensure_source(&mut doc, op.item_id, None)?;
                let kind = doc.source(source_id).map(|s| s.reference.kind);
                if kind == Some(MediaKind::Series) {
                    return Err(Error::invalid("A series is added with type \"series\" or \"season\"."));
                }
                let anchor = match (op.anchor_series_item_id, op.anchor_season, op.anchor_episode, op.anchor_placement) {
                    (None, None, None, None) => None,
                    (Some(series), Some(season), Some(episode), placement) => {
                        require_numbered(Some(season))?;
                        let source_id = self.ensure_source(&mut doc, Some(series), Some(MediaKind::Series))?;
                        Some(Anchor { source_id, season, episode, placement: placement.unwrap_or(Placement::After) })
                    }
                    // Refused, never ignored: the item would silently sit at its own place instead.
                    _ => return Err(Error::invalid("An anchor needs a series (anchorSeriesItemId), a season (anchorSeason) and an episode (anchorEpisode); the placement is optional.")),
                };
                let own = if kind == Some(MediaKind::Movie) { Category::Movie } else { Category::Other };
                Node::Item(ItemNode { id, source_id, category: op.category.unwrap_or(own), anchor })
            }
            _ => return Err(Error::invalid("Type must be series, season, item or group.")),
        };
        if (op.first_episode.is_some() || op.last_episode.is_some()) && kind != "season" {
            return Err(Error::invalid("Only a season entry can be limited to a range of episodes."));
        }
        for other in find(&doc, view)?.all() {
            if self.same(&doc, other, node.as_ref())? {
                let ranged = matches!(&node, Node::Season(s) if s.is_ranged());
                return Err(Error::invalid(if ranged { "This season already has an entry with the same range of episodes in the view." } else { "This entry is already in the view." }));
            }
        }
        insert(view_mut(&mut doc, view)?, node, op.parent_group_id, op.index)?;
        Ok(doc)
    }

    fn set_range(&self, mut doc: Franchise, view: Id, node: Id, op: &Operation) -> Result<Franchise> {
        let v = find(&doc, view)?;
        let NodeRef::Season(season) = v.all().find(|n| n.id() == node).ok_or_else(|| missing("Node"))? else {
            return Err(Error::invalid("Only a season entry can be limited to a range of episodes. Add the season on its own first."));
        };
        require_numbered(Some(season.season_number))?;
        require_range(op.first_episode, op.last_episode)?;
        let changed = SeasonNode { first_episode: op.first_episode, last_episode: op.last_episode, ..season.clone() };
        for other in v.all().filter(|n| n.id() != node) {
            if self.same(&doc, other, NodeRef::Season(&changed))? {
                return Err(Error::invalid("Another entry of this season already shows the same range of episodes."));
            }
        }
        if let Some(n) = view_mut(&mut doc, view)?.nodes.iter_mut().find(|n| n.id() == node) {
            *n = Node::Season(changed);
        }
        Ok(doc)
    }

    /// Sets the name and the list of sources, keeping the entries of those that stay.
    pub fn set_sources(&self, mut doc: Franchise, name: Option<&str>, inputs: Option<&[SourceInput]>) -> Result<Franchise> {
        let name = named(name.map(str::trim), "name")?;
        let inputs = inputs.filter(|i| (1..=MAX_SOURCES).contains(&i.len())).ok_or_else(|| Error::invalid(format!("Between 1 and {MAX_SOURCES} sources are required.")))?;
        let mut sources: Vec<Source> = Vec::new();
        for input in inputs {
            let kept = input.source_id.map(|id| doc.source(id).cloned().ok_or_else(|| Error::invalid("Unknown source ID."))).transpose()?;
            sources.push(match input.item_id {
                Some(id) => {
                    let item = if self.0.can_see(id)? { self.0.get(id)? } else { None };
                    // The same message for "absent" and "hidden".
                    let item = item.ok_or_else(|| Error::invalid(format!("Item {id} is not an accessible series, movie or episode.")))?;
                    Source { id: kept.map_or_else(Id::random, |k| k.id), reference: item.to_ref() }
                }
                None => kept.ok_or_else(|| Error::invalid("Each source needs a sourceId or an itemId."))?,
            });
        }
        let ids: HashSet<Id> = sources.iter().map(|s| s.id).collect();
        if ids.len() != sources.len() {
            return Err(Error::invalid("A source is listed twice."));
        }
        let mut targets = HashSet::new();
        for s in &sources {
            if !targets.insert(self.item_of(s)?.unwrap_or(s.reference.last_item_id)) {
                return Err(Error::invalid("The same series is listed twice."));
            }
        }
        let added: Vec<Source> = sources.iter().filter(|s| doc.source(s.id).is_none()).cloned().collect();
        doc.views = doc
            .views
            .into_iter()
            .map(|mut v| {
                v.nodes = without_sources(v.nodes, &ids);
                v.nodes.extend(added.iter().map(node_for));
                pruned(v)
            })
            .collect();
        Ok(Franchise { name, sources, ..doc })
    }

    fn item_of(&self, source: &Source) -> Result<Option<Id>> {
        Ok(resolve(self.0, &source.reference)?.item().map(|i| i.id))
    }

    // Entries are the same when they show the same item, not merely the same source record.
    fn same(&self, doc: &Franchise, a: NodeRef, b: NodeRef) -> Result<bool> {
        let alike = match (a, b) {
            (NodeRef::Series(_), NodeRef::Series(_)) | (NodeRef::Item(_), NodeRef::Item(_)) => true,
            (NodeRef::Season(x), NodeRef::Season(y)) => (x.season_number, x.first_episode, x.last_episode) == (y.season_number, y.first_episode, y.last_episode),
            _ => false,
        };
        let (true, Some(a), Some(b)) = (alike, a.source(), b.source()) else { return Ok(false) };
        if a == b {
            return Ok(true);
        }
        let (Some(a), Some(b)) = (doc.source(a), doc.source(b)) else { return Ok(false) };
        Ok(self.item_of(a)?.is_some_and(|i| self.item_of(b).is_ok_and(|o| o == Some(i))))
    }

    fn ensure_source(&self, doc: &mut Franchise, item: Option<Id>, kind: Option<MediaKind>) -> Result<Id> {
        let id = item.ok_or_else(|| Error::invalid("An itemId is required."))?;
        let item = if self.0.can_see(id)? { self.0.get(id)? } else { None };
        let Some(item) = item.filter(|i| kind.is_none_or(|k| i.kind == k)) else {
            let what = kind.map_or("series, movie or episode".into(), |k| format!("{k:?}").to_lowercase());
            return Err(Error::invalid(format!("Item {id} is not an accessible {what}.")));
        };
        // By resolved identity first: a source whose stored id went stale still counts as this item.
        for s in doc.sources.iter().filter(|s| s.reference.kind == item.kind) {
            let now = self.item_of(s)?;
            if now == Some(id) || (now.is_none() && s.reference.last_item_id == id) {
                return Ok(s.id);
            }
        }
        if doc.sources.len() >= MAX_SOURCES {
            return Err(Error::invalid(format!("At most {MAX_SOURCES} sources are allowed.")));
        }
        let source = Source { id: Id::random(), reference: item.to_ref() };
        doc.sources.push(source);
        Ok(doc.sources[doc.sources.len() - 1].id)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SourceInput {
    pub source_id: Option<Id>,
    pub item_id: Option<Id>,
}

/// A franchise with one empty view, for [`Editor::set_sources`].
pub fn empty() -> Franchise {
    let view = View { id: Id::random(), name: "Default".into(), presentation: Presentation::Grouped, nodes: vec![], section_overrides: vec![], ordering: Ordering::Manual, entry_overrides: vec![], hidden: false };
    Franchise { schema_version: CURRENT_SCHEMA, id: Id::random(), revision: 0, name: String::new(), collection_id: None, sources: vec![], views: vec![view] }
}

fn create_view(mut doc: Franchise, op: &Operation) -> Result<Franchise> {
    let name = named(op.name.as_deref(), "name")?;
    let copy = op.copy_from_view_id.map(|id| find(&doc, id).cloned()).transpose()?;
    let mut view = View {
        id: op.view_id.filter(|i| !i.is_empty()).unwrap_or_else(Id::random),
        name,
        presentation: op.presentation.or(copy.as_ref().map(|c| c.presentation)).unwrap_or(Presentation::Grouped),
        ordering: op.ordering.or(copy.as_ref().map(|c| c.ordering)).unwrap_or_default(),
        nodes: vec![],
        section_overrides: vec![],
        entry_overrides: vec![],
        hidden: false,
    };
    if let Some(copy) = copy {
        view.nodes = copy.nodes.iter().cloned().map(Node::new_id).collect();
        // The nodes have new ids, so the overrides follow them.
        let ids: HashMap<Id, Id> = copy.all().map(|n| n.id()).zip(view.all().map(|n| n.id())).collect();
        let moved = |id: &Id| ids.get(id).copied();
        view.section_overrides = copy.section_overrides.into_iter().filter_map(|mut o| {
            o.key.node_id = moved(&o.key.node_id)?;
            Some(o)
        }).collect();
        view.entry_overrides = copy.entry_overrides.into_iter().filter_map(|mut o| {
            o.key.node_id = moved(&o.key.node_id)?;
            Some(o)
        }).collect();
    }
    doc.views.push(view);
    Ok(doc)
}

fn update_view(mut doc: Franchise, id: Id, op: &Operation) -> Result<Franchise> {
    let view = find(&doc, id)?;
    if op.name.as_deref().is_some_and(|n| !valid_name(n)) {
        return Err(Error::invalid("Invalid name."));
    }
    let hidden = op.hidden.unwrap_or(view.hidden);
    if hidden && !view.hidden {
        if doc.views[0].id == id {
            return Err(Error::invalid("The default order cannot be hidden. Make another order the default first."));
        }
        if doc.views.iter().all(|v| v.id == id || v.hidden) {
            return Err(Error::invalid("At least one viewing order must stay visible."));
        }
    }
    let view = view_mut(&mut doc, id)?;
    if let Some(name) = &op.name {
        view.name = name.trim().into();
    }
    view.presentation = op.presentation.unwrap_or(view.presentation);
    view.ordering = op.ordering.unwrap_or(view.ordering);
    view.hidden = hidden;
    Ok(doc)
}

fn delete_view(mut doc: Franchise, id: Id) -> Result<Franchise> {
    find(&doc, id)?;
    if doc.views.len() == 1 {
        return Err(Error::invalid("The last view cannot be deleted."));
    }
    doc.views.retain(|v| v.id != id);
    // If the default went, the first visible order takes over.
    let first = doc.views.iter().position(|v| !v.hidden).ok_or_else(|| Error::invalid("At least one viewing order must stay visible. Show another order before deleting this one."))?;
    doc.views[..=first].rotate_right(1);
    Ok(without_unused_sources(doc))
}

fn update_node(mut doc: Franchise, view: Id, id: Id, op: &Operation) -> Result<Franchise> {
    let v = view_mut(&mut doc, view)?;
    if let Some(item) = item_mut(v, id) {
        if op.name.is_some() || op.group_kind.is_some() {
            return Err(Error::invalid("An item entry has a label, not a name or a kind."));
        }
        item.category = op.category.unwrap_or(item.category);
        return Ok(doc);
    }
    match v.nodes.iter_mut().find(|n| n.id() == id) {
        None => Err(missing("Node")),
        Some(Node::Group(g)) => {
            if op.category.is_some() {
                return Err(Error::invalid("A group has a name and a kind, not a label."));
            }
            if op.name.is_some() {
                g.name = named(op.name.as_deref(), "group name")?;
            }
            g.kind = op.group_kind.unwrap_or(g.kind);
            Ok(doc)
        }
        Some(_) => Err(Error::invalid("Only item entries and groups can be edited this way.")),
    }
}
