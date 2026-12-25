//! Uses sessions like the web page does, but without a browser.

#[path = "../../flac-tracksplit/tests/common/mod.rs"]
mod common;

use common::*;
use flac_tracksplit_web::{Host, Request, Response, Session};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
use symphonia_core::io::MediaSource;

const TAGS: &[(&str, &str)] = &[("ALBUM", "Album"), ("ARTIST", "Artist"), ("DATE", "1999")];

struct Files {
    dir: PathBuf,
    output: Vec<u8>,
}

impl Host for Files {
    fn flac(&self) -> io::Result<impl MediaSource + 'static> {
        File::open(self.dir.join("in.flac"))
    }

    fn cue(&self) -> io::Result<Vec<u8>> {
        fs::read(self.dir.join("in.cue"))
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.output.extend(bytes);
        Ok(())
    }
}

fn session(dir: &Path) -> Session<Files> {
    Session::new(Files {
        dir: dir.into(),
        output: vec![],
    })
}

/// Send a request, and get the response as JSON.
fn send(session: &mut Session<Files>, request: &str) -> String {
    let request: Request = serde_json::from_str(request).unwrap();
    serde_json::to_string(&session.handle(request)).unwrap()
}

fn assert_done(session: &mut Session<Files>, request: &str) {
    assert_eq!(send(session, request), "{}", "{request}");
}

