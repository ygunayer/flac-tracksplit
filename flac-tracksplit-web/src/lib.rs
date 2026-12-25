//! The part of the web page that isn't JavaScript.
//!
//! The page sends [Request]s as JSON to a [Session], and gets a [Response]
//! back. The contents of files don't go through these: see [Host].

mod session;
#[cfg(target_arch = "wasm32")]
mod wasm;
mod zip;

pub use session::{Host, Request, Response, Session};
