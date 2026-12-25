//! Splitting of a whole-disc FLAC stream, independent of any file system.

use crate::{
    Cue, CueSheet, DirPattern, LEAD_OUT_TRACK_NUMBER, OutputDir, Placeholder, Track, cuesheet,
};
use anyhow::{Context, bail, ensure};
use metaflac::block::StreamInfo;
use std::{
    io::{SeekFrom, Write},
    path::{Component, PathBuf},
    sync::Arc,
};
use symphonia_bundle_flac::FlacReader;
use symphonia_core::{
    codecs::CodecParameters,
    formats::{FormatReader, TrackType},
    io::{MediaSource, MediaSourceStream},
    meta::{Tag, Visual},
};
use tracing::debug;

/// A whole-disc FLAC stream, along with the CUE sheet that divides it into tracks.
///
/// To split it, make a [plan](Disc::plan), and then [write](Disc::write_track)
/// each of the plan's tracks in order.
pub struct Disc {
    reader: FlacReader<'static>,
    info: StreamInfo,
    tags: Vec<Tag>,
    visuals: Arc<[Visual]>,
    cue_sheet: Option<CueSheet>,
    cues: Vec<Cue>,
    audio_buffer: Vec<u8>,
}

/// A track that can be split off a [Disc], and where to put it.
#[derive(Debug, Clone)]
pub struct PlannedTrack {
    pub track: Track,
    pub path: PathBuf,
}