#[test]
fn split_with_cue_sheet() {
    let dir = test_dir("web_cue");
    write_flac(&dir.join("in.flac"), TAGS, None);
    fs::write(dir.join("in.cue"), CUE).unwrap();
    let mut session = session(&dir);
    assert_done(&mut session, r#"{"type":"checkCue"}"#);
    assert_eq!(
        send(&mut session, r#"{"type":"load","useCue":true}"#),
        r#"{"name":"Album","artist":"Artist","year":"1999","hasCueSheet":true,"encoding":null,"#
            .to_string()
            + r#""tracks":[{"number":1,"title":"One","artist":"Artist","seconds":0},"#
            + r#"{"number":2,"title":"Two","artist":"Guest","seconds":0}]}"#
    );
    assert_eq!(
        send(
            &mut session,
            r#"{"type":"plan","folder":"a\\{album_name}/./b"}"#
        ),
        r#"{"paths":["a/Album/b/01.One.flac","a/Album/b/02.Two.flac"]}"#
    );

    // It can be split more than once.
    for _ in 0..2 {
        assert_done(&mut session, r#"{"type":"start","folder":"x"}"#);
        for expected in [0..23, 23..BLOCKS] {
            session.host().output.clear();
            assert_done(&mut session, r#"{"type":"writeTrack","zip":false}"#);
            let track = dir.join("track.flac");
            fs::write(&track, &session.host().output).unwrap();
            assert_eq!(blocks(&track), expected.collect::<Vec<_>>());
            assert_eq!(tag(&track, "ALBUM").as_deref(), Some("Album"));
        }
        let error = send(&mut session, r#"{"type":"writeTrack","zip":false}"#);
        assert!(error.contains("no more tracks"), "{error}");
    }
}

#[test]
fn split_embedded_to_zip() {
    let dir = test_dir("web_zip");
    let tags = [TAGS, &[("TITLE[1]", "Käse"), ("TITLE[2]", "Two")]].concat();
    let cue = embedded_cue(&[(1, 0, &[0]), (2, 5880, &[0])]);
    write_flac(&dir.join("in.flac"), &tags, Some(cue));
    let mut session = session(&dir);
    let album = send(&mut session, r#"{"type":"load","useCue":false}"#);
    assert!(album.contains("Käse"), "{album}");
    assert_done(&mut session, r#"{"type":"start","folder":"{album_name}"}"#);
    for _ in 0..2 {
        assert_done(&mut session, r#"{"type":"writeTrack","zip":true}"#);
    }
    assert_done(&mut session, r#"{"type":"finishZip"}"#);

    let zip = &session.host().output;
    let u16_at = |i: usize| usize::from(u16::from_le_bytes(zip[i..][..2].try_into().unwrap()));
    let u32_at = |i: usize| u32::from_le_bytes(zip[i..][..4].try_into().unwrap()) as usize;
    let end = zip.len() - 22;
    assert_eq!(&zip[end..][..4], b"PK\x05\x06");
    assert_eq!(u16_at(end + 10), 2);
    let mut entry = u32_at(end + 16);
    for (path, expected) in [
        ("Album/01.Käse.flac", 0..23),
        ("Album/02.Two.flac", 23..BLOCKS),
    ] {
        assert_eq!(&zip[entry..][..4], b"PK\x01\x02");
        let name_length = u16_at(entry + 28);
        assert_eq!(&zip[entry + 46..][..name_length], path.as_bytes());
        let header = u32_at(entry + 42);
        assert_eq!(&zip[header..][..4], b"PK\x03\x04");
        assert_eq!(&zip[header + 30..][..name_length], path.as_bytes());
        // Both have the same checksum and sizes:
        assert_eq!(zip[header + 14..][..12], zip[entry + 16..][..12]);
        let contents = &zip[header + 30 + name_length..][..u32_at(entry + 24)];
        assert_eq!(crc32fast::hash(contents) as usize, u32_at(entry + 16));
        let track = dir.join("track.flac");
        fs::write(&track, contents).unwrap();
        assert_eq!(blocks(&track), expected.collect::<Vec<_>>());
        entry += 46 + name_length;
    }
    assert_eq!(entry, end);
}

#[test]
fn encodings() {
    let dir = test_dir("web_encoding");
    write_flac(&dir.join("in.flac"), &[], None);
    let mut cue = b"TITLE \"".to_vec();
    cue.extend([0xcf, 0xe5, 0xf0, 0xe2, 0xe0, 0xff]); // "Первая" in windows-1251
    cue.extend(b"\"\nTRACK 01 AUDIO\nINDEX 01 00:00:00");
    fs::write(dir.join("in.cue"), cue).unwrap();
    let mut session = session(&dir);
    let info = send(&mut session, r#"{"type":"info"}"#);
    assert!(info.contains(r#"{"name":"Cyrillic","label":"windows-1251"}"#));
    for (label, name) in [("windows-1251", "Первая"), ("windows-1252", "Ïåðâàÿ")] {
        let request = format!(r#"{{"type":"load","useCue":true,"encoding":"{label}"}}"#);
        let album = send(&mut session, &request);
        assert!(album.contains(name) && album.contains(label), "{album}");
    }
}

#[test]
fn errors() {
    let dir = test_dir("web_errors");
    let mut session = session(&dir);
    let mut assert_error = |request: &str, expected: &str| {
        let response = session.handle(serde_json::from_str(request).unwrap());
        let Response::Error { error } = response else {
            panic!("{request}: {response:?}");
        };
        assert!(error.contains(expected), "{error}");
    };
    assert_error(r#"{"type":"plan","folder":""}"#, "no FLAC file");
    assert_error(r#"{"type":"checkCue"}"#, "Can't read the CUE sheet");
    fs::write(dir.join("in.cue"), "TRACK 01 DATA").unwrap();
    assert_error(r#"{"type":"checkCue"}"#, "only AUDIO tracks");
    fs::write(dir.join("in.flac"), "not a FLAC file").unwrap();
    assert_error(
        r#"{"type":"load","useCue":false}"#,
        "Can't read the FLAC file",
    );
    write_flac(&dir.join("in.flac"), &[], None);
    fs::write(dir.join("in.cue"), CUE).unwrap();
    session.handle(serde_json::from_str(r#"{"type":"load","useCue":true}"#).unwrap());
    let mut assert_error = |folder: &str, expected: &str| {
        let response = session.handle(Request::Plan {
            folder: folder.into(),
        });
        let Response::Error { error } = response else {
            panic!("{folder}: {response:?}");
        };
        assert!(error.contains(expected), "{error}");
    };
    assert_error("../x", "can't lead out");
    assert_error("..\\x", "can't lead out");
    assert_error("/x", "can't lead out");
    assert_error("C:/x", "can't contain any of");
    assert_error("{album_year}", "DATE or YEAR");
}
