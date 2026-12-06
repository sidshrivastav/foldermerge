//! Parses native paths and prompts for changes and reports merge results.

use std::{
    io::{self, IsTerminal, Write},
    path::PathBuf,
    process::ExitCode,
};

use clap::Parser;
use foldermerge::{
    conflict::resolve,
    constants::{MAX_WORKER_THREADS, SEQUENTIAL_THREADS},
    engine::{merge_with_threads, plan_with_threads},
    error::PlanError,
    models::PlanEntry,
    report::{ReportMode, RunStatus, write_report},
};

/// The folder paths and operation selected on the command line.
#[derive(Parser)]
#[command(
    version,
    about = "Add missing entries and ask before replacing changed regular files.",
    after_help = "Both folder arguments must be existing, separate directories. For changed files, Y approves one replacement, Enter or N preserves it, and Q stops the merge. Without a terminal, changed files are skipped."
)]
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

    /// Number of comparison workers.
    #[arg(long, default_value_t = SEQUENTIAL_THREADS,
        value_parser = clap::value_parser!(u16).range(i64::from(SEQUENTIAL_THREADS)..=i64::from(MAX_WORKER_THREADS)))]
    threads: u16,
}

/// Parses process arguments and dispatches the selected operation.
///
/// Clap handles help, version, and argument errors.
pub(crate) fn run() -> ExitCode {
    let arguments = Arguments::parse();
    if arguments.dry_run {
        return print_records(
            ReportMode::DryRun,
            plan_with_threads(&arguments.base, &arguments.new, arguments.threads),
        );
    }
    let input = io::stdin();
    let mut prompts = io::stderr();
    let terminal = input.is_terminal() && prompts.is_terminal();
    let results = merge_with_threads(
        &arguments.base,
        &arguments.new,
        arguments.threads,
        |conflict| resolve(conflict, terminal, &mut input.lock(), &mut prompts),
    );
    print_records(ReportMode::Merge, results)
}

/// Reports the run and maps operational outcomes to the CLI process status.
fn print_records(
    mode: ReportMode,
    results: Result<impl Iterator<Item = Result<PlanEntry, PlanError>>, PlanError>,
) -> ExitCode {
    // Stream handles lock per write, so iteration can prompt without holding output locks.
    let mut diagnostics = io::stderr();
    let mut output = io::stdout();
    match write_report(mode, results, &mut output, &mut diagnostics) {
        Ok(RunStatus::Complete) => ExitCode::SUCCESS,
        Ok(RunStatus::Failed | RunStatus::Cancelled) => ExitCode::FAILURE,
        Err(error) => {
            let _ = writeln!(diagnostics, "ERROR: cannot write report: {error}");
            ExitCode::FAILURE
        }
    }
}
