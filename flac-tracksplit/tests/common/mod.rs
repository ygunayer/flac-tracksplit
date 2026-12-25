//! Helpers to make and inspect synthetic FLAC files.

#![allow(dead_code)] // Not every test uses all of these.

use metaflac::block::{Block, CueSheet, CueSheetTrack, CueSheetTrackIndex, StreamInfo};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};
use symphonia_bundle_flac::FlacReader;
use symphonia_core::{
    checksum::{Crc8Ccitt, Crc16Ansi},
    formats::FormatReader,
    io::{MediaSourceStream, Monitor},
};

pub const BLOCK_SIZE: u16 = 256;
/// The number of blocks in a synthetic FLAC file.
pub const BLOCKS: u8 = 100;

/// An external CUE sheet; track 2 starts at sample 5880, in block 22.
pub const CUE: &str = r#"PERFORMER "Artist"
TITLE "Album"
FILE "in.wav" WAVE
  TRACK 01 AUDIO
    TITLE "One"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE "Two"
    PERFORMER "Guest"
    INDEX 01 00:00:10
"#;

/// Make an empty directory for a test.
pub fn test_dir(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if dir.exists() {
        fs::remove_dir_all(&dir).unwrap();
    }
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Make a 44.1kHz mono FLAC file, in which all samples of a block are that block's number.
pub fn write_flac(path: &Path, tags: &[(&str, &str)], cue_sheet: Option<CueSheet>) {
    let mut info = StreamInfo::new();
    info.min_block_size = BLOCK_SIZE;
    info.max_block_size = BLOCK_SIZE;
    info.sample_rate = 44100;
    info.num_channels = 1;
    info.bits_per_sample = 16;
    info.total_samples = u64::from(BLOCKS) * u64::from(BLOCK_SIZE);
    info.md5 = vec![0; 16];
    let mut blocks = vec![Block::StreamInfo(info)];
    if !tags.is_empty() {
        let mut comment = metaflac::block::VorbisComment::new();
        for (key, value) in tags {
            let values = comment.comments.entry(key.to_string()).or_default();
            values.push(value.to_string());
        }
        blocks.push(Block::VorbisComment(comment));
    }
    blocks.extend(cue_sheet.map(Block::CueSheet));

    let mut out = b"fLaC".to_vec();
    for (i, block) in blocks.iter().enumerate() {
        block.write_to(i + 1 == blocks.len(), &mut out).unwrap();
    }
    for n in 0..BLOCKS {
        assert!(n < 0x80, "would need a multi-byte frame number");
        // sync, 256 samples at 44.1kHz, mono 16 bit, frame number:
        let mut frame = vec![0xff, 0xf8, 0x89, 0x08, n];
        let mut crc = Crc8Ccitt::new(0);
        crc.process_buf_bytes(&frame);
        frame.push(crc.crc());
        // A constant subframe:
        frame.extend([0, 0, n]);
        let mut crc = Crc16Ansi::new(0);
        crc.process_buf_bytes(&frame);
        frame.extend(crc.crc().to_be_bytes());
        out.extend(frame);
    }
    fs::write(path, out).unwrap();
}

/// Make an embedded CUE sheet from tracks' numbers, offsets and relative index offsets.
pub fn embedded_cue(tracks: &[(u8, u64, &[u64])]) -> CueSheet {
    CueSheet {
        catalog_num: "\0".repeat(128),
        num_leadin: 0,
        is_cd: false,
        tracks: tracks
            .iter()
            .map(|(number, offset, indices)| CueSheetTrack {
                offset: *offset,
                number: *number,
                isrc: "\0".repeat(12),
                is_audio: true,
                pre_emphasis: false,
                indices: indices
                    .iter()
                    .zip(0..)
                    .map(|(offset, point_num)| CueSheetTrackIndex {
                        offset: *offset,
                        point_num,
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Read back which blocks of the original file a track consists of.
pub fn blocks(path: &Path) -> Vec<u8> {
    let stream = MediaSourceStream::new(Box::new(File::open(path).unwrap()), Default::default());
    let mut reader = FlacReader::try_new(stream, Default::default()).unwrap();
    let mut blocks = vec![];
    while let Some(packet) = reader.next_packet().unwrap() {
        // Frames must be renumbered to start at 0 in every track.
        assert_eq!(
            packet.pts.get(),
            blocks.len() as i64 * i64::from(BLOCK_SIZE)
        );
        blocks.push(packet.data[8]);
    }
    let info = metaflac::Tag::read_from_path(path).unwrap();
    assert_eq!(
        info.get_streaminfo().unwrap().total_samples,
        blocks.len() as u64 * u64::from(BLOCK_SIZE)
    );
    blocks
}

/// Read all values of a tag from a track.
pub fn tag_values(path: &Path, name: &str) -> Vec<String> {
    let tag = metaflac::Tag::read_from_path(path).unwrap();
    let values = tag.get_vorbis(name).into_iter().flatten();
    values.map(str::to_string).collect()
}

/// Read a tag from a track.
pub fn tag(path: &Path, name: &str) -> Option<String> {
    let tag = metaflac::Tag::read_from_path(path).unwrap();
    let mut values = tag.get_vorbis(name)?;
    values.next().map(str::to_string)
}

/// Read the names of all tags of a file, in order.
pub fn tag_names(path: &Path) -> Vec<String> {
    let stream = MediaSourceStream::new(Box::new(File::open(path).unwrap()), Default::default());
    let mut reader = FlacReader::try_new(stream, Default::default()).unwrap();
    let metadata = reader.metadata();
    let tags = &metadata.current().unwrap().media.tags;
    tags.iter().map(|tag| tag.raw.key.clone()).collect()
}
