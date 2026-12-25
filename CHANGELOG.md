# Changes for `flac-tracksplit`

<!-- next-header -->

## [Unreleased] - ReleaseDate

## [[0.4.1](https://github.com/ygunayer/flac-tracksplit/releases/tag/v0.4.1)] - 2026-12-25

* Tags are now always written in the same order as in the original file, so
  splitting a file again results in identical files.
* If a tag appears several times, such as `GENRE`, the tracks now contain all
  of its values instead of only the last one. A track's own tags, such as
  `ARTIST[3]`, always replace those of the whole album.

## [[0.4.0](https://github.com/ygunayer/flac-tracksplit/releases/tag/v0.4.0)] - 2026-12-25

* Added a desktop app. Running `flac-tracksplit` without any arguments now
  opens a window, and with arguments it's still a command line program.
  Its cog button has settings for the appearance, spacing and text size.
* Added a web page that does the same in a browser, without uploading
  anything. It saves a ZIP file, or to a folder in browsers that allow it.
* Debug builds now load the library dynamically. Release builds are still a
  single file.
* Apostrophes in tags are no longer replaced by `_` in the names of
  directories and files.
* There are now two kinds of Linux downloads. The new `linux-gnu` ones
  contain the desktop app, and need glibc 2.28 or newer (e.g. Ubuntu 20.04,
  Debian 10 or RHEL 8). The `linux-musl` ones still work on any system, but
  only have a command line.
* The library can now split FLAC data that isn't in a file, and list the
  tracks without writing them, using the new `Disc` type. It can also decode
  CUE sheets that don't use Unicode. `Disc` replaces
  `Track::write_to_file`. `Track`'s pictures are now in an `Arc`.
* The program now has its own project, `flac-tracksplit-app`, separate from
  the library. To build it from source, use `cargo install` with the name of
  the project, as described in the README.

## [[0.3.0](https://github.com/ygunayer/flac-tracksplit/releases/tag/v0.3.0)] - 2026-12-25

* Updated all dependencies, including Symphonia to 0.6. In the library,
  tags and pictures now use Symphonia 0.6's types, and `Track::from_tags`
  takes this crate's own `Cue` type.

## [[0.2.0](https://github.com/ygunayer/flac-tracksplit/releases/tag/v0.2.0)] - 2026-12-25

* Added `--input-cue-file` to split a FLAC file using an external CUE
  sheet file. `split_one_file` takes a new `cue_path` argument for this.
* `--output-dir` can now contain the placeholders `{album_artist}`,
  `{album_name}` and `{album_year}`. Literal braces in it must now be
  doubled. In the library, `split_one_file` takes an `OutputDir`, and
  `Track::write_to_file` takes the path of the file to write.
* Binaries for Linux, macOS and Windows are now available from GitHub
  releases.

## [[0.1.0](https://docs.rs/flac-tracksplit/0.1.0/flac-tracksplit/)] - 2023-05-17

The initial release of flac-tracksplit! This version is able to
accurately and quickly split up a CUE+FLAC file into the contained
tracks.
