//! Strict size and byte comparison with bounded, reusable buffers.
//!
//! Checks metadata before and after reading to detect observable changes. This
//! operates on trusted trees and cannot provide a consistent filesystem snapshot.

use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read},
    path::Path,
};

#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

use crate::{constants::COMPARISON_CHUNK_BYTES, error::PlanError};

/// Owns the scratch space reused for all equal-length pairs in one plan.
#[derive(Default)]
pub(super) struct Comparator {
    /// Scratch space for source chunks, allocated on the first byte comparison.
    incoming_buffer: Vec<u8>,
    /// Scratch space for destination chunks, allocated with the source buffer.
    destination_buffer: Vec<u8>,
}

impl Comparator {
    /// Returns whether both regular files contain exactly the same bytes.
    ///
    /// The planner supplies the destination metadata already obtained without
    /// following the final component. Recheck both paths before returning any
    /// comparison outcome. An unstable or unreadable pair yields a path-specific
    /// error instead. No content is opened when the observed sizes differ.
    pub(super) fn identical(
        &mut self,
        incoming_path: &Path,
        destination_path: &Path,
        destination_metadata: &Metadata,
    ) -> Result<bool, PlanError> {
        let incoming_metadata = current_file_metadata(incoming_path)?;
        let incoming = ObservedFile {
            path: incoming_path,
            metadata: &incoming_metadata,
        };
        let destination = ObservedFile {
            path: destination_path,
            metadata: destination_metadata,
        };

        // Keep both descriptors live through the final checks so a replaced path
        // cannot refer to a newly allocated inode with either descriptor's identity.
        let (mut incoming_handle, mut destination_handle);
        let result = if incoming_metadata.len() == destination_metadata.len() {
            incoming_handle = incoming.open()?;
            destination_handle = destination.open()?;
            self.compare_contents(
                (incoming_path, &mut incoming_handle),
                (destination_path, &mut destination_handle),
                incoming_metadata.len(),
            )
        } else {
            Ok(false)
        };

        incoming.verify_path()?;
        destination.verify_path()?;
        result
    }

    /// Compares streams of the observed length and checks EOF before declaring equality.
    ///
    /// Exact reads fill each chunk even when one reader delivers shorter fragments.
    /// An early mismatch stops further reads. Unexpected EOF or extra bytes indicate
    /// that a stream disagrees with the observed size.
    fn compare_contents(
        &mut self,
        (incoming_path, mut incoming): (&Path, impl Read),
        (destination_path, mut destination): (&Path, impl Read),
        mut remaining: u64,
    ) -> Result<bool, PlanError> {
        if remaining > 0 && self.incoming_buffer.is_empty() {
            self.incoming_buffer.resize(COMPARISON_CHUNK_BYTES, 0);
            self.destination_buffer.resize(COMPARISON_CHUNK_BYTES, 0);
        }
        while remaining > 0 {
            let count = usize::try_from(remaining)
                .unwrap_or(usize::MAX)
                .min(COMPARISON_CHUNK_BYTES);
            let incoming_chunk = &mut self.incoming_buffer[..count];
            let destination_chunk = &mut self.destination_buffer[..count];
            incoming
                .read_exact(incoming_chunk)
                .map_err(|error| chunk_error(incoming_path, error))?;
            destination
                .read_exact(destination_chunk)
                .map_err(|error| chunk_error(destination_path, error))?;
            if incoming_chunk != destination_chunk {
                return Ok(false);
            }
            remaining -= count as u64;
        }

        verify_eof(incoming_path, incoming)?;
        verify_eof(destination_path, destination)?;
        Ok(true)
    }
}

/// A native path paired with the metadata observed before comparison.
struct ObservedFile<'a> {
    /// The path to open for reading and check again after comparison.
    path: &'a Path,
    /// The no-follow snapshot against which the open file and path are checked.
    metadata: &'a Metadata,
}

