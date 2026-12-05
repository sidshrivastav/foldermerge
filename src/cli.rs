//! Parses native folder paths and prints the read-only merge preview.

use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::Parser;
use foldermerge::engine::plan_merge;

/// The folder paths and operation selected on the command line.
#[derive(Parser)]
#[command(version, about = "Merge an incoming folder into a base folder.")]
struct Arguments {
    /// Base folder that would receive incoming entries.
    #[arg(value_name = "BASE")]
    base: PathBuf,

    /// Incoming folder whose entries would be merged into the base.
    #[arg(value_name = "NEW")]
    new: PathBuf,

    /// Preview changes without writing files.
    #[arg(long)]
    dry_run: bool,
}

/// Parses process arguments and dispatches the selected operation.
///
/// Clap handles help, version, and argument errors. Only dry runs inspect paths.
pub(crate) fn run() -> ExitCode {
    let arguments = Arguments::parse();
    if arguments.dry_run {
        return print_preview(&arguments.base, &arguments.new);
    }
    eprintln!("Merging is not implemented yet. No changes were made.");
    ExitCode::FAILURE
}

/// Streams the plan to standard output and diagnostics to standard error.
///
/// Returns failure for invalid roots, an incomplete scan, or a failed write to
/// standard output. Ordinary skips and conflicts are valid preview records.
fn print_preview(base: &Path, incoming: &Path) -> ExitCode {
    let entries = match plan_merge(base, incoming) {
        Ok(entries) => entries,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut complete = true;
    let mut output = io::stdout().lock();
    for entry in entries {
        match entry {
            Ok(entry) => {
                if let Err(error) = writeln!(
                    output,
                    "{}: {:?}",
                    entry.classification, entry.relative_path
                ) {
                    eprintln!("error: cannot write preview: {error}");
                    return ExitCode::FAILURE;
                }
            }
            Err(error) => {
                eprintln!("error: {error}");
                complete = false;
            }
        }
    }
    let summary = if complete {
        "Dry run complete. No changes were made."
    } else {
        "Dry run incomplete. No changes were made."
    };
    if let Err(error) = writeln!(output, "{summary}").and_then(|()| output.flush()) {
        eprintln!("error: cannot write preview: {error}");
        return ExitCode::FAILURE;
    }
    if complete {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
