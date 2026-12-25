//! App to split whole-disc FLAC files into tracks.

mod album;
mod app;
mod split;

pub use app::{Action, App, set_style};

/// The title of the app's window.
pub const TITLE: &str = "flac-tracksplit (unofficial fork)";
