//! Splits whole-disc FLAC files into tracks, along the boundaries in a CUE sheet.
//!
//! [split_one_file] does this for a file on disk. [Disc] doesn't use the file
//! system, and allows looking at the tracks before writing them.

use anyhow::{Context, bail};
use int_conv::Truncate;
use metaflac::{
    Block,
    block::{Picture, PictureType, StreamInfo},
};
use more_asserts as ma;
use std::{
    borrow::Cow,
    fmt::Debug,
    fs::{File, create_dir_all},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    str::FromStr,
    sync::Arc,
};
use symphonia_bundle_flac::FlacReader;
use symphonia_core::{
    checksum::{Crc8Ccitt, Crc16Ansi},
    errors::Error,
    formats::FormatReader,
    io::{Monitor, ReadBytes},
    meta::{ColorMode, RawValue, StandardVisualKey, Tag, Visual},
    packet::Packet,
};
use tracing::{debug, info, instrument};

mod cuesheet;
pub use cuesheet::{Cue, CueSheet};
mod disc;
pub use disc::{Disc, PlannedTrack};
mod encoding;
pub use encoding::{decode_cue_text, encodings};
pub use encoding_rs::Encoding;
mod output_dir;
pub use output_dir::{DirPattern, OutputDir, Placeholder};

/// Split a FLAC file into one file per track, returning the paths of the files written.
///
/// Track boundaries come from the CUE sheet file at `cue_path` if given (which
/// also supplies tags missing from the FLAC file), otherwise from the CUE sheet
/// embedded in the FLAC file. If there is neither, this writes nothing and
/// returns no paths.
///
/// Fails before writing anything if `output_dir` is a pattern that the
/// album's tags can't satisfy.
#[instrument(skip(output_dir, metadata_padding), err)]
pub fn split_one_file<P: AsRef<Path> + Debug>(
    input_path: P,
    output_dir: &OutputDir,
    metadata_padding: u32,
    cue_path: Option<&Path>,
) -> anyhow::Result<Vec<PathBuf>> {
    let cue_sheet = cue_path.map(CueSheet::from_file).transpose()?;
    let file = File::open(&input_path).with_context(|| format!("opening {:?}", input_path))?;
    let mut disc = Disc::read(file, cue_sheet)?;
    if !disc.has_cue_sheet() {
        return Ok(vec![]);
    }

    let mut track_paths = vec![];
    for planned in disc.plan(output_dir)? {
        let path = &planned.path;
        debug!(number = planned.track.number, output = ?path, "Track");
        if let Some(parent) = path.parent() {
            create_dir_all(parent).context("creating album dir")?;
        }
        let file = File::create(path).unwrap();
        disc.write_track(&planned, metadata_padding, file)?;
        track_paths.push(planned.path);
    }
    info!("Done with disc image");
    Ok(track_paths)
}

/// The track number used to identify a lead-out track on a cue sheet.
pub const LEAD_OUT_TRACK_NUMBER: u32 = 170;

/// The type of metadata block that contains tags.
const VORBIS_COMMENT: u8 = 4;

/// Metadata identifying a track in a FLAC file that has a CUE sheet.
#[derive(Clone)]
pub struct Track {
    streaminfo: StreamInfo,
    pub number: u32,
    pub start_ts: u64,
    pub end_ts: u64,
    /// The track's own tags, like `TITLE[1]` but without the number, and those
    /// of the whole album that they don't replace.
    pub tags: Vec<Tag>,
    /// Tags of the whole album that this track has its own values for.
    album_tags: Vec<Tag>,
    /// Cover art and other pictures, which all of a disc's tracks share.
    pub visuals: Arc<[Visual]>,
}

impl std::fmt::Debug for Track {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Track")
            .field("number", &self.number)
            .field("start_ts", &self.start_ts)
            .field("end_ts", &self.end_ts)
            .field("tags", &self.tags)
            .finish()
    }
}

impl Track {
    fn interesting_tag(name: &str) -> bool {
        !name.ends_with(']') && name != "CUESHEET" && name != "LOG"
    }

