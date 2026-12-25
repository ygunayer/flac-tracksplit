//! Runs the flac-tracksplit binary on synthetic FLAC files.

#[path = "../../flac-tracksplit/tests/common/mod.rs"]
mod common;

use common::*;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flac-tracksplit"))
        .current_dir(dir)
        .env_remove("RUST_LOG")
        .args(args)
        .output()
        .unwrap()
}

#[track_caller]
fn assert_fails(output: Output, message: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains(message), "{stderr}");
}

#[test]
fn external_cue_and_pattern() {
    let dir = test_dir("cli");
    write_flac(&dir.join("in.flac"), &[("DATE", "1999")], None);
    fs::write(dir.join("in.cue"), CUE).unwrap();
    let output_dir = "out/{album_name} ({album_year})";

    let args = ["--output-dir", output_dir, "--input-cue-file", "in.cue"];
    let output = run(&dir, &[&args[..], &["in.flac"]].concat());
    assert!(output.status.success(), "{output:?}");
    let album = dir.join("out").join("Album (1999)");
    assert_eq!(blocks(&album.join("01.One.flac")).len(), 23);
    assert_eq!(blocks(&album.join("02.Two.flac")).len(), 77);

    assert_fails(
        run(&dir, &[&args[..], &["in.flac", "in.flac"]].concat()),
        "exactly one .flac file, but 2 were given",
    );
}

/// Without arguments there's a window, which isn't possible without a display.
#[cfg(target_os = "linux")]
#[test]
fn window_without_display() {
    let output = Command::new(env!("CARGO_BIN_EXE_flac-tracksplit"))
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .output()
        .unwrap();
    assert_fails(output, "Can't open a window");
}

#[test]
fn failures() {
    let dir = test_dir("cli_failures");
    write_flac(
        &dir.join("in.flac"),
        &[("ALBUM", "Album")],
        Some(embedded_cue(&[(1, 0, &[0])])),
    );
    fs::write(dir.join("latin1.cue"), b"TITLE \"K\xe4se\"\n").unwrap();

    assert_fails(
        run(&dir, &["--output-dir", "{album_year}", "in.flac"]),
        "can't fill in {album_year}",
    );
    assert_fails(
        run(&dir, &["--output-dir", "{nonsense}", "in.flac"]),
        "unknown placeholder {nonsense}",
    );
    assert_fails(
        run(&dir, &["--input-cue-file", "missing.cue", "in.flac"]),
        "missing.cue",
    );
    assert_fails(
        run(&dir, &["--input-cue-file", "latin1.cue", "in.flac"]),
        "not UTF-8",
    );
    // Nothing was written:
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
}
