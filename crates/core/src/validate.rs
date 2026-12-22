//! Structural validation of a document, with the messages of the C# plugin.

use crate::model::*;
use crate::Id;
use std::collections::{HashMap, HashSet};

pub const MAX_NAME_LENGTH: usize = 200;
pub const MAX_NODES: usize = 500;
pub const MAX_VIEWS: usize = 20;
pub const MAX_ENTRY_OVERRIDES: usize = 5000;
pub const MAX_POSITION: f64 = 1_000_000.0;
pub const MAX_SEASON: i32 = 9999;
pub const MAX_EPISODE: i32 = 99999;
/// Unnumbered seasons are -1, -2, ... in Jellyfin's order.
pub const MIN_SEASON_KEY: i32 = -1000;

/// Whether a name is usable. Length counts UTF-16 units, as .NET does.
pub fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.encode_utf16().count() <= MAX_NAME_LENGTH
}

pub fn valid_range(first: Option<i32>, last: Option<i32>) -> bool {
    let fits = |n: Option<i32>| n.is_none_or(|n| (0..=MAX_EPISODE).contains(&n));
    fits(first) && fits(last) && first.zip(last).is_none_or(|(a, b)| a <= b)
}

fn all_distinct<T: std::hash::Hash + Eq>(items: impl IntoIterator<Item = T>) -> bool {
    let mut seen = HashSet::new();
    items.into_iter().all(|i| seen.insert(i))
}

fn check(ok: bool, problem: &'static str) -> Result<(), &'static str> {
    if ok { Ok(()) } else { Err(problem) }
}

/// The first problem found, or `Ok`.
pub fn validate(doc: &Franchise) -> Result<(), &'static str> {
    check((OLDEST_SCHEMA..=CURRENT_SCHEMA).contains(&doc.schema_version), "unsupported schemaVersion")?;
    check(!doc.id.is_empty(), "id does not match file")?;
    check(doc.revision >= 1, "revision must be positive")?;
    check(valid_name(&doc.name), "invalid name")?;
    check(doc.sources.iter().all(|s| !s.id.is_empty()), "invalid source")?;
    check(doc.sources.iter().flat_map(|s| s.reference.provider_ids.values()).all(|v| !v.trim().is_empty()), "empty provider id")?;
    check(all_distinct(doc.sources.iter().map(|s| s.id)), "duplicate source id")?;
    check(doc.views.iter().all(|v| !v.id.is_empty() && valid_name(&v.name)), "invalid view")?;
    check(all_distinct(doc.views.iter().map(|v| v.id)), "duplicate view id")?;
    check((1..=MAX_VIEWS).contains(&doc.views.len()), "a franchise needs between 1 and 20 views")?;
    check(!doc.views[0].hidden, "the default viewing order must be visible")?;
    let kinds: HashMap<Id, MediaKind> = doc.sources.iter().map(|s| (s.id, s.reference.kind)).collect();
    doc.views.iter().try_for_each(|v| validate_view(v, &kinds))
}

fn validate_view(view: &View, kinds: &HashMap<Id, MediaKind>) -> Result<(), &'static str> {
    let season = |n: i32| (MIN_SEASON_KEY..=MAX_SEASON).contains(&n);
    let episode = |n: i32| (0..=MAX_EPISODE).contains(&n);
    let all: HashMap<Id, NodeRef> = view.all().map(|n| (n.id(), n)).collect();
    check(view.all().all(|n| !n.id().is_empty()), "invalid node")?;
    check(all_distinct(view.all().map(|n| n.id())), "duplicate node id")?;
    check(all.len() <= MAX_NODES, "too many nodes")?;
    for node in view.all() {
        if let Some(source) = node.source() {
            let kind = kinds.get(&source).ok_or("node refers to unknown source")?;
            check(matches!(node, NodeRef::Item(_)) != (*kind == MediaKind::Series), "node refers to a source of the wrong kind")?;
        }
        check(
            match node {
                NodeRef::Series(_) => true,
                NodeRef::Group(g) => valid_name(&g.name),
                NodeRef::Season(s) => season(s.season_number) && valid_range(s.first_episode, s.last_episode),
                NodeRef::Item(i) => i.anchor.is_none_or(|a| kinds.get(&a.source_id) == Some(&MediaKind::Series) && season(a.season) && episode(a.episode)),
            },
            "invalid node",
        )?;
    }
    let overrides = &view.section_overrides;
    check(
        overrides.iter().all(|o| match (all.get(&o.key.node_id), o.key.season_number) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(n), Some(s)) => season(s) && matches!(n, NodeRef::Series(_)),
        }),
        "override refers to unknown section",
    )?;
    check(overrides.iter().all(|o| o.display_name.as_deref().is_none_or(valid_name) && o.display_number.is_none_or(episode)), "invalid override")?;
    check(all_distinct(overrides.iter().map(|o| o.key)), "duplicate section override")?;
    check(overrides.iter().all(|o| o.position.is_none_or(|p| p.is_finite() && p.abs() <= MAX_POSITION)), "invalid position")?;
    check(view.entry_overrides.len() <= MAX_ENTRY_OVERRIDES, "too many entry overrides")?;
    for entry in &view.entry_overrides {
        let owner = all.get(&entry.key.node_id).ok_or("entry override refers to an unknown entry")?;
        let shaped = match owner {
            NodeRef::Item(_) => entry.key.season.is_none() && entry.key.episode.is_none(),
            NodeRef::Series(_) | NodeRef::Season(_) => entry.key.season.is_some_and(season) && entry.key.episode.is_some_and(episode),
            NodeRef::Group(_) => false,
        };
        check(shaped, "entry override has the wrong shape for its node")?;
        check(entry.date.is_none_or(|d| (1900..=2200).contains(&d.year())), "entry override date out of range")?;
    }
    check(all_distinct(view.entry_overrides.iter().map(|e| e.key)), "duplicate entry override")
}
