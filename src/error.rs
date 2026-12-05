//! Reports validation, traversal, comparison, and execution failures.

use std::{error::Error, fmt, io, path::PathBuf};

/// A failure observed during validation, planning, or execution.
#[derive(Debug)]
pub enum PlanError {
    /// A worker count was invalid or the comparison pool could not start.
    Workers(io::Error),
    /// A filesystem operation failed while looking up a path.
    Inspect {
        /// The path that could not be inspected.
        path: PathBuf,
        /// The operating system error returned by the lookup.
        source: io::Error,
    },
    /// An attempt to open or read a regular file failed.
    ReadFile {
        /// The source or destination file that could not be read.
        path: PathBuf,
        /// The original operating system or reader error.
        source: io::Error,
    },
    /// A source or destination changed while it was being inspected or compared.
    FileChanged(PathBuf),
    /// A checked filesystem operation or its setup failed.
    Execute {
        /// The operation that failed.
        operation: &'static str,
        /// The source or destination path involved in the operation.
        path: PathBuf,
        /// The operating system or safety check error.
        source: io::Error,
    },
    /// Prompt cancellation or terminal failure stopped the merge before this path.
    Cancelled {
        /// The conflict at which execution stopped.
        path: PathBuf,
        /// The input or output error, if terminal I/O caused the cancellation.
        source: Option<io::Error>,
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
            Self::Workers(error) => {
                write!(formatter, "cannot configure comparison workers: {error}")
            }
            Self::Inspect { path, source } => {
                write!(formatter, "cannot inspect {path:?}: {source}")
            }
            Self::ReadFile { path, source } => {
                write!(formatter, "cannot read file {path:?}: {source}")
            }
            Self::FileChanged(path) => {
                write!(formatter, "file changed during comparison: {path:?}")
            }
            Self::Execute {
                operation,
                path,
                source,
            } => {
                write!(formatter, "cannot {operation} {path:?}: {source}")
            }
            Self::Cancelled { path, source } => {
                write!(formatter, "merge cancelled at {path:?}")?;
                if let Some(source) = source {
                    write!(formatter, ": {source}")?;
                }
                Ok(())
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
            Self::Workers(source)
            | Self::Inspect { source, .. }
            | Self::ReadFile { source, .. }
            | Self::Execute { source, .. } => Some(source),
            Self::Walk(source) => Some(source),
            Self::Cancelled { source, .. } => {
                source.as_ref().map(|error| error as &(dyn Error + 'static))
            }
            _ => None,
        }
    }
}
