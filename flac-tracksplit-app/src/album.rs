//! Loading of an album: a FLAC file, and the CUE sheet to split it by.

use anyhow::{Context, ensure};
use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::Encoding;
use flac_tracksplit::{CueSheet, DirPattern, Disc, OutputDir, Placeholder, PlannedTrack};
use std::{
    fs::{self, File},
    path::{Component, Path, PathBuf},
};

/// The encodings to choose from when a CUE sheet isn't UTF-8.
pub const ENCODINGS: [(&str, &Encoding); 10] = [
    ("Western European", encoding_rs::WINDOWS_1252),
    ("Central European", encoding_rs::WINDOWS_1250),
    ("Cyrillic", encoding_rs::WINDOWS_1251),
    ("Greek", encoding_rs::WINDOWS_1253),
    ("Turkish", encoding_rs::WINDOWS_1254),
    ("Baltic", encoding_rs::WINDOWS_1257),
    ("Japanese", encoding_rs::SHIFT_JIS),
    ("Chinese (simplified)", encoding_rs::GBK),
    ("Chinese (traditional)", encoding_rs::BIG5),
    ("Korean", encoding_rs::EUC_KR),
];

/// A CUE sheet file.
#[derive(Debug, Clone)]
pub struct CueFile {
    pub path: PathBuf,
    pub sheet: CueSheet,
    /// The encoding that had to be guessed or chosen, if the file doesn't use Unicode.
    pub encoding: Option<&'static Encoding>,
}

impl CueFile {
    /// Read a CUE sheet file. Unless it uses Unicode, guess its encoding if there is none given.
    pub fn read(path: &Path, encoding: Option<&'static Encoding>) -> anyhow::Result<Self> {
        let bytes = fs::read(path).with_context(|| format!("Can't read {}", display_name(path)))?;
        let (text, encoding) = decode(&bytes, encoding);
        let sheet = CueSheet::parse(&text)
            .with_context(|| format!("Can't use the CUE sheet {}", display_name(path)))?;
        Ok(Self {
            path: path.into(),
            sheet,
            encoding,
        })
    }
}

fn decode(
    bytes: &[u8],
    encoding: Option<&'static Encoding>,
) -> (String, Option<&'static Encoding>) {
    if let Some((unicode, _)) = Encoding::for_bom(bytes) {
        return (unicode.decode(bytes).0.into_owned(), None);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return (text.to_string(), None);
    }
    let encoding = encoding.unwrap_or_else(|| {
        let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
        detector.feed(bytes, true);
        detector.guess(None, Utf8Detection::Deny)
    });
    let (text, _) = encoding.decode_without_bom_handling(bytes);
    (text.into_owned(), Some(encoding))
}

/// An album that is ready to be split, unless it lacks a CUE sheet.
pub struct Album {
    pub path: PathBuf,
    /// The CUE sheet file, if the embedded CUE sheet isn't used.
    pub cue: Option<CueFile>,
    /// Why the CUE sheet file next to the FLAC file can't be used.
    pub cue_error: Option<anyhow::Error>,
    pub tracks: Vec<PlannedTrack>,
    disc: Disc,
}

impl Album {
    /// Load a FLAC file.
    ///
    /// Unless there's a CUE sheet given, use the embedded one, or else look
    /// for a CUE sheet file with the same name next to the FLAC file.
    pub fn load(path: &Path, cue: Option<CueFile>) -> anyhow::Result<Self> {
        let mut album = Self::load_with(path, cue)?;
        if !album.has_cue_sheet()
            && let Some(cue) = find_cue_file(path)
        {
            match CueFile::read(&cue, None).and_then(|cue| Self::load_with(path, Some(cue))) {
                Ok(with_cue) => return Ok(with_cue),
                Err(error) => album.cue_error = Some(error),
            }
        }
        Ok(album)
    }

