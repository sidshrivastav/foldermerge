//! Exercises conflict decisions without a terminal and validates CLI non-TTY behavior.
#![deny(missing_docs)]
#![cfg(target_os = "linux")]

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use foldermerge::{
    conflict::{Conflict, Decision, resolve},
    engine::merge_with_conflicts,
    error::PlanError,
    models::Classification,
};

/// A temporary pair of roots containing up to two changed files.
struct Fixture {
    /// The parent directory cleanup guard.
    _root: tempfile::TempDir,
    /// The base root containing the original versions.
    base: PathBuf,
    /// The incoming root containing the proposed replacements.
    incoming: PathBuf,
}

impl Fixture {
    /// Creates a fixture with one conflict, or two conflicts for scheduling checks.
    fn new(two_conflicts: bool) -> Self {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("base");
        let incoming = root.path().join("incoming");
        fs::create_dir(&base).unwrap();
        fs::create_dir(&incoming).unwrap();
        for name in if two_conflicts {
            &["one", "two"][..]
        } else {
            &["one"][..]
        } {
            fs::write(base.join(name), b"original").unwrap();
            fs::write(incoming.join(name), b"updated").unwrap();
        }
        Self {
            _root: root,
            base,
            incoming,
        }
    }
}

/// Approves exactly one path, declines the other, and verifies the old inode stays intact.
#[test]
fn approval_only_replaces_the_presented_file() {
    let fixture = Fixture::new(true);
    let mut old_handle = File::open(fixture.base.join("one")).unwrap();
    let mut prompts = 0;
    let records = merge_with_conflicts(&fixture.base, &fixture.incoming, |conflict| {
        prompts += 1;
        assert_eq!((conflict.base_bytes, conflict.incoming_bytes), (8, 7));
        Ok(if conflict.relative_path == Path::new("one") {
            Decision::Approve
        } else {
            Decision::Reject
        })
    })
    .unwrap()
    .collect::<Result<Vec<_>, _>>()
    .unwrap();
    assert_eq!(prompts, 2);
    assert!(
        records
            .iter()
            .any(|record| record.relative_path == Path::new("one")
                && record.classification == Classification::ReplacedFile)
    );
    assert!(
        records
            .iter()
            .any(|record| record.relative_path == Path::new("two")
                && record.classification == Classification::RejectedReplacement)
    );
    assert_eq!(fs::read(fixture.base.join("one")).unwrap(), b"updated");
    assert_eq!(fs::read(fixture.base.join("two")).unwrap(), b"original");
    assert_eq!(fs::read(fixture.incoming.join("one")).unwrap(), b"updated");
    assert_eq!(fs::read(fixture.incoming.join("two")).unwrap(), b"updated");

    let mut original = Vec::new();
    old_handle.read_to_end(&mut original).unwrap();
    assert_eq!(original, b"original");
    assert_eq!(fs::read_dir(&fixture.base).unwrap().count(), 2);
}

/// Checks that a resolver cancellation or input error prevents subsequent prompts.
#[test]
fn cancellation_and_input_errors_stop_the_iterator() {
    for input_failed in [false, true] {
        let fixture = Fixture::new(true);
        let mut prompts = 0;
        let mut records = merge_with_conflicts(&fixture.base, &fixture.incoming, |_| {
            prompts += 1;
            if input_failed {
                Err(io::Error::other("input unavailable"))
            } else {
                Ok(Decision::Cancel)
            }
        })
        .unwrap();
        assert!(
            matches!(records.next(), Some(Err(PlanError::Cancelled { source, .. })) if source.is_some() == input_failed)
        );
        assert!(records.next().is_none());
        drop(records);
        assert_eq!(prompts, 1);
        for name in ["one", "two"] {
            assert_eq!(fs::read(fixture.base.join(name)).unwrap(), b"original");
        }
    }
}

