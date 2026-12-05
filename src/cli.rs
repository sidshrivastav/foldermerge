//! Parses native folder paths and reports the current limits of the CLI.

use std::{path::PathBuf, process::ExitCode};

use clap::Parser;

/// The command-line arguments accepted before folder scanning is available.
#[derive(Parser)]
#[command(version, about = "Merge an incoming folder into a base folder.")]
struct Arguments {
    /// Base folder that would receive incoming entries.
    #[arg(value_name = "BASE")]
    base: PathBuf,

    /// Incoming folder whose entries would be merged into the base.
    #[arg(value_name = "NEW")]
    new: PathBuf,

    /// Preview changes without writing files (preview is not implemented yet).
    #[arg(long)]
    dry_run: bool,
}

/// Parses process arguments and reports unavailable operations on standard error.
///
/// Clap handles help, version, and argument errors. A valid request returns failure
/// because neither merging nor previewing is available. The paths are never opened
/// or validated by this milestone.
pub(crate) fn run() -> ExitCode {
    let arguments = Arguments::parse();
    if arguments.dry_run {
        eprintln!("Dry-run preview is not implemented yet. No changes were made.");
    } else {
        eprintln!("Merging is not implemented yet. No changes were made.");
    }
    ExitCode::FAILURE
}
