//! Franchise Organizer's logic: the document model, reference resolution, the timeline engine and the browsing
//! of a view. A port of the C# plugin for Jellyfin. Nothing here knows about WASM or HTTP: the library is reached through
//! the traits [`resolve::Identities`] and [`browse::Library`], so plain `cargo test` runs all of it.

pub mod browse;
pub mod id;
pub mod model;
pub mod resolve;
pub mod time;
pub mod timeline;
pub mod validate;

pub use id::Id;
pub use time::Date;

/// Why an operation was refused (the C# plugin's `FranchiseError`, as far as reading needs it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The request is invalid (400).
    Invalid,
    /// No such thing, or nothing of it is visible to the user (404).
    NotFound,
    /// The revision the client holds is stale (412).
    PreconditionFailed,
    /// The library could not be read (502).
    Unavailable,
}

/// An expected refusal. The message is safe to return to the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub message: String,
}

impl Error {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }

    pub fn not_found() -> Self {
        Self::new(ErrorKind::NotFound, "Not found.")
    }

    /// The HTTP status of the refusal.
    pub fn status(&self) -> u16 {
        match self.kind {
            ErrorKind::Invalid => 400,
            ErrorKind::NotFound => 404,
            ErrorKind::PreconditionFailed => 412,
            ErrorKind::Unavailable => 502,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
