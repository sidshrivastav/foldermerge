//! Parses native paths and reports previews or executed additions.

use std::{
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

use clap::Parser;
use foldermerge::{
    engine::{merge_additions, plan_merge},
    error::PlanError,
    models::PlanEntry,
};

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
/// Clap handles help, version, and argument errors.
pub(crate) fn run() -> ExitCode {
    let arguments = Arguments::parse();
    if arguments.dry_run {
        return print_records(plan_merge(&arguments.base, &arguments.new), true);
    }
    print_records(merge_additions(&arguments.base, &arguments.new), false)
}

/// Streams dry-run or execution records to stdout and diagnostics to stderr.
///
/// Returns failure for setup, scan, execution, or output errors. Stops advancing
/// the iterator if output fails, so no further additions are attempted.
fn print_records(
    results: Result<impl Iterator<Item = Result<PlanEntry, PlanError>>, PlanError>,
    dry_run: bool,
) -> ExitCode {
    let entries = match results {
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
                    eprintln!("error: cannot write report: {error}");
                    return ExitCode::FAILURE;
                }
            }
            Err(error) => {
                eprintln!("error: {error}");
                complete = false;
            }
        }
    }
    let summary = match (dry_run, complete) {
        (true, true) => "Dry run complete. No changes were made.",
        (true, false) => "Dry run incomplete. No changes were made.",
        (false, true) => "Additions complete. Existing entries were preserved.",
        (false, false) => "Additions incomplete. Completed additions remain in place.",
    };
    if let Err(error) = writeln!(output, "{summary}").and_then(|()| output.flush()) {
        eprintln!("error: cannot write report: {error}");
        return ExitCode::FAILURE;
    }
    if complete {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
