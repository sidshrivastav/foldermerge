//! Defines comparison tuning and file size display units.

/// Number of bytes in one binary kibibyte.
const BYTES_PER_KIB: u16 = 1024;

/// Size of each reusable comparison buffer, initially 64 KiB.
pub(crate) const COMPARISON_CHUNK_BYTES: usize = 64 * BYTES_PER_KIB as usize;

/// Converts a raw byte count to a fractional number of kibibytes for display.
///
/// Floating-point conversion can round large inputs. Use the original byte
/// count for comparisons and other exact calculations.
pub fn bytes_to_kib(bytes: u64) -> f64 {
    bytes as f64 / f64::from(BYTES_PER_KIB)
}

/// Owner-only creation mode for staged regular files, subject to umask.
#[cfg(target_os = "linux")]
pub(crate) const ADDED_FILE_MODE: libc::mode_t = 0o600;

/// Owner-only creation and search mode for new directories, subject to umask.
#[cfg(target_os = "linux")]
pub(crate) const ADDED_DIRECTORY_MODE: libc::mode_t = 0o700;

/// Prefix used by named replacement stages in a checked destination parent.
#[cfg(target_os = "linux")]
pub(crate) const REPLACEMENT_STAGE_PREFIX: &str = ".foldermerge-";

/// Maximum bytes examined from a single terminal response, including the newline.
pub(crate) const MAX_PROMPT_LINE_BYTES: u64 = 64;
