//! What each user chose on the franchise pages.

use crate::{text, Date, Error, ErrorKind, Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MODES: [&str; 4] = ["flat", "grouped", "manual", "chronological"];
const MAX_PER_USER: usize = 500;
const SCHEMA: i32 = 1;

type Texts = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    #[serde(default)]
    pub view_id: Option<Id>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub updated: Option<Date>,
    #[serde(default)]
    pub rev: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layouts: Option<Texts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entries: Option<Texts>,
}

impl Choice {
    pub fn is_empty(&self) -> bool {
        let none = |t: &Option<Texts>| t.as_ref().is_none_or(BTreeMap::is_empty);
        self.view_id.is_none() && self.mode.is_none() && none(&self.layouts) && none(&self.entries)
    }
}

/// One user's file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    schema_version: i32,
    // C# keys these by the id without dashes.
    franchises: BTreeMap<String, Choice>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self { schema_version: SCHEMA, franchises: BTreeMap::new() }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Change {
    pub view_id: Option<Id>,
    pub mode: Option<String>,
    pub if_rev: Option<i64>,
    pub layouts: Option<Texts>,
    pub entries: Option<Texts>,
}

fn valid_mode(mode: &str) -> bool {
    MODES.contains(&mode)
}

fn valid_layout(key: &str, value: &str) -> bool {
    let of = |key: &str| valid_mode(key.strip_prefix("inline.").unwrap_or(key));
    let (key, values): (bool, &[&str]) = if let Some(k) = key.strip_prefix("viewer.") {
        (valid_mode(k), &["collapsed", "expanded"])
    } else if let Some(k) = key.strip_prefix("poster.") {
        (of(k), &["landscape", "portrait"])
    } else if let Some(k) = key.strip_prefix("art.") {
        (of(k), &["original", "uniform"])
    } else {
        (of(key), &["list", "grid", "carousel"])
    };
    key && values.contains(&value)
}

impl Preferences {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let file: Option<Self> = serde_json::from_slice(bytes).ok();
        file.filter(|f| f.schema_version <= SCHEMA)
            .ok_or_else(|| Error::new(ErrorKind::Conflict, "Your saved views could not be read, so they are not being changed. An administrator can repair or remove the preferences file."))
    }

    pub fn get(&self, franchise: Id) -> Choice {
        self.franchises.get(&franchise.to_string()).cloned().unwrap_or_default()
    }

    /// Applies a change made on top of revision `if_rev`. `Err` holds the present choice when that is no longer the revision.
    pub fn set(&mut self, franchise: Id, change: Change, if_rev: i64) -> Result<std::result::Result<Choice, Choice>> {
        for (mode, key) in change.entries.iter().flatten() {
            if !valid_mode(mode) || key.trim().is_empty() || text::len16(key) > 80 || key.chars().any(char::is_control) {
                return Err(Error::invalid("entries must map a viewing mode to an entry key of at most 80 characters."));
            }
        }
        if change.layouts.iter().flatten().any(|(k, v)| !valid_layout(k, v)) {
            return Err(Error::invalid("layouts must map flat, grouped, manual or chronological (or inline. and one of them) to list, grid or carousel, or viewer. and one of them to collapsed or expanded, or poster. (or poster.inline.) and one of them to landscape or portrait, or art. (or art.inline.) and one of them to original or uniform."));
        }
        if change.mode.as_deref().is_some_and(|m| !valid_mode(m)) {
            return Err(Error::invalid("mode must be flat, grouped, manual or chronological."));
        }
        if change.view_id == Some(Id::default()) {
            return Err(Error::invalid("viewId is not valid."));
        }
        let old = self.get(franchise);
        if if_rev != old.rev {
            return Ok(Err(old));
        }
        let merged = |a: &Option<Texts>, b: Option<Texts>| {
            let mut all = a.clone().unwrap_or_default();
            all.extend(b.unwrap_or_default());
            (!all.is_empty()).then_some(all)
        };
        let next = Choice {
            view_id: change.view_id.or(old.view_id),
            mode: change.mode.or_else(|| old.mode.clone()),
            updated: Some(Date::now()),
            rev: old.rev + 1,
            layouts: merged(&old.layouts, change.layouts),
            entries: merged(&old.entries, change.entries),
        };
        let shown = |c: &Choice| Choice { updated: None, rev: 0, ..c.clone() };
        if shown(&old) == shown(&next) {
            return Ok(Ok(old));
        }
        self.franchises.insert(franchise.to_string(), next.clone());
        // The least valuable go first: empty ones, then those unchanged longest.
        while self.franchises.len() > MAX_PER_USER {
            let Some(drop) = self.franchises.iter().min_by_key(|(_, c)| (!c.is_empty(), c.updated)).map(|(k, _)| k.clone()) else { break };
            self.franchises.remove(&drop);
        }
        Ok(Ok(next))
    }

    pub fn clear(&mut self, franchise: Id, if_rev: i64) -> std::result::Result<Choice, Choice> {
        let old = self.get(franchise);
        if if_rev != old.rev {
            return Err(old);
        }
        if old.is_empty() {
            return Ok(old);
        }
        let next = Choice { updated: Some(Date::now()), rev: old.rev + 1, ..Choice::default() };
        self.franchises.insert(franchise.to_string(), next.clone());
        Ok(next)
    }

    /// Whether there was anything to forget.
    pub fn forget(&mut self, franchise: Id) -> bool {
        self.franchises.remove(&franchise.to_string()).is_some()
    }
}
