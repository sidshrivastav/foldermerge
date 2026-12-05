//! Streams per-entry outcomes and counts them without retaining a full plan.

use std::io::{self, Write};

use crate::{
    error::PlanError,
    models::{Classification, PlanEntry},
};

/// The operation being reported, controlling the heading and relevant counters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReportMode {
    /// Read-only plan with prospective additions and decisions still pending.
    DryRun,
    /// Execution with completed changes and explicit or unattended decisions.
    Merge,
}

/// The outcome after all available records are reported.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunStatus {
    /// All available work was processed, including any declines or safe skips.
    Complete,
    /// Setup, traversal, or execution failed at least once.
    Failed,
    /// A prompt stop or failure ended the merge before all work was processed.
    Cancelled,
}

/// Counts outputs from a single traversal, using disjoint entry categories.
#[derive(Default)]
struct Counts {
    /// Classification records emitted, excluding errors and cancellation.
    reported: u64,
    /// Missing regular files seen during dry-run.
    planned_files: u64,
    /// Missing directories seen during dry-run.
    planned_directories: u64,
    /// Regular files published under previously unoccupied names.
    added_files: u64,
    /// Directories created under previously unoccupied names.
    added_directories: u64,
    /// Approved regular-file replacements published successfully.
    replaced: u64,
    /// Byte-identical regular pairs skipped.
    identical: u64,
    /// Changed regular pairs that would require approval after a dry-run.
    pending: u64,
    /// Changed regular pairs explicitly declined during execution.
    declined: u64,
    /// Changed regular pairs skipped for lack of a terminal.
    unattended: u64,
    /// Incoming entries blocked by an incompatible destination type.
    type_conflicts: u64,
    /// Source links and special entries deliberately skipped.
    unsupported: u64,
    /// Same-path directories encountered in both trees.
    matching_directories: u64,
    /// Reported setup, traversal, copy, publication, and prompt I/O failures.
    errors: u64,
}

impl Counts {
    /// Records one successful classification without counting it as an error.
    fn record(&mut self, classification: Classification) {
        use Classification::*;
        self.reported += 1;
        let counter = match classification {
            MissingFile => &mut self.planned_files,
            MissingDirectory => &mut self.planned_directories,
            AddedFile => &mut self.added_files,
            AddedDirectory => &mut self.added_directories,
            ReplacedFile => &mut self.replaced,
            IdenticalFile => &mut self.identical,
            ChangedFile => &mut self.pending,
            RejectedReplacement => &mut self.declined,
            UnattendedConflict => &mut self.unattended,
            TypeConflict { .. } => &mut self.type_conflicts,
            Skipped(_) => &mut self.unsupported,
            MatchingDirectory => &mut self.matching_directories,
        };
        *counter += 1;
    }

    /// Writes the outcome and the counters meaningful for the selected mode.
    fn write_summary(
        &self,
        mode: ReportMode,
        status: RunStatus,
        output: &mut impl Write,
    ) -> io::Result<()> {
        let heading = match (mode, status) {
            (ReportMode::DryRun, RunStatus::Complete) => "Dry run complete. No changes were made.",
            (ReportMode::DryRun, RunStatus::Failed | RunStatus::Cancelled) => {
                "Dry run incomplete. No changes were made."
            }
            (ReportMode::Merge, RunStatus::Complete) => "Merge complete.",
            (ReportMode::Merge, RunStatus::Failed) => {
                "Merge incomplete. Completed changes remain in place."
            }
            (ReportMode::Merge, RunStatus::Cancelled) => {
                "Merge cancelled. Completed changes remain in place."
            }
        };
        writeln!(output, "{heading}\nSummary")?;
        writeln!(output, "  Entries reported: {}", self.reported)?;
        match mode {
            ReportMode::DryRun => {
                writeln!(output, "  Planned file additions: {}", self.planned_files)?;
                writeln!(
                    output,
                    "  Planned directory additions: {}",
                    self.planned_directories
                )?;
                writeln!(
                    output,
                    "  Changed files awaiting approval: {}",
                    self.pending
                )?;
            }
            ReportMode::Merge => {
                writeln!(output, "  Files added: {}", self.added_files)?;
                writeln!(output, "  Directories added: {}", self.added_directories)?;
                writeln!(output, "  Files replaced: {}", self.replaced)?;
                writeln!(
                    output,
                    "  Changed conflicts skipped: {} (declined: {}, no terminal: {})",
                    self.declined + self.unattended,
                    self.declined,
                    self.unattended
                )?;
            }
        }
        writeln!(output, "  Identical files skipped: {}", self.identical)?;
        writeln!(output, "  Type conflicts skipped: {}", self.type_conflicts)?;
        writeln!(
            output,
            "  Unsupported entries skipped: {}",
            self.unsupported
        )?;
        writeln!(
            output,
            "  Matching directories: {}",
            self.matching_directories
        )?;
        writeln!(output, "  Errors: {}", self.errors)
    }
}

/// Writes outcomes, diagnostics, and a summary for the supplied operation.
///
/// Pass dry-run records with `DryRun` and execution records with `Merge`.
/// The iterator is advanced only as needed and can perform work when advanced.
/// Cancelled entries stop consumption. A prompt I/O cancellation also counts as
/// one error. Setup failures produce a summary with zero entries and one error.
///
/// # Errors
///
/// On stream I/O failure, returns the error and stops consuming the iterator.
/// Any completed actions remain in place even if a result could not be printed.
pub fn write_report(
    mode: ReportMode,
    records: Result<impl Iterator<Item = Result<PlanEntry, PlanError>>, PlanError>,
    output: &mut impl Write,
    diagnostics: &mut impl Write,
) -> io::Result<RunStatus> {
    let mut counts = Counts::default();
    let mut cancelled = false;
    match records {
        Err(error) => {
            writeln!(diagnostics, "ERROR: {error}")?;
            counts.errors += 1;
        }
        Ok(entries) => {
            for entry in entries {
                match entry {
                    Ok(entry) => {
                        writeln!(
                            output,
                            "{}: {:?}",
                            entry.classification, entry.relative_path
                        )?;
                        counts.record(entry.classification);
                    }
                    Err(error @ PlanError::Cancelled { .. }) => {
                        writeln!(diagnostics, "CANCELLED: {error}")?;
                        if matches!(
                            error,
                            PlanError::Cancelled {
                                source: Some(_),
                                ..
                            }
                        ) {
                            counts.errors += 1;
                        }
                        cancelled = true;
                        break;
                    }
                    Err(error) => {
                        writeln!(diagnostics, "ERROR: {error}")?;
                        counts.errors += 1;
                    }
                }
            }
        }
    }

    let status = if cancelled {
        RunStatus::Cancelled
    } else if counts.errors > 0 {
        RunStatus::Failed
    } else {
        RunStatus::Complete
    };
    counts.write_summary(mode, status, output)?;
    output.flush()?;
    diagnostics.flush()?;
    Ok(status)
}
