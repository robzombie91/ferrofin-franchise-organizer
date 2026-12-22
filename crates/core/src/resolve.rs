//! Turns a durable reference into a current item: cached id, then provider ids, then path. Automatic resolution never
//! moves a reference to a different path.

use crate::model::{MediaKind, MediaRef};
use crate::{Id, Result};
use std::collections::BTreeMap;
use std::rc::Rc;

/// Provider keys that identify a work. Others, such as TmdbCollection, are shared between items.
pub const IDENTITY_PROVIDERS: [&str; 3] = ["Tmdb", "Tvdb", "Imdb"];

/// What the resolver needs to know about a library item.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaItem {
    pub id: Id,
    pub kind: MediaKind,
    pub name: String,
    pub path: Option<String>,
    /// Identity provider ids only.
    pub provider_ids: BTreeMap<String, String>,
    pub year: Option<i32>,
}

impl MediaItem {
    /// A durable reference to this item.
    pub fn to_ref(&self) -> MediaRef {
        MediaRef { kind: self.kind, last_item_id: self.id, path: self.path.clone(), provider_ids: self.provider_ids.clone(), title: Some(self.name.clone()), year: self.year }
    }
}

/// Server-wide lookups with no user filtering. What they find must pass a visibility check before anyone sees it.
pub trait Identities {
    fn by_id(&self, kind: MediaKind, id: Id) -> Result<Option<Rc<MediaItem>>>;
    /// Every item of the kind that carries any of the provider ids, duplicates included.
    fn by_provider_ids(&self, kind: MediaKind, ids: &BTreeMap<String, String>) -> Result<Vec<Rc<MediaItem>>>;
    /// Every item of the kind at exactly this path.
    fn by_path(&self, kind: MediaKind, path: &str) -> Result<Vec<Rc<MediaItem>>>;
}

#[derive(Debug, Clone, PartialEq)]
pub enum Resolution {
    /// Exactly one verified item.
    Resolved(Rc<MediaItem>),
    /// Candidates exist but none may be chosen automatically.
    Ambiguous(Vec<Rc<MediaItem>>),
    /// One item shares the identity but is somewhere else: used only after an administrator approves it.
    ReplacementCandidate(Rc<MediaItem>),
    Missing,
}

impl Resolution {
    pub fn item(&self) -> Option<&MediaItem> {
        if let Self::Resolved(i) = self { Some(i) } else { None }
    }

    pub fn status(&self) -> &'static str {
        match self {
            Self::Resolved(_) => "Resolved",
            Self::Ambiguous(_) => "Ambiguous",
            Self::ReplacementCandidate(_) => "ReplacementCandidate",
            Self::Missing => "Missing",
        }
    }

    /// What an administrator may choose from.
    pub fn candidates(&self) -> &[Rc<MediaItem>] {
        match self {
            Self::Ambiguous(all) => all,
            Self::ReplacementCandidate(one) => std::slice::from_ref(one),
            _ => &[],
        }
    }
}

pub fn resolve(library: &impl Identities, reference: &MediaRef) -> Result<Resolution> {
    // The cached id is a hint: both the identity and the location must be verified.
    if !reference.last_item_id.is_empty() {
        if let Some(cached) = library.by_id(reference.kind, reference.last_item_id)? {
            if verifies(reference, &cached) && at_stored_path(reference, &cached) {
                return Ok(Resolution::Resolved(cached));
            }
        }
    }

    if !reference.provider_ids.is_empty() {
        let mut matches = distinct(library.by_provider_ids(reference.kind, &reference.provider_ids)?, reference.kind);
        if !matches.is_empty() {
            // Shared provider ids identify the work, not the copy. Only the original location shows continuity.
            let at_path: Vec<_> = matches.iter().filter(|i| at_stored_path(reference, i)).cloned().collect();
            if let [only] = at_path.as_slice() {
                if verifies(reference, only) {
                    return Ok(Resolution::Resolved(only.clone()));
                }
            }
            if !at_path.is_empty() || matches.len() != 1 || !verifies(reference, &matches[0]) {
                return Ok(Resolution::Ambiguous(matches));
            }
            let only = matches.remove(0);
            // A reference that was never matched has no earlier item it could be confused with.
            return Ok(if is_never_matched(reference) { Resolution::Resolved(only) } else { Resolution::ReplacementCandidate(only) });
        }
    }

    if let Some(path) = reference.path.as_deref().filter(|p| !p.is_empty()) {
        let mut at_path = distinct(library.by_path(reference.kind, path)?, reference.kind);
        at_path.retain(|i| verifies(reference, i));
        match at_path.len() {
            0 => {}
            1 => return Ok(Resolution::Resolved(at_path.remove(0))),
            _ => return Ok(Resolution::Ambiguous(at_path)),
        }
    }
    Ok(Resolution::Missing)
}

fn distinct(mut items: Vec<Rc<MediaItem>>, kind: MediaKind) -> Vec<Rc<MediaItem>> {
    let mut seen = std::collections::HashSet::new();
    items.retain(|i| i.kind == kind && seen.insert(i.id));
    items
}

pub fn is_never_matched(reference: &MediaRef) -> bool {
    reference.last_item_id.is_empty() && reference.path.as_deref().unwrap_or("").is_empty()
}

fn at_stored_path(reference: &MediaRef, item: &MediaItem) -> bool {
    reference.path.as_deref().is_some_and(|p| !p.is_empty() && item.path.as_deref() == Some(p))
}

// With provider ids: at least one in common and none in disagreement. Without any: the exact path.
fn verifies(reference: &MediaRef, item: &MediaItem) -> bool {
    if item.kind != reference.kind {
        return false;
    }
    if reference.provider_ids.is_empty() {
        return at_stored_path(reference, item);
    }
    let mut common = 0;
    for (provider, value) in &reference.provider_ids {
        let other = item.provider_ids.iter().find(|(k, _)| k.eq_ignore_ascii_case(provider)).map_or("", |(_, v)| v.trim());
        if other.is_empty() {
            continue;
        }
        if !other.eq_ignore_ascii_case(value.trim()) {
            return false;
        }
        common += 1;
    }
    common > 0
}
