//! App to split whole-disc FLAC files into tracks.

// Link to the library dynamically in debug builds, and statically in release builds.
#[cfg(all(debug_assertions, not(target_env = "musl")))]
use flac_tracksplit_dylib as _;

mod album;
mod app;
mod settings;
mod split;

pub use app::{Action, App};
pub use settings::Settings;

/// The title of the app's window.
pub const TITLE: &str = "flac-tracksplit";