impl ObservedFile<'_> {
    /// Opens the observed file for reading and verifies the descriptor before using it.
    ///
    /// On Unix, refuse final-component symlinks and avoid blocking on substituted
    /// FIFOs. Parent components still depend on the planner's path checks.
    fn open(&self) -> Result<File, PlanError> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);

        let file = options.open(self.path).or_else(|error| {
            self.verify_path()?;
            Err(PlanError::ReadFile {
                path: self.path.to_owned(),
                source: error,
            })
        })?;
        let opened = file.metadata().map_err(|source| PlanError::Inspect {
            path: self.path.to_owned(),
            source,
        })?;
        self.verify(&opened)?;
        Ok(file)
    }

    /// Checks that the path still identifies a regular file with matching metadata.
    fn verify_path(&self) -> Result<(), PlanError> {
        self.verify(&current_file_metadata(self.path)?)
    }

    /// Reports observable type, size, or version changes to the caller.
    ///
    /// Unix compares identity and both modification and status-change times. Access
    /// times are ignored because reading the file can change them.
    fn verify(&self, observed: &Metadata) -> Result<(), PlanError> {
        if !observed.is_file()
            || self.metadata.len() != observed.len()
            || !same_version(self.metadata, observed)
        {
            return Err(PlanError::FileChanged(self.path.to_owned()));
        }
        Ok(())
    }
}

