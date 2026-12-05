//! Filesystem checks and Linux descriptor-relative additions.

pub(crate) mod metadata;

#[cfg(target_os = "linux")]
pub(crate) mod atomic;
#[cfg(target_os = "linux")]
pub(crate) mod copy;

#[cfg(target_os = "linux")]
use std::{
    ffi::{CStr, CString, OsStr},
    fs::File,
    io,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::ffi::OsStrExt,
    },
    path::{Component, Path, PathBuf},
};

/// A pinned Linux root with the identity used to detect visible substitutions.
#[cfg(target_os = "linux")]
pub(crate) struct DirectoryTree {
    /// The open root directory used to start all descendant lookups.
    anchor: File,
    /// The validated absolute path used to recheck the anchor.
    pub(crate) path: PathBuf,
    /// The root's device and inode used to reject substitutions and new mounts.
    pub(crate) identity: (u64, u64),
    /// The mount containing the root, used to reject ambiguous root aliases.
    pub(crate) mount: u64,
}

#[cfg(target_os = "linux")]
impl DirectoryTree {
    /// Opens the validated absolute root through checked, no-follow directory steps.
    pub(crate) fn open(path: PathBuf) -> io::Result<Self> {
        let mut anchor = File::open("/")?;
        let mut components = path.components();
        if components.next() != Some(Component::RootDir) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "directory root must be absolute",
            ));
        }
        for part in components {
            metadata::check_directory(&anchor, true)?;
            anchor = open_component(&anchor, part, libc::O_PATH | libc::O_DIRECTORY, false)?;
        }
        let identity = metadata::identity(&metadata::check_directory(&anchor, false)?);
        let mount = metadata::mount_id(&anchor)?;
        Ok(Self {
            anchor,
            path,
            identity,
            mount,
        })
    }

    /// Rechecks whether the pinned root still occupies its validated path.
    pub(crate) fn verify(&self) -> io::Result<()> {
        let current = Self::open(self.path.clone())?;
        if self.identity != current.identity || self.mount != current.mount {
            return Err(io::Error::other("directory root changed during execution"));
        }
        Ok(())
    }

    /// Opens a descendant directory, refusing unsafe ancestry and mount crossings.
    ///
    /// An empty relative path refers to the pinned root itself.
    pub(crate) fn directory(&self, relative: &Path) -> io::Result<File> {
        let mut current = self.anchor.try_clone()?;
        for part in relative.components() {
            current = self.open_directory_component(&current, part)?;
        }
        Ok(current)
    }

    /// Confirms all stored destination names exactly match an approved relative path.
    ///
    /// Native lookup can resolve another spelling on a case-folding filesystem.
    /// Only the ancestor directories of an approved replacement are enumerated,
    /// and each search stops as soon as it finds the exact stored name.
    pub(crate) fn verify_exact_path(&self, relative: &Path) -> io::Result<()> {
        let mut parent = self.anchor.try_clone()?;
        let mut components = relative.components().peekable();
        while let Some(part) = components.next() {
            let Component::Normal(name) = part else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "unsafe relative path component",
                ));
            };
            let mut found = false;
            for item in std::fs::read_dir(proc_directory(&parent))? {
                if item?.file_name() == name {
                    found = true;
                    break;
                }
            }
            if !found {
                return Err(io::Error::other(format!(
                    "no exact stored name for {name:?}. A case alias or renamed entry cannot be replaced"
                )));
            }
            if components.peek().is_some() {
                parent = self.open_directory_component(&parent, part)?;
            }
        }
        Ok(())
    }

    /// Opens one trusted directory component without crossing the root's mount.
    fn open_directory_component(&self, parent: &File, part: Component<'_>) -> io::Result<File> {
        let current = open_component(parent, part, libc::O_PATH | libc::O_DIRECTORY, true)?;
        let metadata = metadata::check_directory(&current, false)?;
        if metadata::identity(&metadata).0 != self.identity.0 {
            return Err(io::Error::other("directory crosses a filesystem boundary"));
        }
        Ok(current)
    }

    /// Pins a leaf without opening it for data access or following a symlink.
    pub(crate) fn leaf(&self, relative: &Path) -> io::Result<File> {
        let (parent, name) = parent_and_name(relative)?;
        let directory = self.directory(parent)?;
        let leaf = open_component(&directory, Component::Normal(name), libc::O_PATH, true)?;
        let metadata = leaf.metadata()?;
        if !metadata.is_file() || metadata::identity(&metadata).0 != self.identity.0 {
            return Err(io::Error::other(
                "source is no longer a regular file within its filesystem",
            ));
        }
        Ok(leaf)
    }

    /// Verifies a pinned destination parent against a fresh safe lookup.
    pub(crate) fn verify_parent(&self, relative: &Path, pinned: &File) -> io::Result<()> {
        self.verify()?;
        let observed = self.directory(relative)?;
        if metadata::identity(&observed.metadata()?) != metadata::identity(&pinned.metadata()?) {
            return Err(io::Error::other(
                "destination parent changed during execution",
            ));
        }
        Ok(())
    }
}

