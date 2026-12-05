//! Parses native paths and prompts for changes and reports merge results.

use std::{
    io::{self, IsTerminal, Write},
    path::PathBuf,
    process::ExitCode,
};

use clap::Parser;
use foldermerge::{
    conflict::resolve,
    engine::{merge_with_conflicts, plan_merge},
    error::PlanError,
    models::PlanEntry,
    report::{ReportMode, RunStatus, write_report},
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
        return print_records(
            ReportMode::DryRun,
            plan_merge(&arguments.base, &arguments.new),
        );
    }
    let input = io::stdin();
    let prompts = io::stderr();
    let terminal = input.is_terminal() && prompts.is_terminal();
    let results = merge_with_conflicts(&arguments.base, &arguments.new, |conflict| {
        resolve(conflict, terminal, &mut input.lock(), &mut prompts.lock())
    });
    print_records(ReportMode::Merge, results)
}

/// Reports the run and maps operational outcomes to the CLI process status.
fn print_records(
    mode: ReportMode,
    results: Result<impl Iterator<Item = Result<PlanEntry, PlanError>>, PlanError>,
) -> ExitCode {
    // Do not hold the diagnostics lock across iterator steps, which can prompt.
    let mut diagnostics = io::stderr();
    let mut output = io::stdout().lock();
    match write_report(mode, results, &mut output, &mut diagnostics) {
        Ok(RunStatus::Complete) => ExitCode::SUCCESS,
        Ok(RunStatus::Failed | RunStatus::Cancelled) => ExitCode::FAILURE,
        Err(error) => {
            let _ = writeln!(diagnostics, "ERROR: cannot write report: {error}");
            ExitCode::FAILURE
        }
    }
}
