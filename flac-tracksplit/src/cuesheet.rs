//! Reading of CUE sheets, both embedded ones and external (textual) files.

use anyhow::{Context, bail, ensure};
use std::{
    io::{BufReader, Read, Seek},
    path::Path,
};
use symphonia_core::meta::Tag;

/// A track in a CUE sheet. All positions are in samples.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    /// The track's number.
    pub index: u32,
    /// Where the track starts in the file.
    pub start_ts: u64,
    /// The offsets of the track's index points, relative to its start.
    pub points: Vec<u64>,
}

/// Find the block with the embedded CUE sheet in a FLAC stream, if there is one.
///
/// Symphonia parses these too, but doesn't expose the track numbers.
pub(crate) fn find_embedded<S: Read + Seek>(source: &mut S) -> anyhow::Result<Option<Vec<u8>>> {
    const CUESHEET_BLOCK: u8 = 5;

    let mut source = BufReader::new(source);
    let mut marker = [0; 4];
    source.read_exact(&mut marker)?;
    ensure!(&marker == b"fLaC", "not a FLAC file");
    loop {
        let mut header = [0; 4];
        source.read_exact(&mut header)?;
        let [kind, length @ ..] = header;
        let length = u32::from_be_bytes([0, length[0], length[1], length[2]]);
        if kind & 0x7f == CUESHEET_BLOCK {
            let mut block = vec![0; length as usize];
            source.read_exact(&mut block)?;
            return Ok(Some(block));
        }
        if kind & 0x80 != 0 {
            return Ok(None); // That was the last metadata block.
        }
        source.seek_relative(length.into())?;
    }
}

/// Parse the block with an embedded CUE sheet.
///
/// This panics if the block is truncated, so let Symphonia validate the FLAC stream first.
pub(crate) fn parse_embedded(block: &[u8]) -> anyhow::Result<Vec<Cue>> {
    let sheet = metaflac::block::CueSheet::from_bytes(block)?;
    Ok(sheet
        .tracks
        .iter()
        .map(|track| Cue {
            index: track.number.into(),
            start_ts: track.offset,
            points: track.indices.iter().map(|index| index.offset).collect(),
        })
        .collect())
}

/// The number of CD frames ("sectors") per second, the unit of CUE sheet time stamps.
const FRAMES_PER_SECOND: u64 = 75;

