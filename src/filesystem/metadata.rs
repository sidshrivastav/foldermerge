//! Metadata checks shared by strict comparison and Linux additions.

use std::fs::Metadata;

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

#[cfg(target_os = "linux")]
use std::{fs::File, io, mem::MaybeUninit, os::fd::AsRawFd};

/// Tests whether two observations share Unix identity and modification history.
///
/// Access time is omitted because readers may update it.
#[cfg(unix)]
pub(crate) fn same_version(expected: &Metadata, observed: &Metadata) -> bool {
    expected.dev() == observed.dev()
        && expected.ino() == observed.ino()
        && expected.mtime() == observed.mtime()
        && expected.mtime_nsec() == observed.mtime_nsec()
        && expected.ctime() == observed.ctime()
        && expected.ctime_nsec() == observed.ctime_nsec()
}

/// Compares modification times where Unix identity and status-change time are unavailable.
#[cfg(not(unix))]
pub(crate) fn same_version(expected: &Metadata, observed: &Metadata) -> bool {
    matches!((expected.modified(), observed.modified()), (Ok(expected), Ok(observed)) if expected == observed)
}

/// Returns the device and inode for a checked Linux descriptor.
#[cfg(target_os = "linux")]
pub(super) fn identity(metadata: &Metadata) -> (u64, u64) {
    (metadata.dev(), metadata.ino())
}

/// Returns the mount identity of the pinned descriptor or fails if unsupported.
#[cfg(target_os = "linux")]
pub(super) fn mount_id(file: &File) -> io::Result<u64> {
    let mut result = MaybeUninit::<libc::statx>::uninit();
    // SAFETY: An empty, NUL-terminated path with AT_EMPTY_PATH addresses the
    // live descriptor. The kernel initializes the statx output on success.
    let status = unsafe {
        libc::statx(
            file.as_raw_fd(),
            c"".as_ptr(),
            libc::AT_EMPTY_PATH,
            libc::STATX_MNT_ID,
            result.as_mut_ptr(),
        )
    };
    if status == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: The syscall succeeded and initialized the output.
    let result = unsafe { result.assume_init() };
    if result.stx_mask & libc::STATX_MNT_ID == 0 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Linux mount identity is unavailable",
        ));
    }
    Ok(result.stx_mnt_id)
}

/// Checks that an opened directory is owned and writable only by trusted users.
///
/// The exception for sticky root/current-user-owned ancestors relies on checking
/// the next directory's owner before using it. Selected roots cannot use it.
#[cfg(target_os = "linux")]
pub(super) fn check_directory(file: &File, allow_sticky: bool) -> io::Result<Metadata> {
    let metadata = file.metadata()?;
    // SAFETY: geteuid has no arguments and does not access caller memory.
    let user = unsafe { libc::geteuid() };
    let trusted_owner = metadata.uid() == user || metadata.uid() == 0;
    let shared_write = metadata.mode() & (libc::S_IWGRP | libc::S_IWOTH) != 0;
    let sticky_ancestor = allow_sticky && metadata.mode() & libc::S_ISVTX != 0;
    if !metadata.is_dir() || !trusted_owner || (shared_write && !sticky_ancestor) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe directory ownership, permissions, or type",
        ));
    }
    Ok(metadata)
}
