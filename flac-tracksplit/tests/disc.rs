//! Splits synthetic FLAC files in memory.

mod common;

use common::*;
use flac_tracksplit::{CueSheet, DirPattern, Disc, OutputDir, Placeholder, split_one_file};
use std::{fs, io::Cursor, path::Path};

#[test]
fn plan_and_split_in_memory() {
    let dir = test_dir("in_memory");
    let flac = dir.join("in.flac");
    let cue = dir.join("in.cue");
    write_flac(&flac, &[("DATE", "1999-12-31")], None);
    fs::write(&cue, CUE).unwrap();
    let source = Cursor::new(fs::read(&flac).unwrap());
    let mut disc = Disc::read(source, Some(CueSheet::parse(CUE).unwrap())).unwrap();

    assert!(disc.has_cue_sheet());
    assert_eq!(disc.sample_rate(), 44100);
    // From the FLAC file and the CUE sheet, respectively:
    assert_eq!(disc.album_tag("DATE").as_deref(), Some("1999-12-31"));
    assert_eq!(disc.album_tag("ALBUM").as_deref(), Some("Album"));
    assert_eq!(disc.album_tag("GENRE"), None);

    let details = Placeholder::ALL.map(|detail| disc.album_detail(detail));
    let details = details.each_ref().map(Option::as_deref);
    assert_eq!(details, [Some("Artist"), Some("Album"), Some("1999")]);

    // Directories that are parsed as patterns contain the tracks directly:
    for (dir, expected) in [("", "01.One.flac"), ("{{x}}", "{x}/01.One.flac")] {
        let dir = OutputDir::Pattern(DirPattern::parse(dir).unwrap());
        assert_eq!(disc.plan(&dir).unwrap()[0].path, Path::new(expected));
    }

    let pattern = |name: &str| OutputDir::parse(name.into()).unwrap();
    assert!(disc.plan(&pattern("{album_year}")).is_ok());
    let plan = disc.plan(&pattern("{album_name}")).unwrap();
    let tracks: Vec<_> = plan
        .iter()
        .map(|p| (p.path.as_path(), p.track.start_ts, p.track.end_ts))
        .collect();
    let album = Path::new("Album");
    let end = u64::from(BLOCKS) * u64::from(BLOCK_SIZE);
    assert_eq!(
        tracks,
        [
            (album.join("01.One.flac").as_path(), 0, 5880),
            (album.join("02.Two.flac").as_path(), 5880, end),
        ]
    );
    assert!(!album.exists(), "planning must not write anything");

    // The result has the same audio as when splitting the file on disk:
    let on_disk = split_one_file(&flac, &OutputDir::Base(dir.clone()), 0, Some(&cue)).unwrap();
    for (planned, expected) in plan.iter().zip(on_disk) {
        let mut track = vec![];
        disc.write_track(planned, 0, &mut track).unwrap();
        let path = dir.join("track.flac");
        fs::write(&path, track).unwrap();
        assert_eq!(blocks(&path), blocks(&expected));
        assert_eq!(tag(&path, "TITLE"), tag(&expected, "TITLE"));
    }
}

#[test]
fn embedded_cue_and_unsatisfiable_pattern() {
    let dir = test_dir("in_memory_embedded");
    let flac = dir.join("in.flac");
    write_flac(&flac, &[], Some(embedded_cue(&[(1, 0, &[0])])));
    let disc = Disc::read(Cursor::new(fs::read(&flac).unwrap()), None).unwrap();
    assert!(disc.has_cue_sheet());
    let error = disc
        .plan(&OutputDir::parse("{album_name}".into()).unwrap())
        .unwrap_err();
    assert!(error.to_string().contains("{album_name}"), "{error}");
}

#[test]
fn apostrophes_in_names() {
    let dir = test_dir("apostrophes");
    let flac = dir.join("in.flac");
    let tags = [
        ("ARTIST", "'Til Tuesday"),
        ("ALBUM", "Everything’s Different?"),
        ("TITLE[1]", "Don't \"Stop\""),
    ];
    write_flac(&flac, &tags, Some(embedded_cue(&[(1, 0, &[0])])));
    let disc = Disc::read(Cursor::new(fs::read(&flac).unwrap()), None).unwrap();
    let expected = Path::new("'Til Tuesday/Everything’s Different_/01.Don't _Stop_.flac");
    for dir in ["", "{album_artist}/{album_name}"] {
        let plan = disc.plan(&OutputDir::parse(dir.into()).unwrap()).unwrap();
        assert_eq!(plan[0].path, expected);
    }
}

#[test]
fn not_a_flac_file() {
    let error = Disc::read(Cursor::new(b"RIFF1234".to_vec()), None)
        .err()
        .unwrap();
    assert!(error.to_string().contains("flac reader"), "{error}");
}