impl Disc {
    /// Read the metadata of a FLAC stream, such as a [File](std::fs::File) or a
    /// [Cursor](std::io::Cursor).
    ///
    /// Track boundaries come from the `cue_sheet` if given (which also supplies
    /// tags missing from the FLAC stream), otherwise from the CUE sheet
    /// embedded in the FLAC stream.
    pub fn read<S: MediaSource + 'static>(
        mut source: S,
        cue_sheet: Option<CueSheet>,
    ) -> anyhow::Result<Self> {
        // Problems with this are reported after more fundamental ones with the FLAC stream.
        let mut embedded = Ok(None);
        if cue_sheet.is_none() {
            embedded = cuesheet::find_embedded(&mut source);
            source.seek(SeekFrom::Start(0))?;
        }

        let mss = MediaSourceStream::new(Box::new(source), Default::default());
        let mut reader =
            FlacReader::try_new(mss, Default::default()).context("could not create flac reader")?;
        debug!("tracks: {:?}", reader.tracks());
        let track = reader
            .default_track(TrackType::Audio)
            .context("no default track")?;
        let Some(CodecParameters::Audio(codec_params)) = &track.codec_params else {
            bail!("Unclear track codec params - Not a flac file?");
        };
        let data = codec_params
            .extra_data
            .as_ref()
            .context("Unclear track codec params - Not a flac file?")?;
        let info = StreamInfo::from_bytes(data);
        let cues = match &cue_sheet {
            Some(sheet) => sheet.to_cues(info.sample_rate, info.total_samples)?,
            None => embedded
                .and_then(|block| block.map_or(Ok(vec![]), |b| cuesheet::parse_embedded(&b)))
                .context("reading embedded CUE sheet")?,
        };
        let time_base = track.time_base.context("track time base")?;
        if time_base.numer.get() != 1 {
            bail!(
                "track time_base numerator should be a fraction like 1/44000, instead {:?}",
                time_base
            );
        }
        // Since the sample rate is the denominator of symphonia's TimeBase, we
        // can assume from here on that time stamps are in samples.
        if time_base.denom.get() != info.sample_rate {
            bail!(
                "track time_base denominator ({:?}) should be the same as the overall streaminfo ({:?})",
                time_base,
                info.sample_rate
            );
        }
        let (tags, visuals) = match reader.metadata().current() {
            Some(metadata) => (metadata.media.tags.clone(), metadata.media.visuals.clone()),
            None => (vec![], vec![]),
        };
        Ok(Self {
            reader,
            info,
            tags,
            visuals: visuals.into(),
            cue_sheet,
            cues,
            audio_buffer: vec![],
        })
    }

    /// Whether there is a CUE sheet to split the disc by.
    pub fn has_cue_sheet(&self) -> bool {
        !self.cues.is_empty()
    }

    /// The number of samples per second, the unit of the tracks' time stamps.
    pub fn sample_rate(&self) -> u32 {
        self.info.sample_rate
    }

    /// Look up a tag that applies to the whole album, i.e. not one like `TITLE[1]`.
    pub fn album_tag(&self, name: &str) -> Option<String> {
        self.tags
            .iter()
            .find(|tag| tag.raw.key.eq_ignore_ascii_case(name))
            .map(|tag| tag.raw.value.to_string())
            .or_else(|| self.cue_sheet.as_ref()?.disc_tag(name).map(str::to_string))
    }

    /// Look up a detail about the album, as it would be filled in for a placeholder.
    pub fn album_detail(&self, detail: Placeholder) -> Option<String> {
        detail.value(|name| self.album_tag(name))
    }

    /// Work out the disc's tracks and their paths, without writing anything.
    ///
    /// Fails if `output_dir` is a pattern that the album's tags can't satisfy.
    pub fn plan(&self, output_dir: &OutputDir) -> anyhow::Result<Vec<PlannedTrack>> {
        let path_for: Box<dyn Fn(&Track) -> PathBuf> = match output_dir {
            OutputDir::Base(dir) => Box::new(|track| dir.join(track.pathname())),
            OutputDir::Pattern(pattern) => {
                let dir = pattern.resolve(|name| self.album_tag(name))?;
                Box::new(move |track| dir.join(track.file_name()))
            }
        };
        Ok(self
            .tracks()
            .into_iter()
            .map(|track| PlannedTrack {
                path: path_for(&track),
                track,
            })
            .collect())
    }

    /// Work out the disc's tracks and their paths in a folder, whose name is a pattern.
    ///
    /// The paths are relative, and never lead out of the directory they're relative to.
    pub fn plan_folder(&self, pattern: &str) -> anyhow::Result<Vec<PlannedTrack>> {
        let pattern = DirPattern::parse(pattern.trim())?;
        let tracks = self.plan(&OutputDir::Pattern(pattern))?;
        for PlannedTrack { path, .. } in &tracks {
            ensure!(
                path.components()
                    .all(|part| matches!(part, Component::Normal(_) | Component::CurDir)),
                "The folder name can't lead out of the folder to save in"
            );
        }
        Ok(tracks)
    }

    fn tracks(&self) -> Vec<Track> {
        let make_track = |cue: &Cue, number: u32, start_ts: u64, end_ts: u64| {
            let mut tags = self.tags.clone();
            if let Some(sheet) = &self.cue_sheet {
                sheet.add_tags(cue.index, number, &mut tags);
            }
            Track::from_tags(
                &self.info,
                cue,
                end_ts,
                &tags,
                self.visuals.clone(),
                Some(start_ts),
                Some(number),
            )
        };
        let mut tracks = vec![];
        let mut cues = self.cues.iter().peekable();

        // Detect pregap track 0:
        let mut pregap_end = None;
        if let Some(cue) = cues.peek() {
            pregap_end = maybe_pregap(cue);
            if let Some(end_ts) = pregap_end {
                tracks.push(make_track(cue, 0, cue.start_ts, end_ts));
            }
        }

        // Handle regular tracks:
        while let Some(cue) = cues.next() {
            let end_ts = match cues.peek() {
                None => self.info.total_samples, // no lead-out, fudge it.
                Some(next) => next.start_ts,
            };
            // If we have a lead-out, capture the whole in the last track.
            cues.next_if(|next| next.index == LEAD_OUT_TRACK_NUMBER);
            let start_ts = pregap_end.take().unwrap_or(cue.start_ts);
            tracks.push(make_track(cue, cue.index, start_ts, end_ts));
        }
        tracks
    }

    /// Write a track as a complete FLAC stream.
    ///
    /// The disc's audio is read only once, from start to end, so this has to be
    /// called for all tracks of a plan, in order.
    pub fn write_track<W: Write>(
        &mut self,
        PlannedTrack { track, path }: &PlannedTrack,
        metadata_padding: u32,
        mut to: W,
    ) -> anyhow::Result<()> {
        // The number of samples has to be known before writing the metadata.
        self.audio_buffer.clear();
        let sample_count = track
            .write_audio(&mut self.reader, &mut self.audio_buffer)
            .with_context(|| format!("buffering track {:?} audio", path))?;
        track
            .write_metadata(sample_count, metadata_padding, &mut to)
            .with_context(|| format!("writing track {:?}", path))?;
        to.write_all(&self.audio_buffer)
            .with_context(|| format!("writing track {:?} audio", path))
    }
}

/// Detect if the current cue track has any pregaps, and return their end/start timestamp, if so.
fn maybe_pregap(cue: &Cue) -> Option<u64> {
    if !cue.index == 1 || cue.points.len() == 1 {
        return None;
    }
    cue.points.last().copied()
}
