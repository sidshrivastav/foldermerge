//! Reports root validation, traversal, and destination lookup failures.

use std::{error::Error, fmt, io, path::PathBuf};

/// A failure observed while validating roots or building a preview.
#[derive(Debug)]
pub enum PlanError {
    /// A filesystem operation failed while looking up a path.
    Inspect {
        /// The path that could not be inspected.
        path: PathBuf,
        /// The operating system error returned by the lookup.
        source: io::Error,
    },
    /// A required directory component was empty, a symlink, or another non-directory.
    UnsafeRoot(PathBuf),
    /// The roots are equal or one contains the other.
    OverlappingRoots {
        /// The validated base path.
        base: PathBuf,
        /// The validated incoming path.
        incoming: PathBuf,
    },
    /// Walkdir could not enumerate an incoming entry or subtree.
    Walk(walkdir::Error),
    /// An incoming entry could not be expressed as a safe relative path.
    InvalidRelativePath(PathBuf),
}

impl fmt::Display for PlanError {
    /// Writes an error with escaped native paths, so control bytes stay visible.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inspect { path, source } => {
                write!(formatter, "cannot inspect {path:?}: {source}")
            }
            Self::UnsafeRoot(path) => write!(
                formatter,
                "unsafe directory component {path:?}: expected a real directory"
            ),
            Self::OverlappingRoots { base, incoming } => {
                write!(
                    formatter,
                    "roots overlap: base {base:?}, incoming {incoming:?}"
                )
            }
            Self::Walk(error) => match (error.path(), error.io_error()) {
                (Some(path), Some(source)) => {
                    write!(formatter, "cannot traverse {path:?}: {source}")
                }
                _ => write!(formatter, "cannot traverse incoming tree: {error}"),
            },
            Self::InvalidRelativePath(path) => write!(formatter, "unsafe incoming path {path:?}"),
        }
    }
}

impl Error for PlanError {
    /// Preserves underlying filesystem errors for callers that inspect the cause.
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Inspect { source, .. } => Some(source),
            Self::Walk(source) => Some(source),
            _ => None,
        }
    }
}