/// A CUE sheet read from a text file, describing the tracks in a single audio file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CueSheet {
    /// Whole-disc tags, as `(vorbis comment name, value)`.
    tags: Vec<(&'static str, String)>,
    tracks: Vec<CueTrack>,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct CueTrack {
    number: u32,
    /// Track-specific tags, as `(vorbis comment name, value)`.
    tags: Vec<(&'static str, String)>,
    /// Position of `INDEX 00` (the start of the track's pregap) in CD frames.
    pregap: Option<u64>,
    /// Position of `INDEX 01` in CD frames.
    start: Option<u64>,
}

impl CueSheet {
    /// Read a CUE sheet from a UTF-8 text file.
    pub fn from_file(path: &Path) -> anyhow::Result<Self> {
        let bytes =
            std::fs::read(path).with_context(|| format!("reading CUE sheet file {:?}", path))?;
        let text = String::from_utf8(bytes).with_context(|| {
            format!("CUE sheet file {:?} is not UTF-8, please convert it", path)
        })?;
        Self::parse(&text).with_context(|| format!("parsing CUE sheet file {:?}", path))
    }

    /// Parse the text of a CUE sheet.
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let mut sheet = Self::default();
        let mut seen_file = false;
        let text = text.trim_start_matches('\u{feff}');
        for (n, line) in text.lines().enumerate() {
            sheet
                .parse_line(line, &mut seen_file)
                .with_context(|| format!("line {}: {:?}", n + 1, line))?;
        }
        sheet.validate()?;
        Ok(sheet)
    }

    fn parse_line(&mut self, line: &str, seen_file: &mut bool) -> anyhow::Result<()> {
        let (command, args) = split_word(line);
        match command.to_ascii_uppercase().as_str() {
            "FILE" => {
                ensure!(
                    !*seen_file,
                    "CUE sheets that reference more than one FILE are not supported"
                );
                *seen_file = true;
            }
            "TRACK" => {
                let (number, kind) = split_word(args);
                ensure!(
                    kind.eq_ignore_ascii_case("AUDIO"),
                    "only AUDIO tracks are supported"
                );
                let number = number.parse().context("invalid track number")?;
                ensure!((1..=99).contains(&number), "track number out of range");
                self.tracks.push(CueTrack {
                    number,
                    ..Default::default()
                });
            }
            "INDEX" => {
                let (number, position) = split_word(args);
                let number: u32 = number.parse().context("invalid index number")?;
                let position = parse_position(position)?;
                let track = self.tracks.last_mut().context("INDEX outside of a TRACK")?;
                match number {
                    0 => track.pregap = Some(position),
                    1 => track.start = Some(position),
                    _ => {} // Subdivisions of a track don't matter for splitting.
                }
            }
            "TITLE" => self.add_tag("ALBUM", "TITLE", args),
            "PERFORMER" => self.add_tag("ALBUMARTIST", "ARTIST", args),
            "ISRC" => self.add_tag("ISRC", "ISRC", args),
            "REM" => {
                let (name, value) = split_word(args);
                match name.to_ascii_uppercase().as_str() {
                    "DATE" => self.add_tag("DATE", "DATE", value),
                    "GENRE" => self.add_tag("GENRE", "GENRE", value),
                    "DISCNUMBER" => self.add_tag("DISCNUMBER", "DISCNUMBER", value),
                    "TOTALDISCS" => self.add_tag("TOTALDISCS", "TOTALDISCS", value),
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Record a tag on the current track, or on the whole disc if no track has started yet.
    fn add_tag(&mut self, disc_name: &'static str, track_name: &'static str, value: &str) {
        let value = unquote(value);
        if value.is_empty() {
            return;
        }
        match self.tracks.last_mut() {
            Some(track) => track.tags.push((track_name, value.to_string())),
            None => self.tags.push((disc_name, value.to_string())),
        }
    }

    fn validate(&self) -> anyhow::Result<()> {
        ensure!(!self.tracks.is_empty(), "the CUE sheet contains no tracks");
        let mut previous: Option<&CueTrack> = None;
        for track in &self.tracks {
            let Some(start) = track.start else {
                bail!("track {} has no INDEX 01", track.number);
            };
            let first = track.pregap.unwrap_or(start);
            ensure!(
                first <= start,
                "track {}: INDEX 00 is after INDEX 01",
                track.number
            );
            if let Some(previous) = previous {
                ensure!(
                    track.number > previous.number && Some(first) > previous.start,
                    "track {} does not come after track {}",
                    track.number,
                    previous.number
                );
            }
            previous = Some(track);
        }
        Ok(())
    }

    /// Convert to the representation used for embedded CUE sheets.
    ///
    /// As in embedded sheets, a track starts at its first index: at
    /// `INDEX 00` if it has one, otherwise at `INDEX 01`. The first
    /// track gets a second point only if there is audio in its pregap.
    pub(crate) fn to_cues(&self, sample_rate: u32, total_samples: u64) -> anyhow::Result<Vec<Cue>> {
        let to_samples = |frames: u64| frames * u64::from(sample_rate) / FRAMES_PER_SECOND;
        self.tracks
            .iter()
            .enumerate()
            .map(|(i, track)| {
                let start = to_samples(track.start.context("track has no INDEX 01")?);
                ensure!(
                    start < total_samples,
                    "track {} in the CUE sheet starts after the end of the audio; does the sheet belong to this file?",
                    track.number
                );
                let (start_ts, points) = match track.pregap.map(to_samples) {
                    Some(_) if i == 0 && start > 0 => (0, vec![0, start]),
                    Some(pregap) => (pregap, vec![0]),
                    None => (start, vec![0]),
                };
                Ok(Cue {
                    index: track.number,
                    start_ts,
                    points,
                })
            })
            .collect()
    }

    /// Look up a whole-disc tag by its vorbis comment name.
    pub(crate) fn disc_tag(&self, name: &str) -> Option<&str> {
        self.tags
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }

    /// Fill in tags for the track with the number `cue_index` from the CUE sheet.
    ///
    /// Tags in the FLAC file that are specific to the track (like
    /// `TITLE[1]`) win over the CUE sheet's track tags, which win over the FLAC
    /// file's tags for the whole file. The CUE sheet's whole-disc tags are
    /// only used if the FLAC file has no such tag.
    pub(crate) fn add_tags(&self, cue_index: u32, output_number: u32, tags: &mut Vec<Tag>) {
        let has =
            |tags: &[Tag], name: &str| tags.iter().any(|t| t.raw.key.eq_ignore_ascii_case(name));
        let number = ("TRACKNUMBER", output_number.to_string());
        let track = self.tracks.iter().find(|track| track.number == cue_index);
        for (name, value) in track.iter().flat_map(|t| &t.tags).chain([&number]) {
            // Drop the whole file's tag, or it would compete with the track's own.
            tags.retain(|tag| !tag.raw.key.eq_ignore_ascii_case(name));
            if !has(tags, &format!("{name}[{cue_index}]")) {
                tags.push(Tag::new_from_parts(name.to_string(), value.as_str(), None));
            }
        }
        for (name, value) in &self.tags {
            // The disc's performer is also the default for the tracks'.
            let artist = (*name == "ALBUMARTIST").then_some("ARTIST");
            for name in [*name].into_iter().chain(artist) {
                if !has(tags, name) && !has(tags, &format!("{name}[{cue_index}]")) {
                    tags.push(Tag::new_from_parts(name.to_string(), value.as_str(), None));
                }
            }
        }
    }
}

/// Split off the first whitespace-delimited word.
fn split_word(text: &str) -> (&str, &str) {
    let text = text.trim();
    match text.split_once(char::is_whitespace) {
        Some((word, rest)) => (word, rest.trim_start()),
        None => (text, ""),
    }
}

fn unquote(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
        .unwrap_or(text)
        .trim()
}

/// Parse a `minutes:seconds:frames` position into a number of CD frames.
fn parse_position(text: &str) -> anyhow::Result<u64> {
    let parts = text
        .split(':')
        .map(|part| part.parse::<u32>().map(u64::from))
        .collect::<Result<Vec<_>, _>>()
        .context("invalid position")?;
    match parts[..] {
        [minutes, seconds, frames] if seconds < 60 && frames < FRAMES_PER_SECOND => {
            Ok((minutes * 60 + seconds) * FRAMES_PER_SECOND + frames)
        }
        _ => bail!("invalid position, expected mm:ss:ff"),
    }
}

#[cfg(test)]
mod test {
    use super::*;

    const SHEET: &str = "\u{feff}REM DATE 1999\r
PERFORMER \"Disc Artist\"\r
TITLE \"The \"Best\" Of\"\r
FILE \"disc.wav\" WAVE\r
  TRACK 01 AUDIO\r
    TITLE \"One\"\r
    INDEX 00 00:00:00\r
    INDEX 01 00:01:00\r
  TRACK 02 AUDIO\r
    TITLE Two\r
    PERFORMER \"Guest\"\r
    INDEX 00 00:02:00\r
    INDEX 01 00:02:37\r
    INDEX 02 00:02:50\r
";

    fn tags_for(sheet: &CueSheet, track: u32, existing: &[(&str, &str)]) -> Vec<(String, String)> {
        let mut tags = existing
            .iter()
            .map(|(k, v)| Tag::new_from_parts(*k, *v, None))
            .collect();
        sheet.add_tags(track, track, &mut tags);
        let mut tags: Vec<_> = tags
            .into_iter()
            .map(|t| (t.raw.key, t.raw.value.to_string()))
            .collect();
        tags.sort();
        tags
    }

    fn owned(tags: &[(&str, &str)]) -> Vec<(String, String)> {
        tags.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn positions() {
        let cues = CueSheet::parse(SHEET)
            .unwrap()
            .to_cues(44100, 44100 * 3)
            .unwrap();
        let summary: Vec<_> = cues
            .iter()
            .map(|c| (c.index, c.start_ts, c.points.clone()))
            .collect();
        assert_eq!(summary, [(1, 0, vec![0, 44100]), (2, 88200, vec![0])]);
    }

    #[test]
    fn tags_from_sheet() {
        let sheet = CueSheet::parse(SHEET).unwrap();
        assert_eq!(
            tags_for(&sheet, 2, &[]),
            owned(&[
                ("ALBUM", "The \"Best\" Of"),
                ("ALBUMARTIST", "Disc Artist"),
                ("ARTIST", "Guest"),
                ("DATE", "1999"),
                ("TITLE", "Two"),
                ("TRACKNUMBER", "2"),
            ])
        );
    }

    #[test]
    fn tag_precedence() {
        let sheet = CueSheet::parse(SHEET).unwrap();
        let existing = [
            ("ALBUM", "FLAC Album"),
            ("ARTIST", "FLAC Artist"),
            ("DATE", "2000"),
            ("TITLE", "Whole file"),
            ("TITLE[1]", "FLAC One"),
        ];
        let title = |track| {
            let tags = tags_for(&sheet, track, &existing);
            assert!(tags.contains(&("ALBUM".into(), "FLAC Album".into())));
            assert!(tags.contains(&("DATE".into(), "2000".into())));
            tags.into_iter()
                .filter(|(k, _)| k.starts_with("TITLE") || k == "ARTIST")
                .map(|(_, v)| v)
                .collect::<Vec<_>>()
        };
        // `Track::from_tags` turns TITLE[1] into track 1's TITLE, and ignores it for track 2.
        assert_eq!(title(1), ["FLAC Artist", "FLAC One"]);
        assert_eq!(title(2), ["Guest", "Two", "FLAC One"]);
    }

    #[test]
    fn rejects_bad_sheets() {
        for (sheet, message) in [
            ("", "no tracks"),
            ("TRACK 01 AUDIO", "no INDEX 01"),
            ("INDEX 01 00:00:00", "outside of a TRACK"),
            ("TRACK 01 MODE1/2352", "only AUDIO"),
            ("TRACK 01 AUDIO\nINDEX 01 00:60:00", "expected mm:ss:ff"),
            ("FILE a WAVE\nFILE b WAVE", "more than one FILE"),
            (
                "TRACK 01 AUDIO\nINDEX 01 00:05:00\nTRACK 02 AUDIO\nINDEX 01 00:04:00",
                "does not come after",
            ),
        ] {
            let error = format!("{:#}", CueSheet::parse(sheet).unwrap_err());
            assert!(error.contains(message), "{sheet:?}: {error}");
        }
    }

    #[test]
    fn rejects_sheet_longer_than_audio() {
        let sheet = CueSheet::parse(SHEET).unwrap();
        assert!(sheet.to_cues(44100, 44100).is_err());
    }
}
