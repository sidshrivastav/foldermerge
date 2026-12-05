//! Matches incoming paths to destination entries and compares paired files without modifying either tree.

use std::{
    collections::VecDeque,
    fs::{self, Metadata},
    io, iter,
    path::{Path, PathBuf},
};

use crate::{
    constants::SEQUENTIAL_THREADS,
    error::PlanError,
    models::{Classification, EntryKind, PlanEntry},
};

use super::{
    comparator::Comparator,
    scanner::{Root, incoming_entries, relative_path, validate_root},
    worker_pool::WorkerPool,
};

/// Validates two existing roots and streams preview entries in incoming discovery order.
///
/// The base is probed by path and never enumerated. Entries are emitted parent first,
/// and the iterator holds no full-tree plan. Any subtree blocked by a destination type
/// conflict or lookup failure is pruned. Independent entries can still be read after
/// an error, but callers must treat an iterator that yielded errors as an incomplete
/// preview.
///
/// This function reads entries, metadata, and regular file contents from trusted,
/// quiescent trees. It performs no writes. Comparison detects observable changes
/// but cannot defend against concurrent path substitution or produce a snapshot.
///
/// # Errors
///
/// Returns a root inspection or overlap error before traversal. During iteration,
/// each failed lookup, traversal, or comparison is delivered as an error item.
pub fn plan_merge(
    base: &Path,
    incoming: &Path,
) -> Result<impl Iterator<Item = Result<PlanEntry, PlanError>> + use<>, PlanError> {
    plan_with_threads(base, incoming, SEQUENTIAL_THREADS)
}

/// Streams a read-only plan using the requested number of comparison workers.
///
/// Results retain incoming discovery order for every worker count. At one
/// worker the planner processes each entry directly without buffering a batch.
///
/// # Errors
///
/// Returns root or pool setup failures before traversal and yields per-entry
/// inspection and comparison failures during iteration.
pub fn plan_with_threads(
    base: &Path,
    incoming: &Path,
    threads: u16,
) -> Result<impl Iterator<Item = Result<PlanEntry, PlanError>> + use<>, PlanError> {
    let (base, incoming) = validated_roots(base, incoming)?;
    let workers = WorkerPool::new(threads)?;
    Ok(plan_validated(base.path, incoming.path, workers, false)
        .map(|result| result.map(|record| record.entry)))
}

/// Performs the shared root validation before planning or opening write anchors.
pub(super) fn validated_roots(base: &Path, incoming: &Path) -> Result<(Root, Root), PlanError> {
    let base = validate_root(base)?;
    let incoming = validate_root(incoming)?;
    if base.overlaps(&incoming) {
        return Err(PlanError::OverlappingRoots {
            base: base.path,
            incoming: incoming.path,
        });
    }
    Ok((base, incoming))
}

/// A plan record with private version evidence for a changed regular-file pair.
pub(super) struct PlannedEntry {
    /// The public path and classification used in reports.
    pub(super) entry: PlanEntry,
    /// The observed versions, available only for changed regular-file pairs.
    pub(super) conflict: Option<ConflictVersions>,
}

/// Versions observed by the strict comparator and used to bind a later approval.
pub(super) struct ConflictVersions {
    /// The source version actually compared.
    pub(super) incoming: Metadata,
    /// The destination version actually compared.
    pub(super) base: Metadata,
}

