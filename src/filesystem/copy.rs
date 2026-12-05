//! Copies verified source descriptors into anonymous destination staging files.

use std::{
    fs::{File, Metadata},
    io::{self, Read},
    path::Path,
};

use super::{DirectoryTree, metadata::same_version, reopen_read_only};

/// The read descriptor and initial metadata for one source copy.
pub(crate) struct CopySource {
    /// The read-only descriptor pinned to the verified regular file.
    file: File,
    /// The source version and expected byte count before copying.
    observed: Metadata,
}

impl CopySource {
    /// Pins the file without data access, checks its type, and opens that exact inode.
    pub(crate) fn open(tree: &DirectoryTree, path: &Path, proc_fds: &File) -> io::Result<Self> {
        let pinned = tree.leaf(path)?;
        let observed = pinned.metadata()?;
        let file = reopen_read_only(proc_fds, &pinned)?;
        check_version(&observed, &file.metadata()?)?;
        Ok(Self { file, observed })
    }

    /// Confirms that this open descriptor is the exact version previously approved.
    pub(crate) fn verify_observation(&self, expected: &Metadata) -> io::Result<()> {
        check_version(expected, &self.observed)
    }

    /// Borrows the pinned read descriptor, also used to lock an approved destination.
    pub(crate) fn descriptor(&self) -> &File {
        &self.file
    }

    /// Copies at most the observed length and checks the written byte count.
    ///
    /// Rust can use Linux kernel copy offload for file descriptors. Bounding the
    /// reader prevents unlimited copying when a source grows during the operation.
    pub(crate) fn copy_into(&mut self, stage: &mut File) -> io::Result<()> {
        let size = self.observed.len();
        let copied = io::copy(&mut (&mut self.file).take(size), stage)?;
        if copied != size || stage.metadata()?.len() != size {
            return Err(io::Error::other(
                "copy length differs from the observed source size",
            ));
        }
        // A regular-looking virtual file can have a reported size unrelated to
        // the bytes it returns. Reject extra bytes even for an observed size of zero.
        match self.file.read_exact(&mut [0]) {
            Ok(()) => Err(io::Error::other(
                "source has more bytes than its observed size",
            )),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Revalidates the opened source and its location before the destination is published.
    pub(crate) fn verify(&self, tree: &DirectoryTree, path: &Path) -> io::Result<()> {
        tree.verify()?;
        check_version(&self.observed, &self.file.metadata()?)?;
        check_version(&self.observed, &tree.leaf(path)?.metadata()?)
    }
}

/// Rejects observable changes to source identity, type, size, or version.
fn check_version(initial: &Metadata, current: &Metadata) -> io::Result<()> {
    if !current.is_file() || initial.len() != current.len() || !same_version(initial, current) {
        return Err(io::Error::other(
            "file identity, size, or modification history changed",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    //! Verifies observable source changes invalidate an anonymous copy.

    use std::fs;

    use crate::filesystem::atomic::StagedFile;

    use super::*;

    /// Simulates truncation after opening and verifies the partial stage disappears.
    #[test]
    fn truncated_source_does_not_leave_a_named_temporary_file() {
        let fixture = tempfile::tempdir().unwrap();
        let source_path = fixture.path().join("source");
        let destination = fixture.path().join("destination");
        fs::create_dir(&destination).unwrap();
        fs::write(&source_path, b"original source").unwrap();
        let file = File::open(&source_path).unwrap();
        let observed = file.metadata().unwrap();
        let mut source = CopySource { file, observed };
        let parent = File::open(&destination).unwrap();
        let mut stage = StagedFile::create(&parent).unwrap();

        fs::write(&source_path, b"short").unwrap();
        let error = source.copy_into(stage.writer()).unwrap_err();
        assert!(error.to_string().contains("copy length differs"), "{error}");
        drop(stage);
        assert_eq!(fs::read_dir(destination).unwrap().count(), 0);
    }
}
