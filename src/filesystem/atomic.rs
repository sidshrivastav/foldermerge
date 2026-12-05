//! Creates directories and publishes anonymous staged files without clobbering.

use std::{ffi::OsStr, fs::File, io, mem::MaybeUninit, os::fd::AsRawFd, path::Component};

use crate::constants::{ADDED_DIRECTORY_MODE, ADDED_FILE_MODE};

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