    /// Create a [Track] from a file's embedded FLAC&vorbis comments and CUE sheet.
    pub fn from_tags(
        streaminfo: &StreamInfo,
        cue: &Cue,
        end_ts: u64,
        tags: &[Tag],
        visuals: Arc<[Visual]>,
        start_ts: Option<u64>,
        track_number: Option<u32>,
    ) -> Self {
        let start_ts = start_ts.unwrap_or(cue.start_ts);
        let suffix = format!("[{}]", cue.index);
        let own_name = |tag: &Tag| tag.raw.key.strip_suffix(&suffix).map(str::to_string);
        let own_names: Vec<String> = tags.iter().filter_map(own_name).collect();
        let mut album_tags = vec![];
        let tags = tags
            .iter()
            .filter_map(|tag| {
                if let Some(name) = own_name(tag) {
                    let value = tag.raw.value.clone();
                    return Some(Tag::new_from_parts(name, value, tag.std.clone()));
                }
                let name = &tag.raw.key;
                if !Self::interesting_tag(name) {
                    return None;
                }
                if own_names.iter().any(|own| own.eq_ignore_ascii_case(name)) {
                    album_tags.push(tag.clone());
                    return None;
                }
                Some(tag.clone())
            })
            .collect();
        Self {
            streaminfo: StreamInfo {
                md5: [0u8; 16].to_vec(),
                total_samples: end_ts.saturating_sub(start_ts),
                ..streaminfo.clone()
            },
            number: track_number.unwrap_or(cue.index),
            start_ts,
            end_ts,
            tags,
            album_tags,
            visuals,
        }
    }

    /// Return the first value for a given tag name.
    pub fn tag_value(&self, name: &str) -> Option<&RawValue> {
        self.tags
            .iter()
            .find(|tag| tag.raw.key == name)
            .map(|found| &found.raw.value)
    }

    /// Return the first value of a tag for the whole album, if possible. This
    /// keeps an album's tracks together, even if they have different artists.
    fn album_tag_value(&self, name: &str) -> Option<&RawValue> {
        self.album_tags
            .iter()
            .find(|tag| tag.raw.key == name)
            .map(|found| &found.raw.value)
            .or_else(|| self.tag_value(name))
    }

    fn is_risky_char(c: char) -> bool {
        match c {
            // question marks, double quotes, forward / backslashes
            // and colons, shell escapey things are not safe; Picard
            // chokes on them sadly.
            ' ' | '_' | '-' | ',' | '.' | '!' | '&' | '(' | ')' | '[' | ']' | '{' | '}' | '<'
            | '>' | '\'' | '’' => false,
            _ => !c.is_alphanumeric(),
        }
    }

