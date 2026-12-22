//! Uploaded posters and backdrops. The server takes at most 1 MiB per request and value, so the web client shrinks an image
//! before it sends it.

use crate::store::Repository;
use franchise_core::image::{inspect, Info};
use franchise_core::settings::{Artwork, CustomImage};
use franchise_core::{text, Error, Id, Result};
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// So that an image still fits a request as base64, for exports.
pub const MAX_BYTES: usize = 700 * 1024;
const WAITING: usize = 8;
const LIFETIME: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Poster,
    Backdrop,
}

impl Slot {
    pub const BOTH: [Self; 2] = [Self::Poster, Self::Backdrop];

    pub fn name(self) -> &'static str {
        if self == Self::Poster { "poster" } else { "backdrop" }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::BOTH.into_iter().find(|s| s.name().eq_ignore_ascii_case(name))
    }

    pub fn custom(self, art: &Artwork) -> Option<&CustomImage> {
        if self == Self::Poster { art.poster_custom.as_ref() } else { art.backdrop_custom.as_ref() }
    }

    pub fn source(self, art: &Artwork) -> Option<Id> {
        if self == Self::Poster { art.poster_source_id } else { art.backdrop_source_id }
    }
}

struct Upload {
    token: Id,
    at: Instant,
    data: Vec<u8>,
    info: Info,
}

/// Uploads that no saved change refers to yet. Lost with the instance, which the client reports as expired.
#[derive(Default)]
pub struct Staging(RefCell<Vec<Upload>>);

fn check(data: &[u8]) -> Result<Info> {
    if data.len() > MAX_BYTES {
        return Err(Error::invalid(format!("The file is too large; at most {} KB is accepted.", MAX_BYTES / 1024)));
    }
    inspect(data)
}

impl Staging {
    pub fn stage(&self, data: &[u8]) -> Result<(Id, Info)> {
        let info = check(data)?;
        let mut waiting = self.0.borrow_mut();
        waiting.retain(|u| u.at.elapsed() < LIFETIME);
        if waiting.len() >= WAITING {
            waiting.remove(0);
        }
        let token = Id::random();
        waiting.push(Upload { token, at: Instant::now(), data: data.to_vec(), info: info.clone() });
        Ok((token, info))
    }

    /// Stores an upload under a name made from its content. Nothing shows it until the settings refer to it.
    pub fn commit(&self, repository: &Repository, franchise: Id, slot: Slot, token: &str) -> Result<CustomImage> {
        let token: Id = token.parse().map_err(|()| Error::invalid("The upload reference is not valid."))?;
        let waiting = self.0.borrow();
        let upload = waiting.iter().find(|u| u.token == token && u.at.elapsed() < LIFETIME);
        let upload = upload.ok_or_else(|| Error::invalid("The upload is no longer available (it expires after an hour). Choose the file again."))?;
        put(repository, franchise, slot, &upload.data, &upload.info)
    }

    pub fn release(&self, token: &str) {
        self.0.borrow_mut().retain(|u| u.token.to_string() != token);
    }
}

fn key(franchise: Id, file: &str) -> String {
    format!("artwork:{franchise}:{file}")
}

fn put(repository: &Repository, franchise: Id, slot: Slot, data: &[u8], info: &Info) -> Result<CustomImage> {
    let sha256 = text::sha256(data);
    let file = format!("{}-{}.{}", slot.name(), &sha256[..12], info.extension);
    repository.put(&key(franchise, &file), Some(data.to_vec()))?;
    Ok(CustomImage { file, sha256, bytes: data.len(), width: info.width, height: info.height, content_type: info.content_type.into() })
}

/// An image that comes with an import.
pub fn import(repository: &Repository, franchise: Id, slot: Slot, data: &[u8]) -> Result<CustomImage> {
    put(repository, franchise, slot, data, &check(data)?)
}

pub fn read(repository: &Repository, franchise: Id, image: &CustomImage) -> Option<Vec<u8>> {
    repository.store.get(&key(franchise, &image.file)).filter(|d| d.len() == image.bytes)
}

/// Removes the images `old` refers to and `new` does not.
pub fn prune(repository: &Repository, franchise: Id, old: &Artwork, new: &Artwork) {
    for image in Slot::BOTH.into_iter().filter_map(|s| s.custom(old)) {
        if Slot::BOTH.into_iter().filter_map(|s| s.custom(new)).all(|n| n.file != image.file) {
            let _ = repository.put(&key(franchise, &image.file), None);
        }
    }
}
