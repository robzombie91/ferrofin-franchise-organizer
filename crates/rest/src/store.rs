//! What the plugin keeps, in the server's key/value store for plugins: at most 1 MiB per value and, by default, 8 MiB in all.

use crate::api::Store;
use franchise_core::json::stored;
use franchise_core::model::*;
use franchise_core::preferences::Preferences;
use franchise_core::settings::Settings;
use franchise_core::validate::validate;
use franchise_core::{text, Error, ErrorKind, Id, Result};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const INDEX: &str = "franchises";
const SETTINGS: &str = "settings";
const PREFERENCES: &str = "preferences";
/// Earlier versions kept of each franchise, and the most they may take together. The newest two are always kept.
const BACKUPS: usize = 6;
const BACKUP_BYTES: usize = 400_000;

/// A franchise as stored. The tag changes whenever its bytes do.
#[derive(Debug, Clone)]
pub struct Stored {
    pub document: Franchise,
    pub etag: String,
}

#[derive(Default)]
pub struct Memory {
    franchises: RefCell<Option<Rc<Vec<Rc<Stored>>>>>,
    settings: RefCell<Option<Rc<Settings>>>,
    /// Counts writes, for what is built from all of this.
    generation: Cell<u64>,
}

pub struct Repository<'a> {
    pub store: &'a dyn Store,
    pub memory: &'a Memory,
}

#[derive(Serialize, Deserialize)]
struct Backup {
    revision: i64,
    bytes: usize,
}

fn damaged(what: &str, why: impl std::fmt::Display) -> Error {
    Error::new(ErrorKind::Unavailable, format!("{what} cannot be read from the plugin's storage: {why}"))
}

fn not_found() -> Error {
    Error::new(ErrorKind::NotFound, "Franchise not found.")
}

fn read_document(bytes: &[u8]) -> std::result::Result<Franchise, String> {
    let doc: Franchise = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    validate(&doc)?;
    Ok(doc)
}

