//! Framehand core: the data model and editing engine every surface shares
//! (UI, in-app agent, MCP server, CLI). See `plan/PLAN.md` sections 4 and 5.
//!
//! - [`time`]: rational time, never floats in the model
//! - [`timeline`]: the OTIO-inspired timeline
//! - [`commands`] and [`history`]: edits, transactions, undo/redo, conflicts
//! - [`project`]: project folders on disk with a SQLite search index
//! - [`folder`]: any of the user's folders as a project, and staying inside it
//! - [`media`]: media records; [`jobs`]: background job queue
//! - [`summary`]: compact text views for agents

pub mod commands;
pub mod effect;
pub mod folder;
pub mod history;
pub mod ids;
pub mod jobs;
pub mod media;
pub mod memory;
pub mod otio;
pub mod project;
pub mod prop;
pub mod summary;
pub mod time;
pub mod timeline;

pub use commands::{Command, Edge, EditError, PlaceMode};
pub use effect::{Effect, EffectAt, EffectKind};
pub use history::{Applied, Author, Editor, History, Transaction};
pub use time::{Frames, Range, Rational, RationalTime};
pub use timeline::{Format, Item, Timeline, Track, TrackKind};

/// Crate version, as set in `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
