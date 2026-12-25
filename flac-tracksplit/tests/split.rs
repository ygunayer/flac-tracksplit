//! Splits synthetic FLAC files using the library.

mod common;

use common::*;
use flac_tracksplit::{OutputDir, split_one_file};
use std::{fs, path::Path};

fn range(from: u8, to: u8) -> Vec<u8> {
    (from..to).collect()
}

#[test]
fn external_cue_without_flac_tags() {
    let dir = test_dir("external_cue");
    let (flac, cue) = (dir.join("in.flac"), dir.join("in.cue"));
    write_flac(&flac, &[], None);
    fs::write(&cue, CUE).unwrap();

    let paths = split_one_file(&flac, &OutputDir::Base(dir.clone()), 0, Some(&cue)).unwrap();
    // The album's artist determines the directory, even for the guest's track.
    let album = dir.join("Artist").join("Album");
    assert_eq!(
        paths,
        [album.join("01.One.flac"), album.join("02.Two.flac")]
    );
    assert_eq!(blocks(&paths[0]), range(0, 23));
    assert_eq!(blocks(&paths[1]), range(23, BLOCKS));
    for (path, name, value) in [
        (&paths[0], "ARTIST", "Artist"),
        (&paths[0], "TRACKNUMBER", "1"),
        (&paths[1], "ARTIST", "Guest"),
        (&paths[1], "ALBUMARTIST", "Artist"),
        (&paths[1], "TITLE", "Two"),
        (&paths[1], "TRACKNUMBER", "2"),
    ] {
        assert_eq!(tag(path, name).as_deref(), Some(value), "{name}");
    }
}

#[test]
fn track_tags_in_flac_win_over_external_cue() {
    let dir = test_dir("tag_precedence");
    let (flac, cue) = (dir.join("in.flac"), dir.join("in.cue"));
    write_flac(
        &flac,
        &[
            ("ALBUM", "From FLAC"),
            ("TITLE", "Whole"),
            ("TITLE[1]", "Uno"),
        ],
        None,
    );
    fs::write(&cue, CUE).unwrap();

    let paths = split_one_file(&flac, &OutputDir::Base(dir.clone()), 0, Some(&cue)).unwrap();
    let album = dir.join("Artist").join("From FLAC");
    assert_eq!(
        paths,
        [album.join("01.Uno.flac"), album.join("02.Two.flac")]
    );
    assert_eq!(tag(&paths[0], "TITLE").as_deref(), Some("Uno"));
}

#[test]
fn external_cue_replaces_embedded_one() {
    let dir = test_dir("replace_embedded");
    let (flac, cue) = (dir.join("in.flac"), dir.join("in.cue"));
    let embedded = embedded_cue(&[(1, 0, &[0]), (2, 2560, &[0]), (3, 5120, &[0])]);
    write_flac(&flac, &[("ALBUM", "Album")], Some(embedded));
    fs::write(&cue, CUE).unwrap();
    let base = OutputDir::Base(dir);

    assert_eq!(split_one_file(&flac, &base, 0, None).unwrap().len(), 3);
    assert_eq!(
        split_one_file(&flac, &base, 0, Some(&cue)).unwrap().len(),
        2
    );
}

#[test]
fn external_and_embedded_cue_split_alike() {
    let dir = test_dir("alike");
    let (plain, embedded) = (dir.join("plain.flac"), dir.join("embedded.flac"));
    let cue = dir.join("in.cue");
    let tags = [("ALBUM", "Album")];
    // Hidden audio before track 1, and a pregap on track 2; 588 samples per CD frame.
    fs::write(
        &cue,
        "TRACK 01 AUDIO\nINDEX 00 00:00:00\nINDEX 01 00:00:05\n\
         TRACK 02 AUDIO\nINDEX 00 00:00:15\nINDEX 01 00:00:20\n",
    )
    .unwrap();
    write_flac(&plain, &tags, None);
    // The indices of the first track are 00 and 01; the lead-out is track 170.
    let sheet = embedded_cue(&[
        (1, 0, &[0, 5 * 588]),
        (2, 15 * 588, &[0, 5 * 588]),
        (170, u64::from(BLOCKS) * u64::from(BLOCK_SIZE), &[]),
    ]);
    write_flac(&embedded, &tags, Some(sheet));

    let split = |flac: &Path, cue: Option<&Path>, out: &str| -> Vec<_> {
        split_one_file(flac, &OutputDir::Base(dir.join(out)), 0, cue)
            .unwrap()
            .iter()
            .map(|path| {
                let name = path.strip_prefix(dir.join(out)).unwrap().to_owned();
                (name, blocks(path))
            })
            .collect()
    };
    let external = split(&plain, Some(&cue), "external");
    assert_eq!(external, split(&embedded, None, "embedded"));
    let contents: Vec<_> = external.into_iter().map(|(_, blocks)| blocks).collect();
    assert_eq!(contents, [range(0, 12), range(12, 35), range(35, BLOCKS)]);
}