    fn load_with(path: &Path, cue: Option<CueFile>) -> anyhow::Result<Self> {
        let name = display_name(path);
        let file = File::open(path).with_context(|| format!("Can't open {name}"))?;
        let disc = Disc::read(file, cue.as_ref().map(|cue| cue.sheet.clone())).with_context(
            || match &cue {
                Some(cue) => format!("Can't split {name} by {}", display_name(&cue.path)),
                None => format!("Can't read {name}"),
            },
        )?;
        Ok(Self {
            path: path.into(),
            cue,
            cue_error: None,
            tracks: disc.plan(&OutputDir::Base(PathBuf::new()))?,
            disc,
        })
    }

    pub fn has_cue_sheet(&self) -> bool {
        self.disc.has_cue_sheet()
    }

    pub fn detail(&self, detail: Placeholder) -> Option<String> {
        self.disc.album_detail(detail)
    }

    /// The length of a track in seconds.
    pub fn seconds(&self, track: &PlannedTrack) -> u64 {
        let samples = track.track.end_ts.saturating_sub(track.track.start_ts);
        samples / u64::from(self.disc.sample_rate().max(1))
    }

    /// Work out where to put the tracks: in a folder inside of `save_in`, whose name is a pattern.
    pub fn plan(&self, save_in: &Path, folder: &str) -> anyhow::Result<Vec<PlannedTrack>> {
        let folder = DirPattern::parse(folder.trim())?;
        let mut tracks = self.disc.plan(&OutputDir::Pattern(folder))?;
        for PlannedTrack { path, .. } in &mut tracks {
            ensure!(
                path.components()
                    .all(|part| matches!(part, Component::Normal(_) | Component::CurDir)),
                "The folder name can't lead out of the folder to save in"
            );
            // Going through the components makes the separators consistent.
            *path = save_in.join(&path).components().collect();
        }
        Ok(tracks)
    }

    /// Read the album again, to split it independently of this one.
    pub fn reopen(&self) -> anyhow::Result<Disc> {
        let file = File::open(&self.path)
            .with_context(|| format!("Can't open {}", display_name(&self.path)))?;
        Disc::read(file, self.cue.as_ref().map(|cue| cue.sheet.clone()))
    }
}

/// Look for `album.cue` or `album.flac.cue` next to `album.flac`.
fn find_cue_file(flac: &Path) -> Option<PathBuf> {
    ["cue", "CUE", "flac.cue", "flac.CUE"]
        .into_iter()
        .map(|extension| flac.with_extension(extension))
        .find(|path| path.is_file())
}

/// The name of a file without its directory.
pub fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// Whether a file has the given extension, in any case.
pub fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|actual| actual.eq_ignore_ascii_case(extension))
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn unicode_is_recognized() {
        let text = "TITLE \"Käse 東\"";
        let utf16: Vec<u8> = "\u{feff}TITLE \"Käse 東\""
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        // Choosing an encoding has no effect on these:
        for encoding in [None, Some(encoding_rs::SHIFT_JIS)] {
            for bytes in [
                text.as_bytes(),
                &utf16,
                "\u{feff}TITLE \"Käse 東\"".as_bytes(),
            ] {
                assert_eq!(decode(bytes, encoding), (text.to_string(), None));
            }
        }
    }

    #[test]
    fn other_encodings_are_guessed_unless_chosen() {
        for (text, encoding) in [
            (
                "PERFORMER \"Þórður Dæmi\"\nTITLE \"Lagið, þú og ég\"",
                encoding_rs::WINDOWS_1252,
            ),
            (
                "PERFORMER \"Пример\"\nTITLE \"Первая песня\"",
                encoding_rs::WINDOWS_1251,
            ),
            (
                "PERFORMER \"架空の歌手\"\nTITLE \"最初のアルバム\"",
                encoding_rs::SHIFT_JIS,
            ),
            (
                "PERFORMER \"Örnek Sanatçı\"\nTITLE \"Birinci Şarkı\"\nTITLE \"İkinci şarkının adı\"",
                encoding_rs::WINDOWS_1254,
            ),
        ] {
            let (bytes, _, unmappable) = encoding.encode(text);
            assert!(!unmappable);
            let expected = (text.to_string(), Some(encoding));
            assert_eq!(decode(&bytes, None), expected);
            assert_eq!(decode(&bytes, Some(encoding)), expected);
        }
    }
}
