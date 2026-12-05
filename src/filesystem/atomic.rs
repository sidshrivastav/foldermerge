//! Creates directories and publishes anonymous staged files without clobbering.

use std::{
    ffi::OsStr,
    fs::File,
    io,
    mem::MaybeUninit,
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, PermissionsExt},
    },
    path::{Component, PathBuf},
};

use crate::constants::{ADDED_DIRECTORY_MODE, ADDED_FILE_MODE, REPLACEMENT_STAGE_PREFIX};

use super::{component_name, descriptor_name, open_tmpfile};

/// Opens the process's procfs descriptor directory and verifies its filesystem type.
pub(crate) fn open_proc_fds() -> io::Result<File> {
    let directory = File::open("/proc/self/fd")?;
    let mut fs = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: The descriptor remains open and fstatfs initializes the result on success.
    if unsafe { libc::fstatfs(directory.as_raw_fd(), fs.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: A successful fstatfs initialized this structure.
    if unsafe { fs.assume_init() }.f_type != libc::PROC_SUPER_MAGIC as _ {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "process descriptor directory is not procfs",
        ));
    }
    Ok(directory)
}

/// Creates an owner-only directory relative to its pinned parent.
///
/// Linux rejects any existing entry with the same name. This never adopts an
/// existing directory as a replacement for a previously planned addition.
pub(crate) fn add_directory(parent: &File, name: &OsStr) -> io::Result<()> {
    let name = component_name(Component::Normal(name))?;
    // SAFETY: The directory descriptor and NUL-terminated leaf name stay live.
    status(unsafe { libc::mkdirat(parent.as_raw_fd(), name.as_ptr(), ADDED_DIRECTORY_MODE) })
}

/// An anonymous regular file on the same filesystem as its final destination.
///
/// Dropping this handle after any failed step releases the inode without having
/// to unlink a path another process could have substituted.
pub(crate) struct StagedFile {
    /// The sole writable descriptor owned by this stage.
    file: File,
}

impl StagedFile {
    /// Creates an unnamed stage in the pinned destination parent.
    pub(crate) fn create(parent: &File) -> io::Result<Self> {
        Ok(Self {
            file: open_tmpfile(parent, c".", ADDED_FILE_MODE)?,
        })
    }

    /// Borrows the fresh stage for a single bounded copy.
    pub(crate) fn writer(&mut self) -> &mut File {
        &mut self.file
    }

    /// Atomically links the completed inode under an unoccupied destination name.
    ///
    /// EEXIST leaves any competing entry untouched. Errors release the anonymous
    /// stage when self drops. Successful visibility does not imply fsync durability.
    pub(crate) fn publish(self, proc_fds: &File, parent: &File, name: &OsStr) -> io::Result<()> {
        let source = descriptor_name(&self.file);
        let destination = component_name(Component::Normal(name))?;
        // SAFETY: Both directories and the staged descriptor stay open. Both
        // paths are live C strings. Only the kernel's procfs link is followed.
        status(unsafe {
            libc::linkat(
                proc_fds.as_raw_fd(),
                source.as_ptr(),
                parent.as_raw_fd(),
                destination.as_ptr(),
                libc::AT_SYMLINK_FOLLOW,
            )
        })
    }
}

/// Takes an advisory exclusive lock on the observed destination inode.
///
/// Other FolderMerge replacements lock the same inode before final revalidation.
/// An external process that ignores the lock can still race with rename. The
/// borrowed descriptor must stay open until after publication.
pub(crate) fn lock_replacement(destination: &File) -> io::Result<()> {
    let metadata = destination.metadata()?;
    // SAFETY: geteuid has no arguments and does not access caller memory.
    let effective_user = unsafe { libc::geteuid() };
    if !metadata.is_file()
        || (metadata.uid() != effective_user && metadata.uid() != 0)
        || metadata.mode() & (libc::S_IWGRP | libc::S_IWOTH) != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe replacement target ownership, permissions, or type",
        ));
    }
    // SAFETY: The descriptor is live. flock does not access caller memory.
    status(unsafe { libc::flock(destination.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) })
}

/// A uniquely named replacement stage in the pinned destination parent.
///
/// A named inode is required by rename. The file uses owner-only permissions
/// and is removed by tempfile on normal error paths.
pub(crate) struct ReplacementStage<'a> {
    /// The exclusively created stage and its cleanup guard.
    stage: tempfile::NamedTempFile,
    /// The pinned destination parent, kept live for rename and cleanup.
    parent: &'a File,
}

impl<'a> ReplacementStage<'a> {
    /// Creates a private stage on the same filesystem as the approved destination.
    ///
    /// The borrow keeps the checked descriptor live until publication or cleanup.
    pub(crate) fn create(parent: &'a File) -> io::Result<Self> {
        let directory = proc_parent(parent);
        let stage = tempfile::Builder::new()
            .prefix(REPLACEMENT_STAGE_PREFIX)
            .permissions(std::fs::Permissions::from_mode(ADDED_FILE_MODE))
            .tempfile_in(&directory)?;
        Ok(Self { stage, parent })
    }

    /// Borrows the empty stage for the verified source copy.
    pub(crate) fn writer(&mut self) -> &mut File {
        self.stage.as_file_mut()
    }

    /// Renames the completed stage over the revalidated destination.
    ///
    /// The caller must hold the destination lock and revalidate the approved
    /// versions and parent immediately before this call. Rename is atomic but
    /// cannot conditionally replace a specific inode. This does not fsync.
    pub(crate) fn replace(self, name: &OsStr) -> io::Result<()> {
        component_name(Component::Normal(name))?;
        self.stage
            .persist(proc_parent(self.parent).join(name))
            .map(|_| ())
            .map_err(|error| error.error)
    }
}

/// Names the pinned destination directory through the process's verified procfs.
fn proc_parent(parent: &File) -> PathBuf {
    PathBuf::from("/proc/self/fd").join(parent.as_raw_fd().to_string())
}

/// Converts a syscall status into its original operating system error.
fn status(result: libc::c_int) -> io::Result<()> {
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    //! Exercises exclusive publication after a deterministic competing create.

    use std::{fs, io::Write, path::Path};

    use super::*;

    /// Proves late competition leaves the winner intact and no named stage behind.
    #[test]
    fn failed_publication_releases_stage_without_clobbering() {
        let fixture = tempfile::tempdir().unwrap();
        let parent = File::open(fixture.path()).unwrap();
        let proc_fds = open_proc_fds().unwrap();
        let mut stage = StagedFile::create(&parent).unwrap();
        stage.writer().write_all(b"copied bytes").unwrap();
        assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 0);

        let leaf = Path::new("file").as_os_str();
        fs::write(fixture.path().join(leaf), b"competing bytes").unwrap();
        let error = stage.publish(&proc_fds, &parent, leaf).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            fs::read(fixture.path().join(leaf)).unwrap(),
            b"competing bytes"
        );
        assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 1);
    }
}
