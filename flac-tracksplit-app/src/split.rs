//! Splitting of an album in the background.

use crate::album::Album;
use anyhow::{Context, bail};
use flac_tracksplit::{Disc, PlannedTrack};
use std::{
    ffi::OsString,
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
};

/// The same as the command line program's default.
const METADATA_PADDING: u32 = 2000;

/// An album that is being split on another thread.
pub struct Split {
    pub total: usize,
    done: Arc<AtomicUsize>,
    // This is only `None` once dropped or finished.
    thread: Option<JoinHandle<anyhow::Result<()>>>,
}

impl Split {
    /// Start to split an album.
    pub fn start(album: &Album, tracks: Vec<PlannedTrack>) -> anyhow::Result<Self> {
        let disc = album.reopen()?;
        let source = album.path.clone();
        let total = tracks.len();
        let done = Arc::new(AtomicUsize::new(0));
        let count = done.clone();
        let thread = thread::Builder::new().spawn(move || {
            write_tracks(disc, &source, &tracks, || {
                count.fetch_add(1, Ordering::Relaxed);
            })
        })?;
        Ok(Self {
            total,
            done,
            thread: Some(thread),
        })
    }

    /// The number of tracks written so far.
    pub fn done(&self) -> usize {
        self.done.load(Ordering::Relaxed)
    }

    /// Get the result if it's finished.
    pub fn poll(&mut self) -> Option<anyhow::Result<()>> {
        let thread = self.thread.take_if(|thread| thread.is_finished())?;
        Some(
            thread
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Splitting stopped unexpectedly"))),
        )
    }
}

impl Drop for Split {
    /// Don't leave an incomplete album behind when closing the app.
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn write_tracks(
    mut disc: Disc,
    source: &Path,
    tracks: &[PlannedTrack],
    on_track: impl Fn(),
) -> anyhow::Result<()> {
    if let Some(track) = tracks.iter().find(|t| is_same_file(&t.path, source)) {
        bail!("Can't replace {} while splitting it", track.path.display());
    }
    for track in tracks {
        let path = &track.path;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("Can't create the folder {}", parent.display()))?;
        }
        // Existing files are only replaced once the new ones are complete.
        let part = part_path(path);
        write_track(&mut disc, track, &part)
            .and_then(|()| Ok(fs::rename(&part, path)?))
            .inspect_err(|_| {
                let _ = fs::remove_file(&part);
            })
            .with_context(|| format!("Can't write {}", path.display()))?;
        on_track();
    }
    Ok(())
}

fn write_track(disc: &mut Disc, track: &PlannedTrack, path: &Path) -> anyhow::Result<()> {
    disc.write_track(track, METADATA_PADDING, File::create(path)?)
}

fn part_path(path: &Path) -> PathBuf {
    let mut part = OsString::from(path);
    part.push(".part");
    part.into()
}

fn is_same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}
