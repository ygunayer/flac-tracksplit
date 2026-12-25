# flac-tracksplit (unofficial fork)

> **Unofficial fork.** Andreas Fuchs designed and wrote the original [flac-tracksplit](https://github.com/boinkor-net/flac-tracksplit). If you only need to split files with embedded CUE sheets, please use the original.
>
> This fork adds external CUE sheets, output directory patterns and prebuilt binaries. An AI assistant helped write these changes, and the original author has not reviewed or endorsed them. Please [report problems with this fork here](https://github.com/ygunayer/flac-tracksplit/issues), not to the original project.

`flac-tracksplit` splits a whole-disc FLAC file into one FLAC file per track, using an embedded or external CUE sheet. It copies the audio without re-encoding it, and keeps tags and cover art.

[![CI](https://github.com/ygunayer/flac-tracksplit/actions/workflows/ci.yml/badge.svg)](https://github.com/ygunayer/flac-tracksplit/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/ygunayer/flac-tracksplit)](https://github.com/ygunayer/flac-tracksplit/releases/latest)

## Install

1. Download the archive for your system:

   | System | Download |
   | --- | --- |
   | Windows (x86-64) | [flac-tracksplit-x86_64-pc-windows-msvc.zip](https://github.com/ygunayer/flac-tracksplit/releases/latest/download/flac-tracksplit-x86_64-pc-windows-msvc.zip) |
   | Linux (x86-64) | [flac-tracksplit-x86_64-unknown-linux-gnu.tar.gz](https://github.com/ygunayer/flac-tracksplit/releases/latest/download/flac-tracksplit-x86_64-unknown-linux-gnu.tar.gz) |
   | Linux (ARM64) | [flac-tracksplit-aarch64-unknown-linux-gnu.tar.gz](https://github.com/ygunayer/flac-tracksplit/releases/latest/download/flac-tracksplit-aarch64-unknown-linux-gnu.tar.gz) |
   | Any Linux (x86-64), command line only | [flac-tracksplit-x86_64-unknown-linux-musl.tar.gz](https://github.com/ygunayer/flac-tracksplit/releases/latest/download/flac-tracksplit-x86_64-unknown-linux-musl.tar.gz) |
   | Any Linux (ARM64), command line only | [flac-tracksplit-aarch64-unknown-linux-musl.tar.gz](https://github.com/ygunayer/flac-tracksplit/releases/latest/download/flac-tracksplit-aarch64-unknown-linux-musl.tar.gz) |
   | macOS (Apple silicon) | [flac-tracksplit-aarch64-apple-darwin.tar.gz](https://github.com/ygunayer/flac-tracksplit/releases/latest/download/flac-tracksplit-aarch64-apple-darwin.tar.gz) |
   | macOS (Intel) | [flac-tracksplit-x86_64-apple-darwin.tar.gz](https://github.com/ygunayer/flac-tracksplit/releases/latest/download/flac-tracksplit-x86_64-apple-darwin.tar.gz) |

2. Unpack it.
3. Run `flac-tracksplit` to open the [desktop app](#desktop-app), or use it from the [command line](#command-line).

On Linux, the desktop app needs glibc 2.28 or newer, as in Ubuntu 20.04, Debian 10 or RHEL 8. The versions for any Linux also work on older systems and on those without glibc, such as Alpine.

The binaries carry no code signature, so Windows and macOS may warn about them. On macOS, run `xattr -d com.apple.quarantine flac-tracksplit` to allow the program. Each [release](https://github.com/ygunayer/flac-tracksplit/releases) includes checksums in `SHA256SUMS`.

To build from source instead, install [Rust](https://rustup.rs/) and run:

```sh
cargo install --git https://github.com/ygunayer/flac-tracksplit flac-tracksplit-app
```

The `flac-tracksplit` crate on crates.io contains the original version, without this fork's changes.

## Desktop app

Run `flac-tracksplit` without arguments to open the app:

1. Drop a FLAC file on the window. Without an embedded CUE sheet, the app looks for `album.cue` or `album.flac.cue` next to `album.flac`. To use another CUE sheet, drop that too.
2. Check the tracks. If the titles look wrong, choose another text encoding.
3. Choose where to save the tracks. The folder name accepts the same [placeholders](#output-paths) as `--output-dir`.
4. Press **Split**.

The cog button lets you change the appearance, spacing and text size.

<img src="docs/app.png" width="600" alt="The desktop app, showing an album's tracks and where to save them">

## Web page

The [web page](https://ygunayer.github.io/flac-tracksplit/) works like the desktop app, without installing anything. The files stay on your device.

1. Drop a FLAC file on the page. Without an embedded CUE sheet, drop the CUE file together with it.
2. Choose where to save the tracks. Every browser can save a ZIP file. Browsers that support it, such as Chrome and Edge on a computer, can also save directly to a folder.
3. Press **Split**.

<img src="docs/web.png" width="600" alt="The web page, showing the same album">

To run the page on your own computer, build it, put both files in one directory and serve that with any web server:

```sh
rustup target add wasm32-unknown-unknown
cargo build --package flac-tracksplit-web --profile web --target wasm32-unknown-unknown
mkdir page
cp flac-tracksplit-web/index.html target/wasm32-unknown-unknown/web/flac_tracksplit_web.wasm page
```

## Command line

```sh
flac-tracksplit [OPTIONS] [FLAC FILES]...
```

Split files that contain an embedded CUE sheet:

```sh
flac-tracksplit --output-dir music album1.flac album2.flac
```

Split a file with an external CUE sheet:

```sh
flac-tracksplit --output-dir music --input-cue-file album.cue album.flac
```

Choose the album directory with a pattern:

```sh
flac-tracksplit --output-dir "music/{album_name} ({album_year})" album.flac
```

### Options

| Option | Default | Description |
| --- | --- | --- |
| `--output-dir <DIR>` | `./` | Directory or [pattern](#output-paths) that determines where the tracks go |
| `--input-cue-file <FILE>` | | [External CUE sheet](#external-cue-sheets) to use instead of the embedded one |
| `--metadata-padding <SIZE>` | `2kB` | Free space to reserve in each track for later tag edits |
| `--help` | | Show the help text |
| `--version` | | Show the version |

### Output paths

Without placeholders in `--output-dir`, each track goes to:

```text
<DIR>/<Album artist>/<Date> - <Album>/<Track number>.<Title>.flac
```

With placeholders, each track goes directly into the directory that the pattern describes:

```text
<DIR>/<Track number>.<Title>.flac
```

| Placeholder | Value |
| --- | --- |
| `{album_artist}` | `ALBUMARTIST` tag, or `ARTIST` if missing |
| `{album_name}` | `ALBUM` tag |
| `{album_year}` | Year from the `DATE` tag, or from `YEAR` if missing |

- Put quotes around patterns. Common shells on Linux, macOS and Windows then need no further escaping.
- If an album lacks the tags for a placeholder, the program stops with an error and writes no tracks for that album.
- To use a literal brace in a directory name, double it: `{{` or `}}`.
- Characters in tags that could cause trouble in paths, such as `/` and `:`, turn into `_`.
- For albums with several discs (`TOTALDISCS` above 1), file names start with the disc number, as in `02-01.Title.flac`.
- Audio before the first track goes into a separate track with the number `00`.

### External CUE sheets

- `--input-cue-file` works with exactly one FLAC file at a time.
- The CUE file must use UTF-8, refer to only one audio file and contain only audio tracks.
- The program reads titles, performers, ISRCs and the `REM` fields `DATE`, `GENRE`, `DISCNUMBER` and `TOTALDISCS`.
- Album tags in the FLAC file take priority over the CUE sheet. So do tags for a specific track, such as `TITLE[1]`.

### Track boundaries

- If a track has a pregap (`INDEX 00`), the track starts there. Otherwise it starts at `INDEX 01`.
- Cuts can only happen between FLAC frames, so a track may end with the beginning of the next one, usually less than 0.1 seconds of it. No audio gets lost: played in a row, the tracks contain exactly the same samples as the original file.
- The program skips files without a CUE sheet and shows a warning.

## License

[MIT](LICENSE.txt)
