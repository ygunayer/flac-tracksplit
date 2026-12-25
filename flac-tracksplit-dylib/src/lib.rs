//! The flac-tracksplit library as a dynamic library.
//!
//! Cargo can't link a dependency differently in debug and release builds. But
//! rustc only links to crates that are used, so programs link to the library
//! dynamically if they contain this, and statically otherwise:
//!
//! ```ignore
//! #[cfg(debug_assertions)]
//! use flac_tracksplit_dylib as _;
//! ```

pub use flac_tracksplit::*;
