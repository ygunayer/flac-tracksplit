# `flac-tracksplit` - a tool for splitting whole-disc FLAC files with CUE sheets up into multiple tracks (unofficial fork)

> **This is an unofficial fork** of [flac-tracksplit](https://github.com/boinkor-net/flac-tracksplit) by Andreas Fuchs, who designed and wrote the tool. If you only need to split files with embedded CUE sheets, please use the original.
>
> This fork adds external CUE sheets, output directory patterns and prebuilt binaries. These changes were written with AI assistance and haven't been reviewed or endorsed by the original author. Please [report problems with this fork here](https://github.com/ygunayer/flac-tracksplit/issues), not to the original project.

[![CI](https://github.com/ygunayer/flac-tracksplit/actions/workflows/ci.yml/badge.svg)](https://github.com/ygunayer/flac-tracksplit/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/ygunayer/flac-tracksplit)](https://github.com/ygunayer/flac-tracksplit/releases/latest)

## Background

*This section and "Future Work" are from the original README, in the words of its author, Andreas Fuchs.*

Say you were impressed by the conceptual purity of representing a *whole CD* as a single losslessly-compressed FLAC file, for archival purposes, say 11 years ago. You sunk a ton of time into ripping these CDs, dedicated a ton of storage space to them and also ensured that all the CDs you have are accurately represented as MusicBrainz releases and have perfect metadata, and all that.

And further say that now you want to ... actually use these files for things, whereupon you discover that next to nothing supports the CUE+FLAC format anymore, and the only way to really get anything useful out of the hundreds of gigabytes of data you now have is to re-encode and re-tag and re-sort them. So, what do you do?

You could turn to tools like [unflac](https://sr.ht/~ft/unflac/) or [trackfs](https://github.com/andresch/trackfs), but you'll find that they lose bits of metadata that might be present on your existing archival copies, and that they go and decode the FLAC file only to re-encode it again - what a waste of CPU time! (And in the case of trackfs, what a waste of wallclock time too - re-encoding is far too slow to stream the tracks with [navidrome](https://www.navidrome.org/), say).

So maybe this tool can help.

`flac-tracksplit` does frame-accurate FLAC splitting along track boundaries, with a focus on *not doing unnecessary work*, and especially not re-encoding all that valuable data. It commits various crimes to get a split-out set of tracks from your archival copies, but those tracks do contain all the per-track (and whole-album) tags you have set on them, as well as decode correctly (with seeking), and they all start and end on the correct time stamps (caveat, they end on the `FRAME` boundary, which may include a few samples from the next track; this is not more than a few milliseconds in typical use though).

## Installation

Download the latest version of this fork for your system:

| System | Download |
| --- | --- |
| Windows (x86-64) | [flac-tracksplit-x86_64-pc-windows-msvc.zip](https://github.com/ygunayer/flac-tracksplit/releases/latest/download/flac-tracksplit-x86_64-pc-windows-msvc.zip) |
| Linux (x86-64) | [flac-tracksplit-x86_64-unknown-linux-musl.tar.gz](https://github.com/ygunayer/flac-tracksplit/releases/latest/download/flac-tracksplit-x86_64-unknown-linux-musl.tar.gz) |
| Linux (ARM64) | [flac-tracksplit-aarch64-unknown-linux-musl.tar.gz](https://github.com/ygunayer/flac-tracksplit/releases/latest/download/flac-tracksplit-aarch64-unknown-linux-musl.tar.gz) |
| macOS (Apple silicon) | [flac-tracksplit-aarch64-apple-darwin.tar.gz](https://github.com/ygunayer/flac-tracksplit/releases/latest/download/flac-tracksplit-aarch64-apple-darwin.tar.gz) |
| macOS (Intel) | [flac-tracksplit-x86_64-apple-darwin.tar.gz](https://github.com/ygunayer/flac-tracksplit/releases/latest/download/flac-tracksplit-x86_64-apple-darwin.tar.gz) |

Unpack the archive and run `flac-tracksplit` from a terminal. The binaries aren't signed, so Windows and macOS may warn about them; on macOS, `xattr -d com.apple.quarantine flac-tracksplit` allows it to run. Checksums are in `SHA256SUMS` on the [releases page](https://github.com/ygunayer/flac-tracksplit/releases).

Or build it from source with [Rust](https://rustup.rs/): `cargo install --git https://github.com/ygunayer/flac-tracksplit`. The `flac-tracksplit` crate on crates.io is the original version, without this fork's changes.

## Usage

To use it, run `flac-tracksplit --output-dir /output/files/will/go/here /path/to/your/archival/copies/*.flac`

Tracks are sorted into `<Album Artist>/<Release year> - <Album name>/` below the output directory. To choose the album's directory yourself, use the placeholders `{album_artist}`, `{album_name}` and `{album_year}`:

`flac-tracksplit --output-dir "../{album_name} ({album_year})" /path/to/your/archival/copies/*.flac`

The tracks then go directly into that directory. If an album doesn't have the tags to fill in a placeholder, splitting it fails. Put the pattern in quotes; nothing in it needs escaping in common shells on Linux, macOS or Windows. For literal braces in a directory name, write `{{` and `}}`.

If the CUE sheet isn't embedded in the FLAC file, pass it with `--input-cue-file` (this works on one FLAC file at a time):

`flac-tracksplit --output-dir /output/files/will/go/here --input-cue-file album.cue album.flac`

The CUE file must be UTF-8 encoded and describe a single audio file. Its titles, performers, ISRCs and `REM` `DATE`/`GENRE`/`DISCNUMBER`/`TOTALDISCS` entries fill in tags that the FLAC file doesn't have. As with embedded sheets, a track that has a pregap (`INDEX 00`) starts at the pregap.

The splitting process is multi-threaded (one archival file being processed per physical core in your machine) and should take no more than about a second per album.

## Future Work

This tool is fast enough to make a FUSE filesystem viable! Maybe somebody wants to contribute one of those, that would be hilarious. (But then, I am using this tool to split my cue+flac files out into per-track copies and will start treating those as the canonical data set; too few things out there support cue+flac to make these archival copies worth it.)