/// Reads current metadata for a path previously observed as a regular file.
fn current_file_metadata(path: &Path) -> Result<Metadata, PlanError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(metadata),
        Ok(_) => Err(PlanError::FileChanged(path.to_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            Err(PlanError::FileChanged(path.to_owned()))
        }
        Err(source) => Err(PlanError::Inspect {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Tests whether the handle or path still has the same Unix identity and timestamps.
#[cfg(unix)]
fn same_version(expected: &Metadata, observed: &Metadata) -> bool {
    expected.dev() == observed.dev()
        && expected.ino() == observed.ino()
        && expected.mtime() == observed.mtime()
        && expected.mtime_nsec() == observed.mtime_nsec()
        && expected.ctime() == observed.ctime()
        && expected.ctime_nsec() == observed.ctime_nsec()
}

/// Checks modification time where Unix inode and status-change metadata are unavailable.
#[cfg(not(unix))]
fn same_version(expected: &Metadata, observed: &Metadata) -> bool {
    matches!((expected.modified(), observed.modified()), (Ok(expected), Ok(observed)) if expected == observed)
}

/// Reports a truncated stream as a changed file and preserves other read failures.
fn chunk_error(path: &Path, source: io::Error) -> PlanError {
    if source.kind() == io::ErrorKind::UnexpectedEof {
        PlanError::FileChanged(path.to_owned())
    } else {
        PlanError::ReadFile {
            path: path.to_owned(),
            source,
        }
    }
}

/// Probes for EOF without allocating and retries interrupted reads.
fn verify_eof(path: &Path, mut reader: impl Read) -> Result<(), PlanError> {
    let mut byte = [0];
    loop {
        match reader.read(&mut byte) {
            Ok(0) => return Ok(()),
            Ok(_) => return Err(PlanError::FileChanged(path.to_owned())),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(source) => {
                return Err(PlanError::ReadFile {
                    path: path.to_owned(),
                    source,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! Exercises read boundaries and staleness detection without timing races.

    use super::*;

    /// A reader that fragments each call and tracks how many bytes were consumed.
    struct Fragmented<'a> {
        /// Bytes remaining to be read.
        remaining: &'a [u8],
        /// Maximum bytes returned per call.
        limit: usize,
    }

    impl Read for Fragmented<'_> {
        /// Returns up to the configured fragment length from the remaining data.
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let limit = self.limit.min(buffer.len());
            self.remaining.read(&mut buffer[..limit])
        }
    }

    /// A reader that returns a supplied error even when more bytes are expected.
    struct FailingReader;

    impl Read for FailingReader {
        /// Reports a simulated disk error.
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("simulated read failure"))
        }
    }

    /// Compares two empty streams without allocating chunk buffers.
    #[test]
    fn empty_files_are_identical() {
        let mut comparator = Comparator::default();
        assert!(
            comparator
                .compare_contents(
                    (Path::new("incoming"), io::empty()),
                    (Path::new("base"), io::empty()),
                    0
                )
                .unwrap()
        );
        assert!(comparator.incoming_buffer.is_empty());
        assert!(comparator.destination_buffer.is_empty());
    }

    /// Compares large binary contents across unequal short-read boundaries.
    #[test]
    fn large_binary_files_with_fragmented_reads_are_identical() {
        let data = [0, 255, 0, 23].repeat(COMPARISON_CHUNK_BYTES);
        let incoming = Fragmented {
            remaining: &data,
            limit: 7,
        };
        let destination = Fragmented {
            remaining: &data,
            limit: 31,
        };
        let mut comparator = Comparator::default();
        assert!(
            comparator
                .compare_contents(
                    (Path::new("incoming"), incoming),
                    (Path::new("base"), destination),
                    data.len() as u64
                )
                .unwrap()
        );
    }

    /// Finds differences in the first or last chunk and stops reading after a mismatch.
    #[test]
    fn stops_after_first_different_chunk() {
        let data = vec![0; 2 * COMPARISON_CHUNK_BYTES + 13];
        let path = Path::new("file");
        let mut comparator = Comparator::default();
        for (offset, consumed) in [(0, COMPARISON_CHUNK_BYTES), (data.len() - 1, data.len())] {
            let mut changed = data.clone();
            changed[offset] = 255;
            let mut incoming = &data[..];
            let mut destination = &changed[..];
            assert!(
                !comparator
                    .compare_contents(
                        (path, &mut incoming),
                        (path, &mut destination),
                        data.len() as u64
                    )
                    .unwrap()
            );
            assert_eq!(incoming.len(), data.len() - consumed);
            assert_eq!(destination.len(), data.len() - consumed);
        }
    }

    /// Associates read errors on either side with the affected native path.
    #[test]
    fn read_failures_do_not_become_comparison_outcomes() {
        let incoming = Path::new("incoming");
        let base = Path::new("base");
        let mut comparator = Comparator::default();
        for (error, failed_path) in [
            (
                comparator.compare_contents((incoming, FailingReader), (base, &[0][..]), 1),
                incoming,
            ),
            (
                comparator.compare_contents((incoming, &[0][..]), (base, FailingReader), 1),
                base,
            ),
        ] {
            assert!(
                matches!(error, Err(PlanError::ReadFile { path, source }) if path == failed_path && source.to_string() == "simulated read failure")
            );
        }
    }

    /// Attributes premature EOF and unexpected growth to the correct side.
    #[test]
    fn length_changes_are_reported_for_either_side() {
        let incoming = Path::new("incoming");
        let base = Path::new("base");
        let mut comparator = Comparator::default();
        let short = &b"a"[..];
        let observed = &b"ab"[..];
        let long = &b"abc"[..];
        for (left, right, expected_path) in [
            (short, observed, incoming),
            (observed, short, base),
            (long, observed, incoming),
            (observed, long, base),
        ] {
            assert!(
                matches!(comparator.compare_contents((incoming, left), (base, right), 2), Err(PlanError::FileChanged(path)) if path == expected_path)
            );
        }
    }

    /// Detects replacement of an observed destination with a same-size regular file.
    #[cfg(unix)]
    #[test]
    fn same_size_destination_replacement_is_detected() {
        let fixture = tempfile::tempdir().unwrap();
        let incoming = fixture.path().join("incoming");
        let base = fixture.path().join("base");
        let replacement = fixture.path().join("replacement");
        fs::write(&incoming, b"same").unwrap();
        fs::write(&base, b"same").unwrap();
        fs::write(&replacement, b"same").unwrap();
        let observed = fs::symlink_metadata(&base).unwrap();
        fs::rename(&replacement, &base).unwrap();

        let result = Comparator::default().identical(&incoming, &base, &observed);
        assert!(matches!(result, Err(PlanError::FileChanged(path)) if path == base));
    }

    /// Detects truncation of an already observed source during the final path check.
    #[test]
    fn source_truncation_invalidates_the_observation() {
        let fixture = tempfile::tempdir().unwrap();
        let incoming = fixture.path().join("incoming");
        fs::write(&incoming, b"original").unwrap();
        let metadata = fs::symlink_metadata(&incoming).unwrap();
        let observation = ObservedFile {
            path: &incoming,
            metadata: &metadata,
        };
        let _open_handle = observation.open().unwrap();
        fs::write(&incoming, b"").unwrap();

        assert!(
            matches!(observation.verify_path(), Err(PlanError::FileChanged(path)) if path == incoming)
        );
    }
}
