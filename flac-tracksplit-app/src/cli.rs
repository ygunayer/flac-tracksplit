//! The command line program.

use std::path::PathBuf;

use anyhow::{Context, ensure};
use bytesize::ByteSize;
use clap::{
    Parser,
    builder::{OsStringValueParser, TypedValueParser},
};
use flac_tracksplit::{OutputDir, split_one_file};
use rayon::prelude::*;
use tracing::{error, info_span, warn};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::prelude::*;

#[derive(Debug, Parser)]
#[command(name = "flac-tracksplit", author, version, about, long_about=None)]
#[command(after_help = "Run this without any arguments to open a window instead.")]
struct Args {
    /// Pathnames of .flac files to split into tracks. They need embedded CUE
    /// sheets, unless --input-cue-file is given.
    paths: Vec<PathBuf>,

    /// CUE sheet file (UTF-8) to use instead of the one embedded in the .flac file.
    /// Only a single .flac file can be split at a time with this option.
    #[arg(long)]
    input_cue_file: Option<PathBuf>,

    /// Output directory into which to sort resulting per-track FLAC files.
    /// Tracks will be named according to this template:
    ///
    /// OUTPUT_DIR/<Album Artist>/<Release year> - <Album name>/[<discno>-]<Trackno>.<Track title>.flac
    ///
    /// The directory can contain the placeholders {album_artist},
    /// {album_name} and {album_year}, e.g. "../{album_name} ({album_year})".
    /// Tracks are then put directly into the resulting directory:
    ///
    /// OUTPUT_DIR/[<discno>-]<Trackno>.<Track title>.flac
    ///
    /// Splitting fails if the album has no tags to fill in a placeholder.
    /// Use {{ and }} for literal braces.
    #[arg(
        long,
        default_value = "./",
        value_parser = OsStringValueParser::new().try_map(OutputDir::parse)
    )]
    output_dir: OutputDir,

    /// Number of 0-byte padding to add to the end of the metadata
    /// block. More padding allows larger additions to metadata
    /// without having to rewrite the whole file.
    #[arg(long, default_value = "2kB")]
    metadata_padding: ByteSize,
}

/// Split the files given as arguments.
pub fn run() -> anyhow::Result<()> {
    // Setup logging:
    let indicatif_layer = tracing_indicatif::IndicatifLayer::new();
    let filter = EnvFilter::builder()
        .with_default_directive(tracing_subscriber::filter::LevelFilter::INFO.into())
        .from_env_lossy();
    let writer = indicatif_layer.get_stderr_writer();
    let app_log_layer = tracing_subscriber::fmt::layer()
        .with_target(false)
        .compact()
        .with_writer(writer);
    tracing_subscriber::registry()
        .with(filter)
        .with(app_log_layer)
        .with(indicatif_layer)
        .init();

    let args = Args::parse();
    let cue_path = args.input_cue_file.as_deref();
    ensure!(
        cue_path.is_none() || args.paths.len() == 1,
        "--input-cue-file requires exactly one .flac file, but {} were given",
        args.paths.len()
    );
    let output_dir = &args.output_dir;
    let metadata_padding: u32 = args
        .metadata_padding
        .as_u64()
        .try_into()
        .context("--metadata-padding should fit into a 32-bit unsigned int")?;
    if let Err(err) = args
        .paths
        .into_par_iter()
        .panic_fuse()
        .try_for_each(|path| {
            let track_paths = split_one_file(&path, output_dir, metadata_padding, cue_path)
                .with_context(|| format!("splitting {:?}", path))?;
            if track_paths.is_empty() {
                info_span!("split_one_file", input_path = ?path, ?cue_path).in_scope(|| {
                    warn!(
                        action = "skipping",
                        remedy = "Pass the sheet with `--input-cue-file`, or use `metaflac --import-cuesheet-from` to embed it.",
                        "No embedded CUE sheet found."
                    )
                });
            }
            Ok(())
        })
    {
        error!(error = %err);
        Err(err)
    } else {
        Ok(())
    }
}