/// Splits a planned native path into a parent and a single normal name.
#[cfg(target_os = "linux")]
pub(crate) fn parent_and_name(relative: &Path) -> io::Result<(&Path, &OsStr)> {
    match (relative.parent(), relative.components().next_back()) {
        (Some(parent), Some(Component::Normal(name))) => Ok((parent, name)),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid relative entry path",
        )),
    }
}

/// Converts one normal path component to a NUL-terminated syscall argument.
#[cfg(target_os = "linux")]
pub(super) fn component_name(component: Component<'_>) -> io::Result<CString> {
    match component {
        Component::Normal(name)
            if Path::new(name).components().next() == Some(component)
                && Path::new(name).components().count() == 1 =>
        {
            CString::new(name.as_bytes())
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unsafe path component",
        )),
    }
}

/// Resolves one component beneath a live directory descriptor on Linux.
#[cfg(target_os = "linux")]
fn open_component(
    parent: &File,
    name: Component<'_>,
    flags: libc::c_int,
    stay_on_mount: bool,
) -> io::Result<File> {
    let name = component_name(name)?;
    // SAFETY: The Linux ABI structure consists of zero-valid integer fields.
    // Unused fields must be zero so the kernel does not interpret extra options.
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (flags | libc::O_CLOEXEC | libc::O_NOFOLLOW) as u64;
    how.resolve = libc::RESOLVE_BENEATH | libc::RESOLVE_NO_SYMLINKS;
    if stay_on_mount {
        how.resolve |= libc::RESOLVE_NO_XDEV;
    }
    // SAFETY: All pointers refer to initialized arguments for the duration
    // of the syscall and the borrowed descriptor remains open.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_openat2,
            parent.as_raw_fd(),
            name.as_ptr(),
            &how as *const libc::open_how,
            std::mem::size_of_val(&how),
        )
    };
    take_fd(fd as libc::c_int)
}

/// Takes ownership of the descriptor returned by a successful open syscall.
#[cfg(target_os = "linux")]
fn take_fd(fd: libc::c_int) -> io::Result<File> {
    if fd == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Callers pass a newly allocated descriptor and relinquish ownership.
    Ok(unsafe { File::from_raw_fd(fd) })
}

/// Reopens an already verified regular file through a pinned proc descriptor directory.
#[cfg(target_os = "linux")]
fn reopen_read_only(proc_fds: &File, file: &File) -> io::Result<File> {
    let name = descriptor_name(file);
    // SAFETY: The directory and file descriptors stay live and name is a live C string.
    let fd = unsafe {
        libc::openat(
            proc_fds.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_CLOEXEC,
        )
    };
    take_fd(fd)
}

/// Names a pinned directory through the process's verified procfs.
#[cfg(target_os = "linux")]
fn proc_directory(directory: &File) -> PathBuf {
    PathBuf::from("/proc/self/fd").join(directory.as_raw_fd().to_string())
}

/// Formats a live process descriptor number as a procfs leaf name.
#[cfg(target_os = "linux")]
fn descriptor_name(file: &File) -> CString {
    CString::new(file.as_raw_fd().to_string()).expect("descriptor numbers contain only digits")
}

/// Keeps C string arguments explicit at call sites that receive literal names.
#[cfg(target_os = "linux")]
fn open_tmpfile(directory: &File, name: &CStr, mode: libc::mode_t) -> io::Result<File> {
    // SAFETY: The borrowed directory descriptor and C string remain live, and
    // the variadic mode argument is required by O_TMPFILE.
    let fd = unsafe {
        libc::openat(
            directory.as_raw_fd(),
            name.as_ptr(),
            libc::O_TMPFILE | libc::O_RDWR | libc::O_CLOEXEC,
            mode,
        )
    };
    take_fd(fd)
}
