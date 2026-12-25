//! Splits whole-disc FLAC files into tracks. This is both a desktop app and a
//! command line program, depending on whether there are any arguments.

mod cli;
mod window;

fn main() -> anyhow::Result<()> {
    if std::env::args_os().len() > 1 {
        cli::run()
    } else {
        window::run()
    }
}
