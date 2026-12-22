//! A list of operations applied together, and what is worth telling the administrator about the result.

use crate::browse::Library;
use crate::edit::{Access, Editor, Operation};
use crate::model::*;
use crate::resolve::{resolve, Resolution};
use crate::timeline::ViewContext;
use crate::validate::validate;
use crate::{Error, ErrorKind, Id, Result};
use serde::Serialize;
use std::collections::HashMap;

pub const MAX_OPERATIONS: usize = 1000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Problem {
    pub severity: &'static str,
    pub code: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view_id: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_id: Option<Id>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Failure {
    pub index: usize,
    pub op: String,
    pub message: String,
}

pub struct Applied {
    pub document: Franchise,
    pub failures: Vec<Failure>,
    /// Why the result cannot be stored.
    pub invalid: Option<&'static str>,
}

pub fn check_count(operations: &[Operation]) -> Result<()> {
    if operations.len() > MAX_OPERATIONS {
        return Err(Error::invalid(format!("A draft holds at most {MAX_OPERATIONS} operations; save, then continue.")));
    }
    Ok(())
}

/// Applies operations in order, up to the first that fails, or past those that fail.
pub fn apply(access: &impl Access, mut document: Franchise, operations: &[Operation], skip_invalid: bool) -> Result<Applied> {
    check_count(operations)?;
    let mut failures = Vec::new();
    for (index, op) in operations.iter().enumerate() {
        match Editor(access).apply(document.clone(), op) {
            Ok(changed) => document = changed,
            Err(e) if matches!(e.kind, ErrorKind::Invalid | ErrorKind::NotFound) => {
                failures.push(Failure { index, op: op.op.clone().unwrap_or_default(), message: e.message });
                if !skip_invalid {
                    break;
                }
            }
            Err(e) => return Err(e),
        }
    }
    let invalid = validate(&document).err();
    Ok(Applied { document, failures, invalid })
}

/// Warnings about a document. `viewer` is the administrator's own library, absent for an API key.
pub fn diagnose(access: &impl Access, viewer: Option<&impl Library>, doc: &Franchise) -> Result<Vec<Problem>> {
    let mut problems = Vec::new();
    let mut resolved: HashMap<Id, Resolution> = HashMap::new();
    let mut visible: HashMap<Id, Id> = HashMap::new();
    for s in &doc.sources {
        let found = resolve(access, &s.reference)?;
        if let (Some(item), Some(_)) = (found.item(), viewer) {
            if access.can_see(item.id)? {
                visible.insert(s.id, item.id);
            }
        }
        resolved.insert(s.id, found);
    }
    let item = |source: Id| resolved.get(&source).and_then(Resolution::item);
    let title = |source: Id| -> String {
        let stored = || doc.source(source).and_then(|s| s.reference.title.clone());
        item(source).map(|i| i.name.clone()).or_else(stored).unwrap_or_else(|| "an item".into())
    };
    for view in &doc.views {
        let mut warn = |code, message: String, node_id| problems.push(Problem { severity: "warning", code, message, view_id: Some(view.id), node_id });
        if view.nodes.is_empty() {
            warn("ViewEmpty", format!("“{}” has no entries, so users see nothing in it.", view.name), None);
            continue;
        }
        let loaded = viewer.map(|l| crate::browse::load(l, &visible, view)).transpose()?;
        let ctx = loaded.as_ref().map(|l| ViewContext::new(view, l));
        for node in view.all() {
            let id = Some(node.id());
            if let NodeRef::Group(g) = node {
                if g.children.is_empty() {
                    warn("GroupEmpty", format!("The group “{}” is empty.", g.name), id);
                }
                continue;
            }
            let source = node.source().unwrap_or_default();
            let name = title(source);
            match item(source) {
                None if matches!(resolved.get(&source), Some(Resolution::Ambiguous(_))) => warn("SourceMissing", format!("“{name}” matches more than one library item and needs approval."), id),
                None => warn("SourceMissing", format!("“{name}” is not in the library right now; users do not see it until it returns."), id),
                Some(i) if viewer.is_some() && !visible.contains_key(&source) => warn("ItemInaccessible", format!("“{}” is not visible to your account, so this preview cannot show it.", i.name), id),
                Some(_) => {}
            }
            match (node, &ctx, visible.get(&source)) {
                (NodeRef::Season(s), Some(ctx), Some(series)) => {
                    let of = |e: &crate::timeline::EpisodeKey| ctx.season_key_of(*series, e) == s.season_number && s.includes(e.episode);
                    if !ctx.season_exists(*series, s.season_number) {
                        warn("SeasonMissing", format!("{name} has no season {} in the library.", s.season_number), id);
                    } else if s.is_ranged() && !ctx.source.episodes(*series).iter().any(of) {
                        let range = s.range_label().unwrap_or_default().to_lowercase();
                        warn("RangeEmpty", format!("{name} season {} has no episodes in the range {range}, so this entry shows nothing.", s.season_number), id);
                    }
                }
                (NodeRef::Item(i), ctx, _) => {
                    if ctx.as_ref().is_some_and(|c| c.is_duplicate(i)) {
                        warn("DuplicateEntry", format!("“{name}” is listed more than once in this order; only the first is shown."), id);
                    }
                    if let Some(a) = &i.anchor {
                        let series = title(a.source_id);
                        let place = format!("{series} season {}, episode {}", a.season, a.episode);
                        if a.season < 0 {
                            warn("AnchorUnnumberedSeason", format!("“{name}” is placed by an unnumbered season of {series}; that reference can move when seasons change."), id);
                        }
                        let (Some(_), Some(ctx), Some(host)) = (item(a.source_id), ctx, visible.get(&a.source_id)) else {
                            if item(a.source_id).is_none() {
                                warn("AnchorSourceMissing", format!("“{name}” is placed after/before {place}, but {series} is not in the library; it keeps its own place."), id);
                            }
                            continue;
                        };
                        let exists = || ctx.source.episodes(*host).iter().any(|e| e.episode == Some(a.episode) && ctx.season_key_of(*host, e) == a.season);
                        if !ctx.season_exists(*host, a.season) {
                            warn("AnchorSeasonMissing", format!("“{name}” is placed at {place}, but that season is not in the library; it keeps its own place."), id);
                        } else if ctx.host(i).is_none() {
                            warn("AnchorHostNotInView", format!("“{name}” is placed at {place}, but this order does not show that season (or hides it), so the item keeps its own place. Add the season or series to this order."), id);
                        } else if !exists() {
                            warn("AnchorEpisodeMissing", format!("Episode {} of {series} season {} is not in the library; “{name}” still sits by number among the episodes that are.", a.episode, a.season), id);
                        }
                    }
                }
                _ => {}
            }
        }
        let mut positions: Vec<(f64, usize)> = Vec::new();
        for p in view.section_overrides.iter().filter(|o| !o.hidden).filter_map(|o| o.position) {
            match positions.iter_mut().find(|(q, _)| *q == p) {
                Some((_, n)) => *n += 1,
                None => positions.push((p, 1)),
            }
        }
        for (position, count) in positions.into_iter().filter(|(_, n)| *n > 1) {
            warn("PositionTie", format!("{count} sections of “{}” are given the same position ({position}); their order falls back to the order of the entries.", view.name), None);
        }
        let unnumbered = view.section_overrides.iter().filter(|o| o.key.season_number.is_some_and(|s| s < 0)).count() + view.entry_overrides.iter().filter(|o| o.key.season.is_some_and(|s| s < 0)).count();
        if unnumbered > 0 {
            warn("UnnumberedSeason", format!("“{}” has {unnumbered} setting(s) for unnumbered seasons. Their place in Jellyfin's season order can change; they can be cleared here but not created.", view.name), None);
        }
    }
    let unresolved = doc.sources.iter().filter(|s| item(s.id).is_none()).count();
    if unresolved > 0 && problems.iter().all(|p| p.code != "SourceMissing") {
        problems.push(Problem { severity: "warning", code: "SourceMissing", message: format!("{unresolved} source(s) of this franchise are missing or need approval."), view_id: None, node_id: None });
    }
    Ok(problems)
}
