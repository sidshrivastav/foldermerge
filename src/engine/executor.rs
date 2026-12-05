//! Executes missing-entry additions from the streaming, parent-first plan.

use std::{io, path::Path};

use crate::{error::PlanError, models::PlanEntry};

#[cfg(target_os = "linux")]
use std::{fs::File, path::PathBuf};

#[cfg(target_os = "linux")]
use crate::{
    filesystem::{
        DirectoryTree,
        atomic::{StagedFile, add_directory, open_proc_fds},
        copy::CopySource,
        parent_and_name,
    },
    models::Classification,
};

#[cfg(target_os = "linux")]
use super::{
    planner::{plan_validated, validated_roots},
    scanner::Root,
};

/// Reports a failed addition or failed setup check with its original cause.
fn operation_error(operation: &'static str, path: &Path, source: io::Error) -> PlanError {
    PlanError::Execute {
        operation,
        path: path.to_owned(),
        source,
    }
}

/// Validates and pins both roots, then streams the results of additions.
///
/// Advancing the iterator can create entries in the base. Existing files, type
/// conflicts, and unsupported entries are preserved. Independent additions may
/// follow an error, and completed additions are left in place on failure.
///
/// # Errors
///
/// Root, mount, and procfs setup errors prevent execution from starting. Failed
/// plan records and per-entry I/O or safety failures are yielded as error items.
#[cfg(target_os = "linux")]
pub fn merge_additions(
    base: &Path,
    incoming: &Path,
) -> Result<impl Iterator<Item = Result<PlanEntry, PlanError>> + use<>, PlanError> {
    let (base, incoming) = validated_roots(base, incoming)?;
    let base = anchor(base)?;
    let incoming = anchor(incoming)?;
    if base.identity.0 == incoming.identity.0 && base.mount != incoming.mount {
        return Err(operation_error(
            "check root overlap for",
            &incoming.path,
            io::Error::other("roots on different mounts of the same device may overlap"),
        ));
    }
    let proc_fds = open_proc_fds().map_err(|source| {
        operation_error(
            "verify procfs descriptors at",
            Path::new("/proc/self/fd"),
            source,
        )
    })?;
    let plan = plan_validated(base.path.clone(), incoming.path.clone());
    let executor = Executor {
        base,
        incoming,
        proc_fds,
    };
    let mut blocked: Option<PathBuf> = None;

    Ok(plan.filter_map(move |record| {
        let mut entry = match record {
            Ok(entry) => entry,
            Err(error) => return Some(Err(error)),
        };
        if blocked
            .as_ref()
            .is_some_and(|branch| entry.relative_path.starts_with(branch))
        {
            return None;
        }
        blocked = None;
        let is_directory = match entry.classification {
            Classification::MissingDirectory => true,
            Classification::MissingFile => false,
            _ => return Some(Ok(entry)),
        };
        match executor.add(&entry.relative_path, is_directory) {
            Ok(()) => {
                entry.classification = if is_directory {
                    Classification::AddedDirectory
                } else {
                    Classification::AddedFile
                };
                Some(Ok(entry))
            }
            Err(error) => {
                // In particular, a newly occupied directory name does not authorize
                // adopting the competing directory for this run's child additions.
                if is_directory {
                    blocked = Some(entry.relative_path);
                }
                Some(Err(error))
            }
        }
    }))
}

/// Refuses write mode on platforms without the checked Linux execution primitives.
///
/// # Errors
///
/// Always returns an unsupported-platform error and makes no changes.
#[cfg(not(target_os = "linux"))]
pub fn merge_additions(
    base: &Path,
    _incoming: &Path,
) -> Result<std::iter::Empty<Result<PlanEntry, PlanError>>, PlanError> {
    Err(operation_error(
        "enable additions for",
        base,
        io::Error::new(io::ErrorKind::Unsupported, "additions require Linux"),
    ))
}

/// Opens a validated root and rejects a change between validation and anchoring.
#[cfg(target_os = "linux")]
fn anchor(root: Root) -> Result<DirectoryTree, PlanError> {
    let expected = root.identity();
    let tree = DirectoryTree::open(root.path.clone()).map_err(|source| {
        operation_error("open a trusted directory path to", &root.path, source)
    })?;
    if tree.identity != expected {
        return Err(operation_error(
            "pin root",
            &tree.path,
            io::Error::other("root changed after validation"),
        ));
    }
    Ok(tree)
}

/// The checked source, base, and procfs handles used to execute the plan.
#[cfg(target_os = "linux")]
struct Executor {
    /// The only tree to which additions may be published.
    base: DirectoryTree,
    /// The tree from which regular source data is read.
    incoming: DirectoryTree,
    /// The procfs directory used to reopen pinned files and name staging inodes.
    proc_fds: File,
}

#[cfg(target_os = "linux")]
impl Executor {
    /// Creates one missing directory or copies and publishes one missing file.
    ///
    /// Every mutation is relative to a verified parent. Final names are created
    /// exclusively even if they have become occupied since the plan read them.
    fn add(&self, relative: &Path, directory: bool) -> Result<(), PlanError> {
        let destination = self.base.path.join(relative);
        let source_path = self.incoming.path.join(relative);
        let (parent_path, name) = parent_and_name(relative)
            .map_err(|error| operation_error("resolve", &destination, error))?;

        self.base
            .verify()
            .map_err(|error| operation_error("recheck base root", &self.base.path, error))?;
        self.incoming.verify().map_err(|error| {
            operation_error("recheck incoming root", &self.incoming.path, error)
        })?;
        let parent = self.base.directory(parent_path).map_err(|error| {
            operation_error("open safe destination parent for", &destination, error)
        })?;
        if directory {
            self.incoming.directory(relative).map_err(|error| {
                operation_error("open safe source directory", &source_path, error)
            })?;
            self.base
                .verify_parent(parent_path, &parent)
                .map_err(|error| {
                    operation_error("recheck destination parent for", &destination, error)
                })?;
            return add_directory(&parent, name).map_err(|error| {
                operation_error("add directory without clobbering", &destination, error)
            });
        }

        let mut source = CopySource::open(&self.incoming, relative, &self.proc_fds)
            .map_err(|error| operation_error("open safe source file", &source_path, error))?;
        let mut stage = StagedFile::create(&parent)
            .map_err(|error| operation_error("stage file for", &destination, error))?;
        source.copy_into(stage.writer()).map_err(|error| {
            operation_error("copy source to staging file from", &source_path, error)
        })?;
        source
            .verify(&self.incoming, relative)
            .map_err(|error| operation_error("revalidate copied source", &source_path, error))?;
        self.base
            .verify_parent(parent_path, &parent)
            .map_err(|error| {
                operation_error("recheck destination parent for", &destination, error)
            })?;
        stage
            .publish(&self.proc_fds, &parent, name)
            .map_err(|error| {
                operation_error("publish file without clobbering", &destination, error)
            })
    }
}