#[test]
fn embedded_track_numbers_are_kept() {
    let dir = test_dir("track_numbers");
    let flac = dir.join("in.flac");
    // The sheet doesn't have to start at track 1, or be without gaps.
    let sheet = embedded_cue(&[(3, 0, &[0]), (7, 5880, &[0])]);
    write_flac(&flac, &[("TITLE[7]", "Seven")], Some(sheet));
    let base = OutputDir::Base(dir);
    let names: Vec<_> = split_one_file(&flac, &base, 0, None)
        .unwrap()
        .iter()
        .map(|path| path.file_name().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["03.flac", "07.Seven.flac"]);
}

#[test]
fn no_cue_at_all() {
    let dir = test_dir("no_cue");
    let flac = dir.join("in.flac");
    write_flac(&flac, &[("ALBUM", "Album")], None);
    let paths = split_one_file(&flac, &OutputDir::Base(dir), 0, None).unwrap();
    assert!(paths.is_empty());
}

#[test]
fn pattern_with_embedded_cue() {
    let dir = test_dir("pattern");
    let flac = dir.join("in.flac");
    write_flac(
        &flac,
        &[
            ("album", "A/B"),
            ("ARTIST[1]", "Someone"),
            ("DATE", "1999-12-31"),
        ],
        Some(embedded_cue(&[(1, 0, &[0]), (2, 5880, &[0])])),
    );
    let pattern = |name| OutputDir::parse(dir.join(name).into()).unwrap();

    let paths = split_one_file(&flac, &pattern("{album_name} ({album_year})/x"), 0, None).unwrap();
    let album = dir.join("A_B (1999)").join("x");
    assert_eq!(paths, [album.join("01.flac"), album.join("02.flac")]);

    // A single track's artist isn't the album's, so this fails without writing anything:
    let error = split_one_file(&flac, &pattern("by/{album_artist}"), 0, None).unwrap_err();
    assert!(error.to_string().contains("{album_artist}"), "{error}");
    assert!(!dir.join("by").exists());
}

/// The tags stay in order, so splitting a file again results in identical files.
#[test]
fn consistent_output() {
    let dir = test_dir("consistent_output");
    let names = [
        "ALBUM", "DATE", "GENRE", "ARTIST", "COMPOSER", "LABEL", "TITLE",
    ];
    write_flac(
        &dir.join("in.flac"),
        &names.map(|name| (name, name)),
        Some(embedded_cue(&[(1, 0, &[0])])),
    );
    let split = |to: &str| {
        let output_dir = OutputDir::Base(dir.join(to));
        split_one_file(dir.join("in.flac"), &output_dir, 0, None).unwrap()
    };
    let (first, second) = (split("first"), split("second"));
    assert_eq!(first.len(), 1);
    assert_eq!(tag_names(&first[0]), tag_names(&dir.join("in.flac")));
    assert_eq!(fs::read(&first[0]).unwrap(), fs::read(&second[0]).unwrap());
}

/// All values of repeated tags are kept, but a track's own ones replace the album's.
#[test]
fn repeated_tags() {
    let dir = test_dir("repeated_tags");
    let tags = [
        ("ALBUM", "Album"),
        ("GENRE", "Rock"),
        ("GENRE", "Pop"),
        ("ARTIST", "Various"),
        ("ARTIST[2]", "Someone"),
        ("ARTIST[2]", "Guest"),
        ("Genre[2]", "Jazz"),
    ];
    let cue = embedded_cue(&[(1, 0, &[0]), (2, 5880, &[0])]);
    write_flac(&dir.join("in.flac"), &tags, Some(cue));
    let output_dir = OutputDir::Base(dir.clone());
    let paths = split_one_file(dir.join("in.flac"), &output_dir, 0, None).unwrap();

    assert_eq!(tag_values(&paths[0], "GENRE"), ["Rock", "Pop"]);
    assert_eq!(tag_values(&paths[0], "ARTIST"), ["Various"]);
    assert_eq!(tag_values(&paths[1], "GENRE"), ["Jazz"]);
    assert_eq!(tag_values(&paths[1], "ARTIST"), ["Someone", "Guest"]);
    // The tracks stay together, despite their different artists.
    let album = dir.join("Various").join("Album");
    assert_eq!(paths, [album.join("01.flac"), album.join("02.flac")]);
}