/// Streams the plan for already validated roots, coordinating all directory decisions.
///
/// Parallel batches contain consecutive ordinary files only. Directory decisions,
/// pruning, output, prompts, and writes all remain on the coordinator. A missing
/// file or changed pair in write mode can trigger a mutation or prompt. Discard
/// the remaining speculative outcomes in that batch and re-inspect them lazily.
pub(super) fn plan_validated(
    base: PathBuf,
    incoming: PathBuf,
    mut workers: WorkerPool,
    write_mode: bool,
) -> impl Iterator<Item = Result<PlannedEntry, PlanError>> {
    let mut entries = incoming_entries(&incoming);
    let mut missing_ancestor: Option<PathBuf> = None;
    let mut pending = VecDeque::new();
    let mut held = None;
    let mut recheck = false;
    let window_size = workers.window_size();
    iter::from_fn(move || {
        let inspect_file = |comparator: &mut Comparator, relative: &PathBuf| {
            classify_destination(
                comparator,
                EntryKind::File,
                &incoming.join(relative),
                &base.join(relative),
            )
        };
        loop {
            if let Some((relative, outcome)) = pending.pop_front() {
                let outcome = if recheck {
                    inspect_file(workers.inline(), &relative)
                } else {
                    outcome
                };
                if write_mode
                    && matches!(
                        &outcome,
                        Ok((Classification::MissingFile | Classification::ChangedFile, _))
                    )
                {
                    recheck = true;
                }
                return Some(planned(relative, outcome));
            }
            recheck = false;

            let entry = match held.take().or_else(|| entries.next())? {
                Ok(entry) => entry,
                Err(error) => return Some(Err(PlanError::Walk(error))),
            };
            let relative = match relative_path(&incoming, entry.path()) {
                Ok(relative) => relative,
                Err(error) => {
                    // A directory that cannot be safely mapped cannot supply safe children.
                    if entry.file_type().is_dir() {
                        entries.skip_current_dir();
                    }
                    return Some(Err(error));
                }
            };
            let kind = EntryKind::from(entry.file_type());
            // Walkdir emits a directory and its whole subtree before moving to a sibling.
            // Descendants of an absent parent are absent without another destination lookup.
            let below_missing = missing_ancestor
                .as_ref()
                .is_some_and(|parent| relative.starts_with(parent));
            if !below_missing {
                missing_ancestor = None;
            }

            if kind == EntryKind::File && !below_missing && window_size > 0 {
                let mut jobs = Vec::with_capacity(window_size);
                jobs.push(relative.to_owned());
                while jobs.len() < window_size {
                    let next = entries.next();
                    if let Some(Ok(file)) = &next
                        && file.file_type().is_file()
                        && let Ok(path) = relative_path(&incoming, file.path())
                    {
                        jobs.push(path.to_owned());
                    } else {
                        // A directory or error must reach the coordinator before any
                        // of its descendants are considered. Do not inspect beyond it.
                        held = next;
                        break;
                    }
                }
                pending = workers.run_window(jobs, inspect_file);
                continue;
            }

            let outcome = match kind {
                EntryKind::Symlink | EntryKind::Special => {
                    Ok((Classification::Skipped(kind), None))
                }
                _ if below_missing => Ok((classify_unpaired(kind, None), None)),
                _ => {
                    classify_destination(workers.inline(), kind, entry.path(), &base.join(relative))
                }
            };
            if kind == EntryKind::Directory {
                match &outcome {
                    Ok((Classification::MissingDirectory, _)) if !below_missing => {
                        missing_ancestor = Some(relative.to_owned());
                    }
                    Ok((Classification::TypeConflict { .. }, _)) | Err(_) => {
                        entries.skip_current_dir()
                    }
                    _ => {}
                }
            }
            return Some(planned(relative.to_owned(), outcome));
        }
    })
}

/// Binds an inspection outcome to its relative path for ordered delivery.
fn planned(
    relative_path: PathBuf,
    outcome: Result<(Classification, Option<ConflictVersions>), PlanError>,
) -> Result<PlannedEntry, PlanError> {
    outcome.map(|(classification, conflict)| PlannedEntry {
        entry: PlanEntry {
            relative_path,
            classification,
        },
        conflict,
    })
}

/// Reads destination metadata without following its final component.
///
/// Callers must have already checked every preceding component. Only an actual
/// not-found result is interpreted as an absent destination.
fn destination_metadata(path: &Path) -> Result<Option<Metadata>, PlanError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(PlanError::Inspect {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Inspects the destination and compares contents only for a pair of regular files.
fn classify_destination(
    comparator: &mut Comparator,
    kind: EntryKind,
    incoming: &Path,
    destination: &Path,
) -> Result<(Classification, Option<ConflictVersions>), PlanError> {
    let observed = destination_metadata(destination)?;
    if let Some(base) = observed.as_ref()
        && kind == EntryKind::File
        && base.is_file()
    {
        let (identical, incoming) = comparator.identical(incoming, destination, base)?;
        return if identical {
            Ok((Classification::IdenticalFile, None))
        } else {
            Ok((
                Classification::ChangedFile,
                Some(ConflictVersions {
                    incoming,
                    base: base.clone(),
                }),
            ))
        };
    }
    Ok((
        classify_unpaired(kind, observed.map(|metadata| metadata.file_type().into())),
        None,
    ))
}

/// Classifies entry types after regular file pairs have been handled separately.
fn classify_unpaired(incoming: EntryKind, destination: Option<EntryKind>) -> Classification {
    match (incoming, destination) {
        (EntryKind::File, None) => Classification::MissingFile,
        (EntryKind::Directory, None) => Classification::MissingDirectory,
        (EntryKind::Directory, Some(EntryKind::Directory)) => Classification::MatchingDirectory,
        (EntryKind::Symlink | EntryKind::Special, _) => Classification::Skipped(incoming),
        (_, Some(destination)) => Classification::TypeConflict {
            incoming,
            destination,
        },
    }
}
