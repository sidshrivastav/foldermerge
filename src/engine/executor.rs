//! Executes additions and approved replacements from the streaming plan.

use std::{io, path::Path};

use crate::{
    conflict::{Conflict, Decision},
    constants::SEQUENTIAL_THREADS,
    error::PlanError,
    models::PlanEntry,
};

#[cfg(target_os = "linux")]
use std::{fs::File, path::PathBuf};

#[cfg(target_os = "linux")]
use crate::{
    filesystem::{
        DirectoryTree,
        atomic::{ReplacementStage, StagedFile, add_directory, lock_replacement, open_proc_fds},
        copy::CopySource,
        parent_and_name,
    },
    models::Classification,
};

#[cfg(target_os = "linux")]
use super::{
    planner::{ConflictVersions, plan_validated, validated_roots},
    scanner::Root,
    worker_pool::WorkerPool,
};

/// Reports a failed addition or failed setup check with its original cause.
fn operation_error(operation: &'static str, path: &Path, source: io::Error) -> PlanError {
    PlanError::Execute {
        operation,
        path: path.to_owned(),
        source,
    }
}

/// Streams an additions-only merge, preserving every regular-file conflict.
///
/// # Errors
///
/// Returns setup failures before execution or yields per-entry errors while running.
pub fn merge_additions(
    base: &Path,
    incoming: &Path,
) -> Result<impl Iterator<Item = Result<PlanEntry, PlanError>> + use<>, PlanError> {
    merge_with_conflicts(base, incoming, |_| Ok(Decision::Unavailable))
}

