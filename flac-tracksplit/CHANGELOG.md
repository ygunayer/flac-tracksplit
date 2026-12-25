# Changes for `flac-tracksplit`

<!-- next-header -->

## [Unreleased] - ReleaseDate

* Added `--input-cue-file` to split a FLAC file using an external CUE
  sheet file. `split_one_file` takes a new `cue_path` argument for this.
* `--output-dir` can now contain the placeholders `{album_artist}`,
  `{album_name}` and `{album_year}`. Literal braces in it must now be
  doubled. In the library, `split_one_file` takes an `OutputDir`, and
  `Track::write_to_file` takes the path of the file to write.

## [[0.1.0](https://docs.rs/flac-tracksplit/0.1.0/flac-tracksplit/)] - 2023-05-17

The initial release of flac-tracksplit! This version is able to
accurately and quickly split up a CUE+FLAC file into the contained
tracks.
