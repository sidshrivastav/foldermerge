//! Matches incoming paths to destination entries and compares paired files without modifying either tree.

use std::{
    fs::{self, Metadata},
    io, iter,
    path::{Path, PathBuf},
};

use crate::{
    error::PlanError,
    models::{Classification, EntryKind, PlanEntry},
};

use super::{
    comparator::Comparator,
    scanner::{Root, incoming_entries, relative_path, validate_root},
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
    let (base, incoming) = validated_roots(base, incoming)?;
    Ok(plan_validated(base.path, incoming.path).map(|result| result.map(|record| record.entry)))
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

/// Streams the plan for already validated absolute root paths.
pub(super) fn plan_validated(
    base: PathBuf,
    incoming: PathBuf,
) -> impl Iterator<Item = Result<PlannedEntry, PlanError>> {
    let mut entries = incoming_entries(&incoming);
    let mut comparator = Comparator::default();
    let mut missing_ancestor: Option<PathBuf> = None;
    iter::from_fn(move || {
        let entry = match entries.next()? {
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

        let classification = match kind {
            EntryKind::Symlink | EntryKind::Special => Ok((Classification::Skipped(kind), None)),
            _ if below_missing => Ok((classify_unpaired(kind, None), None)),
            _ => classify_destination(&mut comparator, kind, entry.path(), &base.join(relative)),
        };
        if kind == EntryKind::Directory {
            match &classification {
                Ok((Classification::MissingDirectory, _)) if !below_missing => {
                    missing_ancestor = Some(relative.to_owned());
                }
                Ok((Classification::TypeConflict { .. }, _)) | Err(_) => entries.skip_current_dir(),
                _ => {}
            }
        }

        Some(
            classification.map(|(classification, conflict)| PlannedEntry {
                entry: PlanEntry {
                    relative_path: relative.to_owned(),
                    classification,
                },
                conflict,
            }),
        )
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