/// Streams additions and approved replacements with baseline sequential comparisons.
///
/// # Errors
///
/// Returns setup failures before execution or yields per-entry errors while running.
pub fn merge_with_conflicts<F>(
    base: &Path,
    incoming: &Path,
    resolve: F,
) -> Result<impl Iterator<Item = Result<PlanEntry, PlanError>> + use<F>, PlanError>
where
    F: FnMut(&Conflict<'_>) -> io::Result<Decision>,
{
    merge_with_threads(base, incoming, SEQUENTIAL_THREADS, resolve)
}

/// Streams execution results using the requested number of comparison workers.
///
/// Advancing the iterator may write to the base. The caller coordinates all
/// prompts and commits in discovery order. Approvals remain tied to the compared
/// versions. Cancellation and prompt failures stop processing and leave already
/// completed changes in place.
///
/// # Errors
///
/// Returns root, mount, procfs, and pool setup failures before execution. Scan,
/// entry, or prompt failures are yielded during iteration.
#[cfg(target_os = "linux")]
pub fn merge_with_threads<F>(
    base: &Path,
    incoming: &Path,
    threads: u16,
    resolve: F,
) -> Result<impl Iterator<Item = Result<PlanEntry, PlanError>> + use<F>, PlanError>
where
    F: FnMut(&Conflict<'_>) -> io::Result<Decision>,
{
    execute_merge(base, incoming, threads, resolve, CopySource::copy_into)
}

/// Runs a merge with a replace-copy boundary so staged I/O failures can be tested.
#[cfg(target_os = "linux")]
fn execute_merge<F, C>(
    base: &Path,
    incoming: &Path,
    threads: u16,
    mut resolve: F,
    mut copy_replacement: C,
) -> Result<impl Iterator<Item = Result<PlanEntry, PlanError>> + use<F, C>, PlanError>
where
    F: FnMut(&Conflict<'_>) -> io::Result<Decision>,
    C: FnMut(&mut CopySource, &mut File) -> io::Result<()>,
{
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
    let workers = WorkerPool::new(threads)?;
    let mut plan = plan_validated(base.path.clone(), incoming.path.clone(), workers, true);
    let executor = Executor {
        base,
        incoming,
        proc_fds,
    };
    let mut blocked: Option<PathBuf> = None;

    let mut cancelled = false;
    Ok(std::iter::from_fn(move || {
        if cancelled {
            return None;
        }
        loop {
            let record = match plan.next()? {
                Ok(record) => record,
                Err(error) => return Some(Err(error)),
            };
            let mut entry = record.entry;
            if blocked
                .as_ref()
                .is_some_and(|branch| entry.relative_path.starts_with(branch))
            {
                continue;
            }
            blocked = None;
            if let Some(versions) = record.conflict {
                let result = executor.resolve_conflict(
                    &entry.relative_path,
                    &versions,
                    &mut resolve,
                    &mut copy_replacement,
                );
                cancelled = matches!(&result, Err(PlanError::Cancelled { .. }));
                return Some(result.map(|classification| {
                    entry.classification = classification;
                    entry
                }));
            }

            let (is_directory, added) = match entry.classification {
                Classification::MissingDirectory => (true, Classification::AddedDirectory),
                Classification::MissingFile => (false, Classification::AddedFile),
                _ => return Some(Ok(entry)),
            };
            return Some(match executor.add(&entry.relative_path, is_directory) {
                Ok(()) => {
                    entry.classification = added;
                    Ok(entry)
                }
                Err(error) => {
                    // A competing directory is never adopted for dependent additions.
                    if is_directory {
                        blocked = Some(entry.relative_path);
                    }
                    Err(error)
                }
            });
        }
    }))
}

/// Refuses write mode on platforms without the checked Linux execution primitives.
///
/// # Errors
///
/// Always returns an unsupported-platform error and makes no changes.
#[cfg(not(target_os = "linux"))]
pub fn merge_with_threads(
    base: &Path,
    _incoming: &Path,
    _threads: u16,
    _resolve: impl FnMut(&Conflict<'_>) -> io::Result<Decision>,
) -> Result<std::iter::Empty<Result<PlanEntry, PlanError>>, PlanError> {
    Err(operation_error(
        "enable write mode for",
        base,
        io::Error::new(io::ErrorKind::Unsupported, "merge execution requires Linux"),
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
    /// Resolves one changed pair and commits only an explicit approval.
    ///
    /// No files are staged or locked while the resolver awaits input.
    fn resolve_conflict(
        &self,
        relative: &Path,
        versions: &ConflictVersions,
        resolve: &mut impl FnMut(&Conflict<'_>) -> io::Result<Decision>,
        copy: &mut impl FnMut(&mut CopySource, &mut File) -> io::Result<()>,
    ) -> Result<Classification, PlanError> {
        let conflict = Conflict {
            relative_path: relative,
            base_bytes: versions.base.len(),
            incoming_bytes: versions.incoming.len(),
        };
        match resolve(&conflict) {
            Ok(Decision::Approve) => {
                self.replace(relative, versions, copy)?;
                Ok(Classification::ReplacedFile)
            }
            Ok(Decision::Reject) => Ok(Classification::RejectedReplacement),
            Ok(Decision::Unavailable) => Ok(Classification::UnattendedConflict),
            Ok(Decision::Cancel) => Err(PlanError::Cancelled {
                path: relative.to_owned(),
                source: None,
            }),
            Err(source) => Err(PlanError::Cancelled {
                path: relative.to_owned(),
                source: Some(source),
            }),
        }
    }

    /// Copies and atomically renames over the exact file version authorized by the user.
    ///
    /// Version checks guard against visible changes while prompting or copying.
    /// The destination inode is locked for cooperative replacements up to rename.
    fn replace(
        &self,
        relative: &Path,
        versions: &ConflictVersions,
        copy: &mut impl FnMut(&mut CopySource, &mut File) -> io::Result<()>,
    ) -> Result<(), PlanError> {
        let destination_path = self.base.path.join(relative);
        let source_path = self.incoming.path.join(relative);
        let (parent_path, name) = parent_and_name(relative)
            .map_err(|error| operation_error("resolve", &destination_path, error))?;
        self.base
            .verify()
            .map_err(|error| operation_error("recheck base root", &self.base.path, error))?;
        self.incoming.verify().map_err(|error| {
            operation_error("recheck incoming root", &self.incoming.path, error)
        })?;

        let mut source = CopySource::open(&self.incoming, relative, &self.proc_fds)
            .and_then(|file| {
                file.verify_observation(&versions.incoming)?;
                Ok(file)
            })
            .map_err(|error| {
                operation_error("validate approved incoming file", &source_path, error)
            })?;
        let destination = CopySource::open(&self.base, relative, &self.proc_fds)
            .and_then(|file| {
                file.verify_observation(&versions.base)?;
                lock_replacement(file.descriptor())?;
                file.verify(&self.base, relative)?;
                Ok(file)
            })
            .map_err(|error| {
                operation_error(
                    "validate and lock approved base file",
                    &destination_path,
                    error,
                )
            })?;
        let parent = self.base.directory(parent_path).map_err(|error| {
            operation_error("open safe replacement parent for", &destination_path, error)
        })?;
        let mut stage = ReplacementStage::create(&parent)
            .map_err(|error| operation_error("stage replacement for", &destination_path, error))?;
        copy(&mut source, stage.writer())
            .map_err(|error| operation_error("copy approved incoming file", &source_path, error))?;
        source.verify(&self.incoming, relative).map_err(|error| {
            operation_error("revalidate approved incoming file", &source_path, error)
        })?;
        self.base
            .verify_parent(parent_path, &parent)
            .map_err(|error| {
                operation_error("recheck replacement parent for", &destination_path, error)
            })?;
        self.base.verify_exact_path(relative).map_err(|error| {
            operation_error(
                "verify exact replacement path for",
                &destination_path,
                error,
            )
        })?;
        destination.verify(&self.base, relative).map_err(|error| {
            operation_error("revalidate approved base file", &destination_path, error)
        })?;
        stage.replace(name).map_err(|error| {
            operation_error("publish approved replacement for", &destination_path, error)
        })
    }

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

#[cfg(all(test, target_os = "linux"))]
mod tests {
    //! Verifies staged replacement failures without relying on disk pressure.

    use std::{fs, io::Write};

    use super::*;

    /// Simulates ENOSPC after writing part of an approved replacement stage.
    #[test]
    fn disk_full_is_reported_and_preserves_original_without_leaking_stage() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().join("base");
        let incoming = fixture.path().join("incoming");
        fs::create_dir(&base).unwrap();
        fs::create_dir(&incoming).unwrap();
        fs::write(base.join("changed"), b"original").unwrap();
        fs::write(incoming.join("changed"), b"replacement").unwrap();

        let records = execute_merge(
            &base,
            &incoming,
            SEQUENTIAL_THREADS,
            |_| Ok(Decision::Approve),
            |_, stage| {
                stage.write_all(b"partial")?;
                assert_eq!(fs::read(base.join("changed")).unwrap(), b"original");
                assert_eq!(fs::read_dir(&base).unwrap().count(), 2);
                Err(io::Error::from_raw_os_error(libc::ENOSPC))
            },
        );
        use crate::report::{ReportMode, RunStatus, write_report};
        let mut output = Vec::new();
        let mut diagnostics = Vec::new();
        assert_eq!(
            write_report(ReportMode::Merge, records, &mut output, &mut diagnostics).unwrap(),
            RunStatus::Failed
        );
        let listing = String::from_utf8(output).unwrap();
        let diagnostics = String::from_utf8(diagnostics).unwrap();
        assert!(
            listing.contains("Files replaced: 0") && listing.contains("Errors: 1"),
            "{listing}"
        );
        assert!(
            diagnostics.contains("ERROR:")
                && diagnostics.contains(&format!("(os error {})", libc::ENOSPC)),
            "{diagnostics}"
        );
        assert_eq!(fs::read(base.join("changed")).unwrap(), b"original");
        assert_eq!(fs::read(incoming.join("changed")).unwrap(), b"replacement");
        assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
    }

    /// Substitutes a destination symlink after staging to exercise final revalidation.
    #[test]
    fn destination_change_after_copy_invalidates_approval_and_cleans_stage() {
        use std::os::unix::fs::symlink;

        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().join("base");
        let incoming = fixture.path().join("incoming");
        let target = fixture.path().join("outside");
        fs::create_dir(&base).unwrap();
        fs::create_dir(&incoming).unwrap();
        fs::write(base.join("changed"), b"original").unwrap();
        fs::write(incoming.join("changed"), b"replacement").unwrap();
        fs::write(&target, b"outside").unwrap();

        let result = execute_merge(
            &base,
            &incoming,
            SEQUENTIAL_THREADS,
            |_| Ok(Decision::Approve),
            |source, stage| {
                source.copy_into(stage)?;
                fs::rename(base.join("changed"), base.join("saved")).unwrap();
                symlink(&target, base.join("changed")).unwrap();
                Ok(())
            },
        )
        .unwrap()
        .next()
        .unwrap();
        assert!(matches!(
            result,
            Err(PlanError::Execute {
                operation: "revalidate approved base file",
                ..
            })
        ));
        assert_eq!(fs::read(base.join("saved")).unwrap(), b"original");
        assert_eq!(fs::read_link(base.join("changed")).unwrap(), target);
        assert_eq!(fs::read(&target).unwrap(), b"outside");
        assert_eq!(fs::read_dir(&base).unwrap().count(), 2);
    }

    /// Refuses a renamed case variant even when the rename occurs during staging.
    #[test]
    fn renamed_case_variant_invalidates_the_approved_path() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().join("base");
        let incoming = fixture.path().join("incoming");
        fs::create_dir(&base).unwrap();
        fs::create_dir(&incoming).unwrap();
        fs::write(base.join("changed"), b"original").unwrap();
        fs::write(incoming.join("changed"), b"replacement").unwrap();

        let result = execute_merge(
            &base,
            &incoming,
            SEQUENTIAL_THREADS,
            |_| Ok(Decision::Approve),
            |source, stage| {
                source.copy_into(stage)?;
                fs::rename(base.join("changed"), base.join("intermediate")).unwrap();
                fs::rename(base.join("intermediate"), base.join("Changed")).unwrap();
                Ok(())
            },
        )
        .unwrap()
        .next()
        .unwrap();
        assert!(matches!(
            result,
            Err(PlanError::Execute {
                operation: "verify exact replacement path for",
                ..
            })
        ));
        assert_eq!(fs::read(base.join("Changed")).unwrap(), b"original");
        assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
    }
}
