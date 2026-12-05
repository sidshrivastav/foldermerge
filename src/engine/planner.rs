//! Matches incoming paths to destination metadata without modifying either tree.

use std::{
    fs, io, iter,
    path::{Path, PathBuf},
};

use crate::{
    error::PlanError,
    models::{Classification, EntryKind, PlanEntry},
};

use super::scanner::{incoming_entries, relative_path, validate_root};

/// Validates two existing roots and streams preview entries in incoming discovery order.
///
/// The base is probed by path and never enumerated. Entries are emitted parent first,
/// and the iterator holds no full-tree plan. Any subtree blocked by a destination type
/// conflict or lookup failure is pruned. Independent entries can still be read after
/// an error, but callers must treat an iterator that yielded errors as an incomplete
/// preview.
///
/// This function reads directory entries and metadata from trusted, quiescent trees.
/// It does not open file contents, write files, or defend against concurrent path
/// substitution. An observed candidate does not imply equal or different contents.
///
/// # Errors
///
/// Returns a root inspection or overlap error before traversal. During iteration,
/// each failed lookup or traversal is delivered as an error item.
pub fn plan_merge(
    base: &Path,
    incoming: &Path,
) -> Result<impl Iterator<Item = Result<PlanEntry, PlanError>> + use<>, PlanError> {
    let base = validate_root(base)?;
    let incoming = validate_root(incoming)?;
    if base.overlaps(&incoming) {
        return Err(PlanError::OverlappingRoots {
            base: base.path,
            incoming: incoming.path,
        });
    }
    let (base, incoming) = (base.path, incoming.path);

    let mut entries = incoming_entries(&incoming);
    let mut missing_ancestor: Option<PathBuf> = None;
    Ok(iter::from_fn(move || {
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
            EntryKind::Symlink | EntryKind::Special => Ok(Classification::Skipped(kind)),
            _ if below_missing => Ok(classify(kind, None)),
            _ => destination_kind(&base.join(relative))
                .map(|destination| classify(kind, destination)),
        };
        if kind == EntryKind::Directory {
            match &classification {
                Ok(Classification::MissingDirectory) if !below_missing => {
                    missing_ancestor = Some(relative.to_owned());
                }
                Ok(Classification::TypeConflict { .. }) | Err(_) => entries.skip_current_dir(),
                _ => {}
            }
        }

        Some(classification.map(|classification| PlanEntry {
            relative_path: relative.to_owned(),
            classification,
        }))
    }))
}

/// Reads destination metadata without following its final component.
///
/// Callers must have already checked every preceding component. Only an actual
/// not-found result is interpreted as an absent destination.
fn destination_kind(path: &Path) -> Result<Option<EntryKind>, PlanError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata.file_type().into())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(PlanError::Inspect {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Classifies an observed regular file or directory without touching the filesystem.
fn classify(incoming: EntryKind, destination: Option<EntryKind>) -> Classification {
    match (incoming, destination) {
        (EntryKind::File, None) => Classification::MissingFile,
        (EntryKind::Directory, None) => Classification::MissingDirectory,
        (EntryKind::File, Some(EntryKind::File)) => Classification::ExistingFileCandidate,
        (EntryKind::Directory, Some(EntryKind::Directory)) => Classification::MatchingDirectory,
        (EntryKind::Symlink | EntryKind::Special, _) => Classification::Skipped(incoming),
        (_, Some(destination)) => Classification::TypeConflict {
            incoming,
            destination,
        },
    }
}
