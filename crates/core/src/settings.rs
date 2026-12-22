//! How each franchise is presented: library cards, artwork, modes. Kept apart from the franchise documents, in the form of
//! the C# plugin's settings.json. Fields this version does not know are kept.

use crate::preferences::MODES;
use crate::{text, Error, ErrorKind, Id, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const VIEWERS: [&str; 3] = ["all", "seasons", "disabled"];
const MAX_SORT_NAME: usize = 200;
const MAX_DESCRIPTION: usize = 4000;

/// A library an administrator chose for a franchise's card. The paths follow it when it is renamed, which changes its id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayLibrary {
    pub id: Id,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub locations: Option<Vec<String>>,
}

/// An uploaded image. The file itself is stored under its name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomImage {
    pub file: String,
    pub sha256: String,
    pub bytes: usize,
    pub width: u32,
    pub height: u32,
    pub content_type: String,
}

impl CustomImage {
    pub fn version(&self) -> &str {
        self.sha256.get(..12).unwrap_or(&self.sha256)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Artwork {
    pub poster_source_id: Option<Id>,
    pub backdrop_source_id: Option<Id>,
    pub poster_custom: Option<CustomImage>,
    pub backdrop_custom: Option<CustomImage>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Modes {
    pub hidden: Vec<String>,
    pub default: Option<String>,
}

/// What a new franchise starts with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Defaults {
    pub show_in_library: bool,
    pub hide_originals: bool,
    pub display_libraries: Option<Vec<DisplayLibrary>>,
    pub hidden_modes: Option<Vec<String>>,
    pub default_mode: Option<String>,
    pub inline_viewer: String,
    pub match_collection: bool,
}

impl Default for Defaults {
    fn default() -> Self {
        Self { show_in_library: true, hide_originals: false, display_libraries: None, hidden_modes: None, default_mode: None, inline_viewer: "seasons".into(), match_collection: false }
    }
}

fn unset<T: Default + PartialEq>(v: &Option<T>) -> bool {
    v.as_ref().is_none_or(|v| *v == T::default())
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    hide_originals: Option<BTreeSet<Id>>,
    not_in_library: Option<BTreeSet<Id>>,
    #[serde(skip_serializing_if = "unset")]
    descriptions: Option<BTreeMap<Id, String>>,
    #[serde(skip_serializing_if = "unset")]
    display_libraries: Option<BTreeMap<Id, Vec<DisplayLibrary>>>,
    #[serde(skip_serializing_if = "unset")]
    sort_names: Option<BTreeMap<Id, String>>,
    #[serde(skip_serializing_if = "unset")]
    artwork: Option<BTreeMap<Id, Artwork>>,
    #[serde(skip_serializing_if = "unset")]
    modes: Option<BTreeMap<Id, Modes>>,
    #[serde(skip_serializing_if = "unset")]
    inline_viewer: Option<BTreeMap<Id, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    new_franchise_defaults: Option<Defaults>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// `None` leaves a part as it is.
#[derive(Debug, Clone, Default)]
pub struct Change {
    pub show_in_library: Option<bool>,
    pub hide_originals: Option<bool>,
    pub description: Option<String>,
    pub sort_name: Option<String>,
    pub display_libraries: Option<Vec<DisplayLibrary>>,
    pub artwork: Option<Artwork>,
    pub hidden_modes: Option<Vec<String>>,
    /// Empty: no default.
    pub default_mode: Option<String>,
    pub inline_viewer: Option<String>,
}

/// The parts of a franchise's settings that the defaults cover, by the names the API uses.
pub const FIELDS: [&str; 4] = ["card", "libraries", "modes", "viewer"];

fn quoted(canonical: &str) -> String {
    format!("\"{}\"", &text::sha256(canonical.as_bytes())[..16])
}

fn set<T: PartialEq>(map: &mut Option<BTreeMap<Id, T>>, id: Id, value: Option<T>) {
    let map = map.get_or_insert_default();
    match value {
        Some(v) => map.insert(id, v),
        None => map.remove(&id),
    };
}

fn toggle(set: &mut Option<BTreeSet<Id>>, id: Id, on: bool) {
    let set = set.get_or_insert_default();
    if on { set.insert(id) } else { set.remove(&id) };
}

fn normal_libraries(mut libraries: Vec<DisplayLibrary>) -> Vec<DisplayLibrary> {
    libraries.retain(|l| !l.id.is_empty());
    libraries.sort_by_key(|l| l.id);
    libraries.dedup_by_key(|l| l.id);
    libraries
}

/// Checks mode names; `None` stays `None`, an empty default means no default.
fn normal_modes(hidden: Option<Vec<String>>, default: Option<String>) -> Result<(Option<Vec<String>>, Option<String>)> {
    let unknown = |m: &str| Error::invalid(format!("\"{m}\" is not a viewing mode."));
    let hidden: Option<Vec<String>> = hidden.map(|h| h.iter().map(|m| m.trim().to_owned()).collect());
    if let Some(bad) = hidden.iter().flatten().find(|m| !MODES.contains(&m.as_str())) {
        return Err(unknown(bad));
    }
    let has = |m: &str| hidden.iter().flatten().any(|h| h == m);
    if MODES.iter().all(|m| has(m)) {
        return Err(Error::invalid("At least one viewing mode must stay enabled."));
    }
    let default = default.map(|d| d.trim().to_owned());
    if let Some(d) = default.as_deref().filter(|d| !d.is_empty()) {
        if !MODES.contains(&d) {
            return Err(unknown(d));
        }
        if has(d) {
            return Err(Error::invalid("The default viewing mode cannot be a hidden mode."));
        }
    }
    let ordered = hidden.as_ref().map(|_| MODES.iter().filter(|m| has(m)).map(|m| m.to_string()).collect());
    Ok((ordered, default))
}

fn checked_viewer(viewer: &str) -> Result<String> {
    let viewer = viewer.trim();
    if VIEWERS.contains(&viewer) { Ok(viewer.into()) } else { Err(Error::invalid(format!("\"{viewer}\" is not an inline viewer setting."))) }
}

impl Settings {
    pub fn hides_originals(&self, franchise: Id) -> bool {
        self.hide_originals.as_ref().is_some_and(|h| h.contains(&franchise))
    }

    pub fn shows_card(&self, franchise: Id) -> bool {
        !self.not_in_library.as_ref().is_some_and(|n| n.contains(&franchise))
    }

    pub fn description(&self, franchise: Id) -> Option<&str> {
        self.descriptions.as_ref()?.get(&franchise).map(String::as_str).filter(|d| !d.is_empty())
    }

    pub fn display_libraries(&self, franchise: Id) -> &[DisplayLibrary] {
        self.display_libraries.as_ref().and_then(|d| d.get(&franchise)).map_or(&[], Vec::as_slice)
    }

    pub fn sort_name(&self, franchise: Id) -> Option<&str> {
        self.sort_names.as_ref()?.get(&franchise).map(String::as_str)
    }

    pub fn artwork(&self, franchise: Id) -> Artwork {
        self.artwork.as_ref().and_then(|a| a.get(&franchise)).cloned().unwrap_or_default()
    }

    /// The hidden modes in display order, and the default one.
    pub fn modes(&self, franchise: Id) -> Modes {
        let m = self.modes.as_ref().and_then(|m| m.get(&franchise)).cloned().unwrap_or_default();
        Modes { hidden: MODES.iter().filter(|n| m.hidden.iter().any(|h| h == *n)).map(|n| n.to_string()).collect(), default: m.default }
    }

    pub fn inline_viewer(&self, franchise: Id) -> &str {
        self.inline_viewer.as_ref().and_then(|v| v.get(&franchise)).map(String::as_str).filter(|v| VIEWERS.contains(v)).unwrap_or("all")
    }

    pub fn defaults(&self) -> Defaults {
        self.new_franchise_defaults.clone().unwrap_or_default()
    }

    pub fn has_own_defaults(&self) -> bool {
        self.new_franchise_defaults.is_some()
    }

    pub fn defaults_version(&self) -> String {
        quoted(&self.new_franchise_defaults.as_ref().map_or_else(|| "builtin".into(), |d| serde_json::to_string(d).unwrap_or_default()))
    }

    /// `None` goes back to the built-in ones.
    pub fn set_defaults(&mut self, defaults: Option<Defaults>, if_match: Option<&str>) -> Result<()> {
        let clean = defaults
            .map(|d| {
                let (hidden_modes, default_mode) = normal_modes(Some(d.hidden_modes.unwrap_or_default()), d.default_mode)?;
                Ok(Defaults {
                    show_in_library: d.show_in_library,
                    hide_originals: d.hide_originals && d.show_in_library,
                    display_libraries: Some(normal_libraries(d.display_libraries.unwrap_or_default())),
                    hidden_modes,
                    default_mode: default_mode.filter(|m| !m.is_empty()),
                    inline_viewer: checked_viewer(if d.inline_viewer.trim().is_empty() { "seasons" } else { &d.inline_viewer })?,
                    match_collection: d.match_collection,
                })
            })
            .transpose()?;
        if if_match.map(str::trim).is_some_and(|m| !m.is_empty() && m != self.defaults_version()) {
            return Err(Error::new(ErrorKind::PreconditionFailed, "The new franchise defaults changed since they were read. Reload them and apply your changes again."));
        }
        self.new_franchise_defaults = clean;
        Ok(())
    }

    /// Which of [`FIELDS`] differ from the defaults.
    pub fn differences(&self, id: Id, fields: &[&'static str]) -> Vec<&'static str> {
        let d = self.defaults();
        let ids = |l: &[DisplayLibrary]| l.iter().map(|l| l.id).collect::<BTreeSet<_>>();
        let differs = |field: &str| match field {
            "card" => self.shows_card(id) != d.show_in_library || self.hides_originals(id) != (d.hide_originals && d.show_in_library),
            "libraries" => ids(self.display_libraries(id)) != ids(d.display_libraries.as_deref().unwrap_or_default()),
            "modes" => {
                let m = self.modes(id);
                m.hidden != d.hidden_modes.clone().unwrap_or_default() || m.default != d.default_mode
            }
            _ => self.inline_viewer(id) != d.inline_viewer,
        };
        fields.iter().copied().filter(|f| differs(f)).collect()
    }

    /// Sets parts of a franchise to the defaults. Descriptions, sort names and artwork are never touched.
    pub fn apply_defaults(&mut self, id: Id, fields: &[&str]) -> Result<()> {
        let d = self.defaults();
        let has = |f| fields.contains(&f);
        let change = Change {
            show_in_library: has("card").then_some(d.show_in_library),
            hide_originals: has("card").then_some(d.hide_originals && d.show_in_library),
            display_libraries: has("libraries").then(|| d.display_libraries.unwrap_or_default()),
            hidden_modes: has("modes").then(|| d.hidden_modes.unwrap_or_default()),
            default_mode: has("modes").then(|| d.default_mode.unwrap_or_default()),
            inline_viewer: has("viewer").then_some(d.inline_viewer),
            ..Change::default()
        };
        self.apply(id, change, None)
    }

    /// Changes whenever any setting of the franchise does.
    pub fn version(&self, id: Id) -> String {
        let a = self.artwork(id);
        let images = [&a.poster_custom, &a.backdrop_custom].map(|i| i.as_ref().map(|i| &i.sha256));
        let all = (self.hides_originals(id), self.shows_card(id), self.description(id), self.sort_name(id), self.display_libraries(id), a.poster_source_id, a.backdrop_source_id, images, self.modes(id), self.inline_viewer(id));
        quoted(&serde_json::to_string(&all).unwrap_or_default())
    }

    /// All of a change or, if any part is invalid, none of it.
    pub fn apply(&mut self, id: Id, change: Change, if_match: Option<&str>) -> Result<()> {
        let description = change.description.map(|d| d.trim().to_owned());
        if description.as_deref().is_some_and(|d| text::len16(d) > MAX_DESCRIPTION) {
            return Err(Error::invalid(format!("A description is at most {MAX_DESCRIPTION} characters.")));
        }
        let sort_name = change.sort_name.map(|d| d.trim().to_owned());
        if sort_name.as_deref().is_some_and(|d| text::len16(d) > MAX_SORT_NAME) {
            return Err(Error::invalid(format!("A sort name is at most {MAX_SORT_NAME} characters.")));
        }
        if sort_name.iter().flat_map(|s| s.chars()).any(char::is_control) {
            return Err(Error::invalid("A sort name cannot contain control characters (line breaks, tabs and the like)."));
        }
        let (hidden, default) = normal_modes(change.hidden_modes, change.default_mode)?;
        let viewer = change.inline_viewer.as_deref().map(checked_viewer).transpose()?;
        let old = self.modes(id);
        let modes = Modes { hidden: hidden.unwrap_or(old.hidden), default: default.map_or(old.default, |d| Some(d).filter(|d| !d.is_empty())) };
        if if_match.map(str::trim).is_some_and(|m| !m.is_empty() && m != self.version(id)) {
            return Err(Error::new(ErrorKind::PreconditionFailed, "The presentation settings changed since they were read. Reload them and apply your changes again."));
        }
        if modes.default.as_ref().is_some_and(|d| modes.hidden.contains(d)) {
            return Err(Error::invalid("The default viewing mode cannot be a hidden mode."));
        }
        if let Some(show) = change.show_in_library {
            toggle(&mut self.not_in_library, id, !show);
        }
        if let Some(hide) = change.hide_originals {
            toggle(&mut self.hide_originals, id, hide);
        }
        if let Some(d) = description {
            set(&mut self.descriptions, id, Some(d).filter(|d| !d.is_empty()));
        }
        if let Some(s) = sort_name {
            set(&mut self.sort_names, id, Some(s).filter(|s| !s.is_empty()));
        }
        if let Some(l) = change.display_libraries {
            set(&mut self.display_libraries, id, Some(normal_libraries(l)).filter(|l| !l.is_empty()));
        }
        if let Some(a) = change.artwork {
            set(&mut self.artwork, id, Some(a).filter(|a| *a != Artwork::default()));
        }
        set(&mut self.modes, id, Some(modes).filter(|m| *m != Modes::default()));
        if let Some(v) = viewer {
            set(&mut self.inline_viewer, id, Some(v).filter(|v| v != "all"));
        }
        Ok(())
    }

    pub fn forget(&mut self, id: Id) {
        toggle(&mut self.hide_originals, id, false);
        toggle(&mut self.not_in_library, id, false);
        set(&mut self.descriptions, id, None);
        set(&mut self.display_libraries, id, None);
        set(&mut self.sort_names, id, None);
        set(&mut self.artwork, id, None);
        set(&mut self.modes, id, None);
        set(&mut self.inline_viewer, id, None);
    }
}
