//! Loading and splitting of an album, as asked for by the page.

use crate::zip::{ZipEntries, crc32};
use anyhow::{Context, ensure};
use flac_tracksplit::{
    CueSheet, Disc, Encoding, Placeholder, PlannedTrack, decode_cue_text, encodings,
};
use serde::{Deserialize, Serialize};
use std::{io, path::Path};
use symphonia_core::io::MediaSource;

/// The same as the command line program's default.
const METADATA_PADDING: u32 = 2000;

/// Characters that Windows doesn't allow in names, besides the separators.
const FORBIDDEN: [char; 7] = ['<', '>', ':', '"', '|', '?', '*'];

/// Access to the files that the user chose.
pub trait Host {
    /// Open the FLAC file.
    fn flac(&self) -> io::Result<impl MediaSource + 'static>;
    /// Read the whole CUE sheet file.
    fn cue(&self) -> io::Result<Vec<u8>>;
    /// Add to the output. The page knows which track it's for.
    fn write(&mut self, bytes: &[u8]) -> io::Result<()>;
}

#[derive(Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Request {
    /// Get what the page needs to know once.
    Info,
    /// Check the CUE sheet, without a FLAC file.
    CheckCue,
    /// Load the FLAC file, and use the CUE sheet file unless it's embedded.
    Load {
        use_cue: bool,
        /// The label of the CUE sheet's encoding, unless it should be guessed.
        encoding: Option<String>,
    },
    /// Work out the paths of the tracks. The folder's name is a pattern.
    Plan { folder: String },
    /// Get ready to write all tracks, in order.
    Start { folder: String },
    /// Write the next track. In a ZIP file, it's preceded by a header.
    WriteTrack { zip: bool },
    /// Write the end of the ZIP file.
    FinishZip,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum Response {
    Info {
        version: &'static str,
        encodings: Vec<EncodingName>,
    },
    Album {
        name: Option<String>,
        artist: Option<String>,
        year: Option<String>,
        has_cue_sheet: bool,
        /// The label of the CUE sheet's encoding, unless it's Unicode.
        encoding: Option<&'static str>,
        tracks: Vec<TrackInfo>,
    },
    Paths {
        /// These are separated by `/`.
        paths: Vec<String>,
    },
    Done {},
    Error {
        error: String,
    },
}

#[derive(Debug, Serialize, PartialEq)]
pub struct EncodingName {
    pub name: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct TrackInfo {
    pub number: u32,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub seconds: u64,
}

/// An album, and how far along splitting it is.
pub struct Session<H> {
    host: H,
    disc: Option<Disc>,
    cue_sheet: Option<CueSheet>,
    /// The tracks that are still to be written, last one first.
    tracks: Vec<PlannedTrack>,
    zip: ZipEntries,
}

impl<H: Host> Session<H> {
    pub fn new(host: H) -> Self {
        Self {
            host,
            disc: None,
            cue_sheet: None,
            tracks: vec![],
            zip: ZipEntries::default(),
        }
    }

    pub fn host(&mut self) -> &mut H {
        &mut self.host
    }

    pub fn handle(&mut self, request: Request) -> Response {
        self.try_handle(request)
            .unwrap_or_else(|error| Response::Error {
                error: format!("{error:#}"),
            })
    }

    fn try_handle(&mut self, request: Request) -> anyhow::Result<Response> {
        match request {
            Request::Info => Ok(Response::Info {
                version: env!("CARGO_PKG_VERSION"),
                encodings: encodings()
                    .map(|(name, encoding)| EncodingName {
                        name,
                        label: encoding.name(),
                    })
                    .into(),
            }),
            Request::CheckCue => {
                self.read_cue(None)?;
                Ok(Response::Done {})
            }
            Request::Load { use_cue, encoding } => self.load(use_cue, encoding),
            Request::Plan { folder } => {
                let paths = plan(self.disc()?, &folder)?
                    .iter()
                    .map(|track| slash_separated(&track.path))
                    .collect();
                Ok(Response::Paths { paths })
            }
            Request::Start { folder } => {
                // A disc can only be split once.
                let disc = Disc::read(self.host.flac()?, self.cue_sheet.clone())?;
                self.tracks = plan(&disc, &folder)?;
                self.tracks.reverse();
                self.disc = Some(disc);
                self.zip = ZipEntries::default();
                Ok(Response::Done {})
            }
            Request::WriteTrack { zip } => self.write_track(zip),
            Request::FinishZip => {
                let end = std::mem::take(&mut self.zip).finish();
                self.host.write(&end)?;
                Ok(Response::Done {})
            }
        }
    }