/// Rejects an approval invalidated by a destination inode swap or a changed source.
#[test]
fn source_or_destination_change_during_prompt_invalidates_approval() {
    for source_changed in [false, true] {
        let fixture = Fixture::new(false);
        let result = merge_with_conflicts(&fixture.base, &fixture.incoming, |_| {
            if source_changed {
                fs::write(fixture.incoming.join("one"), b"different").unwrap();
            } else {
                let other = fixture.base.join("concurrent");
                fs::write(&other, b"new base").unwrap();
                fs::rename(other, fixture.base.join("one")).unwrap();
            }
            Ok(Decision::Approve)
        })
        .unwrap()
        .next()
        .unwrap();
        assert!(
            matches!(result, Err(PlanError::Execute { source, .. }) if source.to_string().contains("modification history changed"))
        );
        assert_eq!(
            fs::read(fixture.base.join("one")).unwrap(),
            if source_changed {
                b"original"
            } else {
                b"new base"
            }
        );
        assert_eq!(fs::read_dir(&fixture.base).unwrap().count(), 1);
    }
}

/// Ensures type conflicts never reach the permission boundary.
#[test]
fn type_conflicts_are_never_offered_for_replacement() {
    let fixture = Fixture::new(false);
    fs::create_dir(fixture.base.join("directory")).unwrap();
    fs::write(fixture.incoming.join("directory"), b"file").unwrap();
    let records = merge_with_conflicts(&fixture.base, &fixture.incoming, |conflict| {
        assert_eq!(conflict.relative_path, Path::new("one"));
        Ok(Decision::Reject)
    })
    .unwrap()
    .collect::<Result<Vec<_>, _>>()
    .unwrap();
    assert!(
        records
            .iter()
            .any(|record| record.relative_path == Path::new("directory")
                && matches!(record.classification, Classification::TypeConflict { .. }))
    );
    assert!(fixture.base.join("directory").is_dir());
}

/// Checks typed responses, EOF, and terminal absence using injected terminal streams.
#[test]
fn resolver_defaults_to_no_and_requires_a_complete_yes_at_a_terminal() {
    let conflict = Conflict {
        relative_path: Path::new("dir/file"),
        base_bytes: 4,
        incoming_bytes: 6,
    };
    for (terminal, bytes, expected) in [
        (true, &b"y\n"[..], Decision::Approve),
        (true, &b"N\n"[..], Decision::Reject),
        (true, &b"\n"[..], Decision::Reject),
        (true, &b"yes\n"[..], Decision::Reject),
        (true, &b"Q\n"[..], Decision::Cancel),
        (true, &b""[..], Decision::Cancel),
        (true, &b"y"[..], Decision::Cancel),
        (false, &b"Y\n"[..], Decision::Unavailable),
    ] {
        let mut input = bytes;
        let mut output = Vec::new();
        assert_eq!(
            resolve(&conflict, terminal, &mut input, &mut output).unwrap(),
            expected
        );
        if terminal {
            assert_eq!(
                output,
                b"Replace \"dir/file\" (base 4 bytes, incoming 6 bytes)? [y/N/q] "
            );
        } else {
            assert!(output.is_empty());
            assert_eq!(input, bytes);
        }
    }
}

/// Ensures piped Y cannot approve and dry run never prompts or writes.
#[test]
fn cli_ignores_piped_approval_and_reports_why() {
    for dry_run in [false, true] {
        let fixture = Fixture::new(false);
        let mut command = Command::new(env!("CARGO_BIN_EXE_foldermerge"));
        command.args([&fixture.base, &fixture.incoming]);
        if dry_run {
            command.arg("--dry-run");
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // The process may complete without opening the input stream.
        let _ = child.stdin.take().unwrap().write_all(b"Y\n");
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        assert!(output.stderr.is_empty());
        let expected = if dry_run {
            "CONFLICT (changed file)"
        } else {
            "CONFLICT (replacement requires a terminal)"
        };
        assert!(String::from_utf8_lossy(&output.stdout).contains(expected));
        assert_eq!(fs::read(fixture.base.join("one")).unwrap(), b"original");
    }
}
