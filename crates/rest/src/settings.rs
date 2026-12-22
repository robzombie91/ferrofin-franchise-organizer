//! The parts of the C# plugin's settings.json that library cards and the franchise page show. The rest of the file is ignored.

use franchise_core::Id;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

/// A library an administrator chose for a franchise's card. The paths follow it when it is renamed, which changes its id.
#[derive(Debug, Deserialize)]
pub struct DisplayLibrary {
    pub id: Id,
    #[serde(default)]
    pub locations: Option<Vec<String>>,
}

/// Nothing hidden and every card shown, unless set.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default)]
    hide_originals: Option<HashSet<Id>>,
    #[serde(default)]
    not_in_library: Option<HashSet<Id>>,
    #[serde(default)]
    descriptions: Option<HashMap<Id, String>>,
    #[serde(default)]
    display_libraries: Option<HashMap<Id, Vec<DisplayLibrary>>>,
    #[serde(default)]
    sort_names: Option<HashMap<Id, String>>,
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
}