impl Repository<'_> {
    pub fn generation(&self) -> u64 {
        self.memory.generation.get()
    }

    pub fn put(&self, key: &str, value: Option<Vec<u8>>) -> Result<()> {
        self.memory.generation.set(self.generation() + 1);
        let full = |e| Error::new(ErrorKind::Conflict, format!("The server refused to store this: {e}. Plugins have 8 MB by default; FERROFIN_WASM_STATE_LIMIT_MB raises it."));
        self.store.set(key, value).map_err(full)
    }

    pub fn json<T: serde::de::DeserializeOwned + Default>(&self, key: &str) -> Result<T> {
        self.store.get(key).map_or_else(|| Ok(T::default()), |b| serde_json::from_slice(&b).map_err(|e| damaged(key, e)))
    }

    pub fn put_json(&self, key: &str, value: &impl Serialize) -> Result<()> {
        self.put(key, Some(serde_json::to_vec(&stored(value)).unwrap_or_default()))
    }

    // ---- franchises

    fn ids(&self) -> Result<Vec<Id>> {
        self.json(INDEX)
    }

    /// Every franchise, by name.
    pub fn all(&self) -> Result<Rc<Vec<Rc<Stored>>>> {
        if let Some(known) = &*self.memory.franchises.borrow() {
            return Ok(known.clone());
        }
        let mut all = Vec::new();
        for id in self.ids()? {
            let what = format!("Franchise {id}");
            let main = self.store.get(&key(id)).ok_or("it is gone".to_owned()).and_then(|b| read_document(&b).map(|d| (d, b)));
            let (document, bytes) = match main {
                Ok(found) => found,
                // Damaged: the newest version that can be read.
                Err(why) => self.backups(id)?.iter().rev().find_map(|b| self.backup(id, b.revision)).ok_or_else(|| damaged(&what, why))?,
            };
            all.push(Rc::new(Stored { etag: tag(&document, &bytes), document }));
        }
        all.sort_by_key(|s| (text::order_key(&s.document.name), s.document.id));
        let all = Rc::new(all);
        *self.memory.franchises.borrow_mut() = Some(all.clone());
        Ok(all)
    }

    pub fn find(&self, id: Id) -> Result<Option<Rc<Stored>>> {
        Ok(self.all()?.iter().find(|s| s.document.id == id).cloned())
    }

    pub fn require(&self, id: Id) -> Result<Rc<Stored>> {
        self.find(id)?.ok_or_else(not_found)
    }

    fn backups(&self, id: Id) -> Result<Vec<Backup>> {
        self.json(&format!("backups:{id}"))
    }

    fn backup(&self, id: Id, revision: i64) -> Option<(Franchise, Vec<u8>)> {
        let bytes = self.store.get(&format!("backup:{id}:{revision}"))?;
        read_document(&bytes).ok().map(|d| (d, bytes))
    }

    /// Stores a document as it is, with the lowest schema that can hold it, and keeps a copy.
    fn write(&self, mut document: Franchise) -> Result<Rc<Stored>> {
        document.schema_version = document.required_schema();
        validate(&document).map_err(Error::invalid)?;
        let id = document.id;
        let bytes = serde_json::to_vec(&document.to_json()).unwrap_or_default();
        self.memory.franchises.take();
        self.put(&key(id), Some(bytes.clone()))?;
        let mut ids = self.ids()?;
        if !ids.contains(&id) {
            ids.push(id);
            self.put_json(INDEX, &ids)?;
        }
        // The change is stored; a copy that does not fit is not a reason to say it was not.
        let _ = self.keep(id, document.revision, &bytes);
        Ok(Rc::new(Stored { etag: tag(&document, &bytes), document }))
    }

    fn keep(&self, id: Id, revision: i64, bytes: &[u8]) -> Result<()> {
        let mut backups = self.backups(id)?;
        backups.retain(|b| b.revision != revision);
        backups.push(Backup { revision, bytes: bytes.len() });
        backups.sort_by_key(|b| b.revision);
        while backups.len() > 2 && (backups.len() > BACKUPS || backups.iter().map(|b| b.bytes).sum::<usize>() > BACKUP_BYTES) {
            let old = backups.remove(0);
            self.put(&format!("backup:{id}:{}", old.revision), None)?;
        }
        self.put(&format!("backup:{id}:{revision}"), Some(bytes.to_vec()))?;
        self.put_json(&format!("backups:{id}"), &backups)
    }

    pub fn create(&self, document: Franchise) -> Result<Rc<Stored>> {
        if self.find(document.id)?.is_some() {
            return Err(Error::new(ErrorKind::Conflict, "Franchise already exists."));
        }
        self.write(Franchise { revision: 1, ..document })
    }

    /// Stores a franchise from an export or from the Jellyfin plugin, revision and all. Without `replace` a franchise that is
    /// there stays; then `None`.
    pub fn restore(&self, document: Franchise, replace: bool) -> Result<Option<Rc<Stored>>> {
        if self.ids()?.contains(&document.id) && !replace {
            return Ok(None);
        }
        self.write(document).map(Some)
    }

    fn current(&self, id: Id, if_match: Option<&str>) -> Result<Rc<Stored>> {
        let current = self.require(id)?;
        match if_match.map(str::trim).filter(|m| !m.is_empty()) {
            None => Err(Error::new(ErrorKind::PreconditionRequired, "An If-Match header is required.")),
            Some(m) if m == current.etag => Ok(current),
            Some(_) => Err(Error::new(ErrorKind::PreconditionFailed, "The franchise changed since it was read.")),
        }
    }

    pub fn update(&self, id: Id, if_match: Option<&str>, change: impl FnOnce(&Franchise) -> Result<Franchise>) -> Result<Rc<Stored>> {
        let current = self.current(id, if_match)?;
        let next = change(&current.document)?;
        self.write(Franchise { id, revision: current.document.revision + 1, ..next })
    }

    /// The plugin's own change, on whatever is stored now.
    pub fn amend(&self, id: Id, change: impl FnOnce(&mut Franchise)) -> Result<Rc<Stored>> {
        let mut document = self.require(id)?.document.clone();
        change(&mut document);
        document.revision += 1;
        self.write(document)
    }

    /// Takes back the change that made revision `applied` out of `before`, unless something else was changed since.
    pub fn revert(&self, id: Id, before: i64, applied: i64) -> Result<Rc<Stored>> {
        let current = self.require(id)?;
        let gone = || Error::new(ErrorKind::Conflict, "That version is no longer among the franchise's backups, so it cannot be undone here.");
        let written = self.backup(id, applied).ok_or_else(gone)?.0;
        let previous = self.backup(id, before).ok_or_else(gone)?.0;
        let now = &current.document;
        if (&now.name, &now.sources, &now.views) != (&written.name, &written.sources, &written.views) {
            return Err(Error::new(ErrorKind::PreconditionFailed, "The franchise was changed after the template was applied, so Undo is no longer available."));
        }
        self.write(Franchise { name: previous.name, sources: previous.sources, views: previous.views, revision: now.revision + 1, ..now.clone() })
    }

    pub fn check_match(&self, id: Id, if_match: Option<&str>) -> Result<Rc<Stored>> {
        self.current(id, if_match)
    }

    pub fn delete(&self, id: Id) -> Result<()> {
        let mut ids = self.ids()?;
        ids.retain(|i| *i != id);
        self.memory.franchises.take();
        self.put_json(INDEX, &ids)?;
        for b in self.backups(id)? {
            self.put(&format!("backup:{id}:{}", b.revision), None)?;
        }
        self.put(&format!("backups:{id}"), None)?;
        self.put(&key(id), None)
    }

    // ---- settings

    pub fn settings(&self) -> Result<Rc<Settings>> {
        if let Some(known) = &*self.memory.settings.borrow() {
            return Ok(known.clone());
        }
        let settings: Rc<Settings> = Rc::new(self.json(SETTINGS)?);
        *self.memory.settings.borrow_mut() = Some(settings.clone());
        Ok(settings)
    }

    pub fn has_settings(&self) -> bool {
        self.store.get(SETTINGS).is_some()
    }

    pub fn change_settings<T>(&self, change: impl FnOnce(&mut Settings) -> Result<T>) -> Result<T> {
        let mut settings = (*self.settings()?).clone();
        let result = change(&mut settings)?;
        self.set_settings(&settings)?;
        Ok(result)
    }

    pub fn set_settings(&self, settings: &Settings) -> Result<()> {
        self.memory.settings.take();
        self.put_json(SETTINGS, settings)
    }

    // ---- preferences

    pub fn preferences(&self, user: Id) -> Result<Preferences> {
        self.store.get(&format!("{PREFERENCES}:{user}")).map_or_else(|| Ok(Preferences::default()), |b| Preferences::read(&b))
    }

    pub fn set_preferences(&self, user: Id, preferences: &Preferences) -> Result<()> {
        // The store cannot be listed, so the users are.
        let mut users: Vec<Id> = self.json(PREFERENCES)?;
        if !users.contains(&user) {
            users.push(user);
            self.put_json(PREFERENCES, &users)?;
        }
        self.put_json(&format!("{PREFERENCES}:{user}"), preferences)
    }

    /// Every user's saved view of a franchise that is gone.
    pub fn forget_preferences(&self, franchise: Id) -> Result<()> {
        for user in self.json::<Vec<Id>>(PREFERENCES)? {
            if let Ok(mut p) = self.preferences(user) {
                if p.forget(franchise) {
                    self.set_preferences(user, &p)?;
                }
            }
        }
        Ok(())
    }
}

fn key(id: Id) -> String {
    format!("franchise:{id}")
}

fn tag(document: &Franchise, bytes: &[u8]) -> String {
    format!("\"r{}-{}\"", document.revision, &text::sha256(bytes)[..16])
}