    fn disc(&self) -> anyhow::Result<&Disc> {
        self.disc.as_ref().context("There's no FLAC file")
    }

    fn read_cue(
        &self,
        encoding: Option<&'static Encoding>,
    ) -> anyhow::Result<(CueSheet, Option<&'static Encoding>)> {
        let bytes = self.host.cue().context("Can't read the CUE sheet")?;
        let (text, encoding) = decode_cue_text(&bytes, encoding);
        let sheet = CueSheet::parse(&text).context("Can't use the CUE sheet")?;
        Ok((sheet, encoding))
    }

    fn load(&mut self, use_cue: bool, encoding: Option<String>) -> anyhow::Result<Response> {
        let encoding = encoding.and_then(|label| Encoding::for_label(label.as_bytes()));
        let (cue_sheet, encoding) = if use_cue {
            let (sheet, encoding) = self.read_cue(encoding)?;
            (Some(sheet), encoding)
        } else {
            (None, None)
        };
        let disc =
            Disc::read(self.host.flac()?, cue_sheet.clone()).with_context(|| match use_cue {
                true => "Can't split the FLAC file by this CUE sheet",
                false => "Can't read the FLAC file",
            })?;
        let sample_rate = u64::from(disc.sample_rate().max(1));
        // The folder doesn't matter yet.
        let tracks = disc
            .plan_folder("")?
            .iter()
            .map(|PlannedTrack { track, .. }| {
                let tag = |name| track.tag_value(name).map(ToString::to_string);
                TrackInfo {
                    number: track.number,
                    title: tag("TITLE"),
                    artist: tag("ARTIST"),
                    seconds: track.end_ts.saturating_sub(track.start_ts) / sample_rate,
                }
            })
            .collect();
        let response = Response::Album {
            name: disc.album_detail(Placeholder::Name),
            artist: disc.album_detail(Placeholder::Artist),
            year: disc.album_detail(Placeholder::Year),
            has_cue_sheet: disc.has_cue_sheet(),
            encoding: encoding.map(Encoding::name),
            tracks,
        };
        self.cue_sheet = cue_sheet;
        self.disc = Some(disc);
        Ok(response)
    }

    fn write_track(&mut self, zip: bool) -> anyhow::Result<Response> {
        let track = self.tracks.pop().context("There are no more tracks")?;
        let disc = self.disc.as_mut().context("There's no FLAC file")?;
        if zip {
            // What precedes a file in a ZIP file depends on all of its contents.
            let mut file = vec![];
            disc.write_track(&track, METADATA_PADDING, &mut file)?;
            let path = slash_separated(&track.path);
            let header = self.zip.add(&path, file.len(), crc32(&file))?;
            self.host.write(&header)?;
            self.host.write(&file)?;
        } else {
            let mut to = io::BufWriter::new(HostWriter(&mut self.host));
            disc.write_track(&track, METADATA_PADDING, &mut to)?;
            io::Write::flush(&mut to)?;
        }
        Ok(Response::Done {})
    }
}

fn plan(disc: &Disc, folder: &str) -> anyhow::Result<Vec<PlannedTrack>> {
    // The page can run on any system, so allow what's usual on Windows.
    let folder = folder.replace('\\', "/");
    ensure!(
        !folder.contains(FORBIDDEN),
        "The folder name can't contain any of {}",
        FORBIDDEN.map(String::from).join(" ")
    );
    disc.plan_folder(&folder)
}

fn slash_separated(path: &Path) -> String {
    let parts: Vec<_> = path
        .components()
        .filter(|part| matches!(part, std::path::Component::Normal(_)))
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    parts.join("/")
}

struct HostWriter<'a, H>(&'a mut H);

impl<H: Host> io::Write for HostWriter<'_, H> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(bytes)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
