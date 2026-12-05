//! Validates directory roots and exposes the incoming Walkdir traversal.

use std::{
    env, fs,
    path::{Component, Path, PathBuf},
};

use walkdir::{IntoIter, WalkDir};

use crate::{constants::WALK_OPEN_DIR_LIMIT, error::PlanError};

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

/// A normalized directory argument and the identities observed along its path.
pub(super) struct Root {
    /// Absolute path whose components were checked without following links.
    pub(super) path: PathBuf,
    /// Device and inode pairs in ancestor order, including the root itself.
    #[cfg(unix)]
    identities: Vec<(u64, u64)>,
}

impl Root {
    /// Returns the last validated device and inode of a Linux root.
    #[cfg(target_os = "linux")]
    pub(super) fn identity(&self) -> (u64, u64) {
        *self
            .identities
            .last()
            .expect("an absolute Linux root includes its root directory")
    }

    /// Detects equal or nested paths, including Unix aliases of checked directories.
    pub(super) fn overlaps(&self, other: &Self) -> bool {
        if self.path.starts_with(&other.path) || other.path.starts_with(&self.path) {
            return true;
        }
        #[cfg(unix)]
        {
            self.identities
                .last()
                .is_some_and(|id| other.identities.contains(id))
                || other
                    .identities
                    .last()
                    .is_some_and(|id| self.identities.contains(id))
        }
        #[cfg(not(unix))]
        false
    }
}

/// Resolves a user path one component at a time, rejecting links before descent.
///
/// Relative paths are resolved from the process working directory. A parent component
/// can only back out of an already checked real directory. These metadata observations
/// can become stale if a directory is changed concurrently.
pub(super) fn validate_root(input: &Path) -> Result<Root, PlanError> {
    if input.as_os_str().is_empty() {
        return Err(PlanError::UnsafeRoot(input.to_owned()));
    }

    let absolute = if input.is_absolute() {
        input.to_owned()
    } else {
        env::current_dir()
            .map_err(|source| PlanError::Inspect {
                path: PathBuf::from("."),
                source,
            })?
            .join(input)
    };

    let mut checked = PathBuf::new();
    #[cfg(unix)]
    let mut identities = Vec::new();
    for component in absolute.components() {
        match component {
            Component::ParentDir => {
                if checked.pop() {
                    #[cfg(unix)]
                    identities.pop();
                }
            }
            Component::CurDir => {}
            Component::Prefix(_) => checked.push(component.as_os_str()),
            Component::RootDir | Component::Normal(_) => {
                checked.push(component.as_os_str());
                let metadata =
                    fs::symlink_metadata(&checked).map_err(|source| PlanError::Inspect {
                        path: checked.clone(),
                        source,
                    })?;
                if !metadata.is_dir() {
                    return Err(PlanError::UnsafeRoot(checked));
                }
                #[cfg(unix)]
                identities.push((metadata.dev(), metadata.ino()));
            }
        }
    }
    Ok(Root {
        path: checked,
        #[cfg(unix)]
        identities,
    })
}

/// Visits incoming entries in pre-order without opening symlink targets.
///
/// Root links are also disabled because Walkdir otherwise follows them by default.
/// Depth zero is omitted so only entries below the validated root are planned.
pub(super) fn incoming_entries(root: &Path) -> IntoIter {
    WalkDir::new(root)
        .min_depth(1)
        .max_open(WALK_OPEN_DIR_LIMIT)
        .follow_links(false)
        .follow_root_links(false)
        .into_iter()
}

/// Borrows an entry's path relative to its root, rejecting empty or escaping paths.
pub(super) fn relative_path<'a>(root: &Path, entry: &'a Path) -> Result<&'a Path, PlanError> {
    let relative = entry
        .strip_prefix(root)
        .map_err(|_| PlanError::InvalidRelativePath(entry.to_owned()))?;
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(PlanError::InvalidRelativePath(entry.to_owned()));
    }
    Ok(relative)
}