    fn sanitize_pathname(name: &'_ str) -> Cow<'_, str> {
        if name.contains(Self::is_risky_char) {
            Cow::Owned(name.replace(Self::is_risky_char, "_"))
        } else {
            Cow::Borrowed(name)
        }
    }

    /// Return the output pathname for a track, sorted into directories by artist and album.
    pub fn pathname(&self) -> PathBuf {
        let mut buf = PathBuf::new();
        if let Some(RawValue::String(artist)) = self.album_tag_value("ALBUMARTIST") {
            buf.push(Self::sanitize_pathname(artist).as_ref());
        } else if let Some(RawValue::String(artist)) = self.album_tag_value("ARTIST") {
            buf.push(Self::sanitize_pathname(artist).as_ref());
        } else {
            buf.push("Unknown Artist");
        }

        if let Some(RawValue::String(album)) = self.album_tag_value("ALBUM") {
            if let Some(RawValue::String(year)) = self.album_tag_value("DATE") {
                buf.push(format!("{} - {}", year, Self::sanitize_pathname(album)));
            } else {
                buf.push(Self::sanitize_pathname(album).as_ref());
            }
        } else {
            buf.push("Unknown Album");
        }
        buf.push(self.file_name());
        buf
    }

    /// Return the name of the output file for a track, without any directories.
    pub fn file_name(&self) -> String {
        let disc_prefix = match (self.tag_value("DISCNUMBER"), self.tag_value("TOTALDISCS")) {
            (Some(RawValue::String(disc)), Some(RawValue::String(disc_total)))
                if usize::from_str(disc_total).map(|total| total > 1) == Ok(true) =>
            {
                if let Ok(discno) = usize::from_str(disc) {
                    Some(format!("{:02}-", discno))
                } else {
                    Some(format!("{}-", disc))
                }
            }
            _ => None,
        };

        if let Some(RawValue::String(title)) = self.tag_value("TITLE") {
            format!(
                "{}{:02}.{}.flac",
                disc_prefix.as_deref().unwrap_or(""),
                self.number,
                Self::sanitize_pathname(title)
            )
        } else {
            format!(
                "{}{:02}.flac",
                disc_prefix.as_deref().unwrap_or(""),
                self.number,
            )
        }
    }

    /// Encode the tags as the contents of a
    /// [VORBIS_COMMENT](https://xiph.org/flac/format.html#metadata_block_vorbis_comment)
    /// block, in order and including all values of repeated ones.
    fn vorbis_comment(&self) -> anyhow::Result<Vec<u8>> {
        let vendor = "flac-tracksplit";
        let mut block = vec![];
        block.extend(u32::try_from(vendor.len())?.to_le_bytes());
        block.extend(vendor.as_bytes());
        block.extend(u32::try_from(self.tags.len())?.to_le_bytes());
        for tag in &self.tags {
            let comment = format!("{}={}", tag.raw.key, tag.raw.value);
            block.extend(u32::try_from(comment.len())?.to_le_bytes());
            block.extend(comment.as_bytes());
        }
        Ok(block)
    }

    /// Write a track's
    /// [STREAM](https://xiph.org/flac/format.html#stream) metadata
    /// blocks - first STREAMINFO, then the remainder containing
    /// pictures and vorbis comments.
    #[instrument(skip(self, to), fields(number = self.number, path = ?self.pathname()), err)]
    pub fn write_metadata<S: Write>(
        &self,
        total_samples: u64,
        metadata_padding: u32,
        mut to: S,
    ) -> anyhow::Result<()> {
        to.write_all(b"fLaC")?;
        let pictures: Vec<Block> = self
            .visuals
            .iter()
            .map(|visual| {
                Block::Picture(Picture {
                    picture_type: translate_visual_key(
                        visual.usage.unwrap_or(StandardVisualKey::OtherIcon),
                    ),
                    mime_type: visual.media_type.clone().unwrap_or_default(),
                    description: "".to_string(),
                    width: visual.dimensions.map(|s| s.width).unwrap_or(0),
                    height: visual.dimensions.map(|s| s.height).unwrap_or(0),
                    depth: match visual.color_mode {
                        Some(ColorMode::Direct(model)) => model.bits_per_pixel(),
                        Some(ColorMode::Indexed(palette)) => palette.bits_per_pixel.get().into(),
                        None => 0,
                    },
                    num_colors: match visual.color_mode {
                        // The size of the palette; the image may not use all of it.
                        Some(ColorMode::Indexed(palette)) => {
                            1 << palette.bits_per_pixel.get().min(31)
                        }
                        _ => 0,
                    },
                    data: visual.data.to_vec(),
                })
            })
            .collect();
        let mut streaminfo = self.streaminfo.clone();
        if total_samples != streaminfo.total_samples {
            // This is a pretty peaceful condition (difference is
            // about less than 1/10s), but let's let curious users
            // know since it's the one thing that is "imprecise" about
            // how this tool operates.
            debug!(
                inferred = streaminfo.total_samples,
                actual = total_samples,
                duration_diff_s = (streaminfo.total_samples as f32 - total_samples as f32)
                    / (streaminfo.sample_rate as f32),
                "inferred and actual total samples differ."
            );
        }
        streaminfo.total_samples = total_samples;
        let headers = vec![
            Block::StreamInfo(streaminfo),
            // `Block::VorbisComment` doesn't keep the tags in order.
            Block::Unknown((VORBIS_COMMENT, self.vorbis_comment()?)),
        ];
        for block in headers.into_iter().chain(pictures.into_iter()) {
            block
                .write_to(false, &mut to)
                .with_context(|| format!("writing block {:?}", block))?;
        }
        Block::Padding(metadata_padding)
            .write_to(true, &mut to)
            .context("writing padding")?;
        Ok(())
    }

    /// Write a STREAM's
    /// [FRAME](https://xiph.org/flac/format.html#frame) sequence,
    /// containing compressed audio samples. Returns the number of samples actually processed.
    #[instrument(skip(self, from, to), fields(number = self.number, path = ?self.pathname()), err)]
    pub fn write_audio<S: Write>(&self, from: &mut FlacReader, mut to: S) -> anyhow::Result<u64> {
        // TODO: Seek to the track start. Currently, this is only
        // called in sequence (we're parallel per-file), so no need to
        // do that rn, but it would be nice!

        let mut last_end: u64 = 0;
        let mut frame = OffsetFrame::default();
        loop {
            let packet = from
                .next_packet()
                .and_then(|packet| packet.ok_or(Error::IoError(ErrorKind::UnexpectedEof.into())))
                .with_context(|| format!("last end: {:?} vs {:?}", last_end, self.end_ts))?;

            let ts: u64 = packet.pts.get().try_into().context("negative timestamp")?;
            let dur = packet.dur.get();
            ma::assert_ge!(
                ts,
                self.start_ts,
                "Packet timestamp is not >= this track's start ts. Potential bug exposed by the previous track.",
            );

            // Adjust the frame header:
            // * Adjust sample/frame number such that each track starts at frame/sample 0. This should fix seeking.
            // * Recompute the 8-bit header CRC
            // * Recompute the 16-bit footer CRC

            let updated_buf = frame
                .process(packet)
                .with_context(|| format!("processing frame at ts {}", ts))?;
            to.write_all(&updated_buf)?;

            last_end = ts + dur;
            if last_end >= self.end_ts {
                return Ok(frame.samples_processed);
            }
        }
    }
}

fn translate_visual_key(key: StandardVisualKey) -> PictureType {
    use PictureType::*;
    match key {
        StandardVisualKey::FileIcon => Icon,
        StandardVisualKey::OtherIcon => Other,
        StandardVisualKey::FrontCover => CoverFront,
        StandardVisualKey::BackCover => CoverBack,
        StandardVisualKey::Leaflet => Leaflet,
        StandardVisualKey::Media => Media,
        StandardVisualKey::LeadArtistPerformerSoloist => LeadArtist,
        StandardVisualKey::ArtistPerformer => Artist,
        StandardVisualKey::Conductor => Conductor,
        StandardVisualKey::BandOrchestra => Band,
        StandardVisualKey::Composer => Composer,
        StandardVisualKey::Lyricist => Lyricist,
        StandardVisualKey::RecordingLocation => RecordingLocation,
        StandardVisualKey::RecordingSession => DuringRecording,
        StandardVisualKey::Performance => DuringPerformance,
        StandardVisualKey::ScreenCapture => ScreenCapture,
        StandardVisualKey::Illustration => Illustration,
        StandardVisualKey::BandArtistLogo => BandLogo,
        StandardVisualKey::PublisherStudioLogo => PublisherLogo,
        _ => Other,
    }
}

/// A FLAC stream's [Frame](https://xiph.org/flac/format.html#frame),
/// with samples that are offset such that the first frame has a
/// frame/sample offset of 0 and the others follow suit.
///
/// This is meant to be created once per [Track], and then updated for
/// all the frames making up that track.
#[derive(Default)]
pub struct OffsetFrame {
    initial_offset: Option<u64>,
    samples_processed: u64,
}

impl OffsetFrame {
    /// Processes a FLAC frame by rewriting its sample/frame offset
    /// and CRC checksums, and emits that frame in an updated byte
    /// buffer.
    ///
    /// Returns a byte buffer containing the updated frame.
    pub fn process(&mut self, packet: Packet) -> anyhow::Result<Vec<u8>> {
        let mut frame_reader = packet.as_buf_reader();
        let mut header_crc = Crc8Ccitt::new(0);
        let mut footer_crc = Crc16Ansi::new(0);
        let mut frame_out = Vec::with_capacity(packet.data.len());

        // FLAC frame magic number / reserved bits
        let sync = frame_reader.read_be_u16().context("reading frame sync")?;
        let sync_u8 = sync.to_be_bytes();
        header_crc.process_double_bytes(sync_u8);
        footer_crc.process_double_bytes(sync_u8);
        frame_out.write_all(&sync_u8)?;

        // FLAC frame description
        let desc = frame_reader.read_be_u16().context("reading frame desc")?;
        let desc_u8 = desc.to_be_bytes();
        header_crc.process_double_bytes(desc_u8);
        footer_crc.process_double_bytes(desc_u8);
        frame_out.write_all(&desc_u8)?;
        let block_size_enc = u32::from((desc & 0xf000) >> 12);
        let sample_rate_enc = u32::from((desc & 0x0f00) >> 8);

        // Next up is the frame/sample number, here we munge some data:
        let (orig_sample_offset, _sample_n_bytes) =
            utf8_decode_be_u64(&mut frame_reader).context("decoding the sample offset")?;
        if self.initial_offset.is_none() {
            debug!(orig_sample_offset, "first sample offset");
            self.initial_offset.replace(orig_sample_offset);
        }
        let sample_offset = orig_sample_offset - self.initial_offset.unwrap();
        let offset_u8 = utf8_encode_be_u64(sample_offset).context("encoding the new offset")?;
        header_crc.process_buf_bytes(&offset_u8);
        footer_crc.process_buf_bytes(&offset_u8);
        frame_out.write_all(&offset_u8)?;

        // Now, some gymnastics to read the sample rate & block size
        // if necessary (behavior dictated by the appropriate bits in
        // the `desc` fields).
        let block_samples: u64 = match block_size_enc & 0b1111 {
            0b0110 => {
                // block size is given in the next 8 bits:
                let bs_u8 = frame_reader.read_u8().context("8bit block size")?;
                header_crc.process_byte(bs_u8);
                footer_crc.process_byte(bs_u8);
                frame_out.write_all(&[bs_u8])?;
                bs_u8.into()
            }
            0b0111 => {
                // block size given in the next 16 bits:
                let bs = frame_reader.read_be_u16().context("8bit block size")?;
                let bs_u8 = bs.to_be_bytes();
                header_crc.process_double_bytes(bs_u8);
                footer_crc.process_double_bytes(bs_u8);
                frame_out.write_all(&bs_u8)?;
                bs.into()
            }
            0b0001 => 192,
            0b0000 => bail!("reserved sample count"),
            b if b & 0b1000 != 0 => 256 * 2u64.pow((b & 0b1111) - 8),
            b => 576 * 2u64.pow((b & 0b111) - 2),
        };
        match sample_rate_enc & 0b1111 {
            0b1100 => {
                // sample rate is given in the next 8 bits:
                let sr_u8 = frame_reader.read_u8().context("8bit block size")?;
                header_crc.process_byte(sr_u8);
                footer_crc.process_byte(sr_u8);
                frame_out.write_all(&[sr_u8])?;
            }
            0b1101 | 0b1110 => {
                // sample rate given in the next 16 bits:
                let bs = frame_reader.read_be_u16().context("8bit block size")?;
                let sr_u8 = bs.to_be_bytes();
                header_crc.process_double_bytes(sr_u8);
                footer_crc.process_double_bytes(sr_u8);
                frame_out.write_all(&sr_u8)?;
            }
            0b1111 => anyhow::bail!("invalid sample rate: sync-fooling string of 1s"),
            _ => {
                // No bits used for the field otherwise
            }
        }

        // What follows is the header CRC. We write out the one computed above:
        let _original_header_crc = frame_reader.read_u8().context("reading header CRC")?;
        let my_header_crc = header_crc.crc();
        footer_crc.process_byte(my_header_crc);
        frame_out.write_all(&[my_header_crc])?;

        // Next, the subframes; we do not touch them, but we do rewrite the footer CRC:
        let remainder = frame_reader.read_buf_bytes_available_ref();
        let subframes = &remainder[..remainder.len() - 2];
        footer_crc.process_buf_bytes(subframes);
        frame_out.write_all(subframes)?;

        let my_footer_crc = footer_crc.crc();
        let my_footer_crc_u8 = my_footer_crc.to_be_bytes();
        frame_out.write_all(&my_footer_crc_u8)?;
        self.samples_processed += block_samples;
        Ok(frame_out)
    }
}

/// Decodes a big-endian unsigned integer encoded via extended UTF8. In this context, extended UTF8
/// simply means the encoded UTF8 value may be up to 7 bytes for a maximum integer bit width of
/// 36-bits. Returns the number of bytes that contain the encoded number as the second value.
///
// Taken from symphonia.
fn utf8_decode_be_u64<B: symphonia_core::io::ReadBytes>(src: &mut B) -> anyhow::Result<(u64, u32)> {
    // Read the first byte of the UTF8 encoded integer.
    let mut state = u64::from(src.read_u8()?);

    // UTF8 prefixes 1s followed by a 0 to indicate the total number of bytes within the multi-byte
    // sequence. Using ranges, determine the mask that will overlap the data bits within the first
    // byte of the sequence. For values 0-128, return the value immediately. If the value falls out
    // of range return None as this is either not the start of a UTF8 sequence or the prefix is
    // incorrect.
    let mask: u8 = match state {
        0x00..=0x7f => return Ok((state, 1)),
        0xc0..=0xdf => 0x1f,
        0xe0..=0xef => 0x0f,
        0xf0..=0xf7 => 0x07,
        0xf8..=0xfb => 0x03,
        0xfc..=0xfd => 0x01,
        0xfe => 0x00,
        _ => anyhow::bail!("invalid utf-8 encoded sample/frame number"),
    };

    // Obtain the data bits from the first byte by using the data mask.
    state &= u64::from(mask);

    // Read the remaining bytes within the UTF8 sequence. Since the mask 0s out the UTF8 prefix
    // of 1s which indicate the length of the multi-byte sequence in bytes, plus an additional 0
    // bit, the number of remaining bytes to read is the number of zeros in the mask minus 2.
    // To avoid extra computation, simply loop from 2 to the number of zeros.
    for _i in 2..mask.leading_zeros() {
        // Each subsequent byte after the first in UTF8 is prefixed with 0b10xx_xxxx, therefore
        // only 6 bits are useful. Append these six bits to the result by shifting the result left
        // by 6 bit positions, and appending the next subsequent byte with the first two high-order
        // bits masked out.
        state = (state << 6) | u64::from(src.read_u8()? & 0x3f);

        // TODO: Validation? Invalid if the byte is greater than 0x3f.
    }

    Ok((state, mask.leading_zeros() - 1))
}

fn utf8_encode_be_u64(input: u64) -> anyhow::Result<Vec<u8>> {
    let mut number = input;
    let start_mask: u8 = match number.leading_zeros() {
        57..=64 => return Ok(vec![Truncate::truncate(number)]),
        53..=56 => 0b1100_0000,
        48..=52 => 0b1110_0000,
        44..=47 => 0b1111_0000,
        39..=43 => 0b1111_1000,
        34..=38 => 0b1111_1100,
        29..=33 => 0b1111_1110,
        00..=28 | 65..=u32::MAX => unreachable!("can't encode more than 7 leading bits"),
    };
    debug_assert!(
        64 - input.leading_zeros()
            <= (start_mask.count_ones() - 1) * 6 + (start_mask.count_zeros() - 1),
        "Number with {} set bits ({:b}) to be represented in {} bits",
        64 - input.leading_zeros(),
        input,
        (start_mask.count_ones() - 1) * 6 + (start_mask.count_zeros() - 1)
    );
    let len: usize = start_mask.count_ones() as usize;
    debug!(
        len,
        start_mask,
        leading_zeros = input.leading_zeros(),
        "allocating a vec for mask",
    );
    let mut val = vec![0; len];
    let mut posn = len - 1;
    while posn > 0 {
        let byte: u8 = Truncate::truncate(number);
        val[posn] = (byte & 0x3f) | 0b10000000;
        number >>= 6;
        posn -= 1;
    }
    let byte: u8 = Truncate::truncate(number);
    val[0] = byte | start_mask;
    debug_assert_eq!(
        0,
        byte >> (start_mask.count_zeros() - 1) as usize,
        "Should have 0 set bits left"
    );
    Ok(val)
}

#[cfg(test)]
mod test {
    use super::*;
    use proptest::{prop_assert_eq, proptest};
    use std::fmt;
    use symphonia_core::io::BufReader;

    struct V<'a>(&'a [u8]);

    impl<'a> fmt::Binary for V<'a> {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            // extract the value using tuple idexing
            // and create reference to 'vec'
            let vec = &self.0;

            // @count -> the index of the value,
            // @n     -> the value
            for (count, n) in vec.iter().enumerate() {
                if count != 0 {
                    write!(f, " ")?;
                }

                write!(f, "{:b}", n)?;
            }

            Ok(())
        }
    }

    proptest! {
        #[test]
        fn test_encoding(input in 0..(2u64.pow(35))) {
            let encoded = utf8_encode_be_u64(input).expect("encoding");
            let mut buf = BufReader::new(&encoded);
            let decoded = utf8_decode_be_u64(&mut buf).unwrap_or_else(|_| panic!("decoding {:b}", V(&encoded)));
            prop_assert_eq!((input, encoded.len() as u32), decoded,
                "received:\n{:#064b} but wanted:\n{:#064b}",
                decoded.0, input);
        }
    }
}
