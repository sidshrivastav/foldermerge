//! Native paths and classifications produced by planning and additions.

use std::{fmt, fs::FileType, path::PathBuf};

/// The filesystem types that affect planning decisions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryKind {
    /// A regular file, eligible for comparison or a future copy.
    File,
    /// A directory, eligible for traversal or future creation.
    Directory,
    /// A symbolic link, whose target is outside the scope of planning.
    Symlink,
    /// A socket, FIFO, device, or other unsupported filesystem entry.
    Special,
}

impl From<FileType> for EntryKind {
    /// Classifies metadata obtained without following the final path component.
    fn from(kind: FileType) -> Self {
        if kind.is_file() {
            Self::File
        } else if kind.is_dir() {
            Self::Directory
        } else if kind.is_symlink() {
            Self::Symlink
        } else {
            Self::Special
        }
    }
}

impl fmt::Display for EntryKind {
    /// Writes a readable type name for a preview or diagnostic.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::File => "file",
            Self::Directory => "directory",
            Self::Symlink => "symlink",
            Self::Special => "special entry",
        })
    }
}

/// The observed relationship between an incoming entry and its destination.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Classification {
    /// The regular file has no destination entry.
    MissingFile,
    /// The directory has no destination entry, even if it is empty.
    MissingDirectory,
    /// The two regular files had equal sizes and identical bytes.
    IdenticalFile,
    /// The two regular files differed in size or contents.
    ChangedFile,
    /// A missing regular file was staged and published.
    AddedFile,
    /// A missing directory was created.
    AddedDirectory,
    /// The user explicitly approved replacement and the staged file was published.
    ReplacedFile,
    /// The user declined to replace this changed file.
    RejectedReplacement,
    /// Replacement was skipped because there was no interactive terminal.
    UnattendedConflict,
    /// Both entries are directories, so their children can be examined.
    MatchingDirectory,
    /// The destination blocks this entry and any children from being planned.
    TypeConflict {
        /// The regular file or directory encountered in the incoming tree.
        incoming: EntryKind,
        /// The incompatible type found at the destination.
        destination: EntryKind,
    },
    /// An unsupported incoming entry was deliberately skipped.
    Skipped(EntryKind),
}

impl fmt::Display for Classification {
    /// Writes the classification and any type details used in the dry-run listing.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFile => formatter.write_str("MISSING FILE"),
            Self::MissingDirectory => formatter.write_str("MISSING DIRECTORY"),
            Self::IdenticalFile => formatter.write_str("SKIP (identical file)"),
            Self::ChangedFile => formatter.write_str("CONFLICT (changed file)"),
            Self::AddedFile => formatter.write_str("ADD FILE"),
            Self::AddedDirectory => formatter.write_str("ADD DIRECTORY"),
            Self::ReplacedFile => formatter.write_str("REPLACED FILE"),
            Self::RejectedReplacement => formatter.write_str("SKIP (replacement declined)"),
            Self::UnattendedConflict => {
                formatter.write_str("CONFLICT (replacement requires a terminal)")
            }
            Self::MatchingDirectory => formatter.write_str("MATCHING DIRECTORY"),
            Self::TypeConflict {
                incoming,
                destination,
            } => {
                write!(
                    formatter,
                    "TYPE CONFLICT (incoming {incoming}, base {destination})"
                )
            }
            Self::Skipped(kind) => write!(formatter, "SKIP (incoming {kind})"),
        }
    }
}

/// A plan or execution record in incoming traversal order.
#[derive(Debug, Eq, PartialEq)]
pub struct PlanEntry {
    /// A nonempty relative path with only normal native components.
    pub relative_path: PathBuf,
    /// The observed relationship or reason the incoming entry was skipped.
    pub classification: Classification,
}
