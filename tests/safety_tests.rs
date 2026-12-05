//! Verifies root validation, no-follow decisions, and visible scan failures.
#![deny(missing_docs)]

use std::{fs, path::Path};

use foldermerge::{engine::plan_merge, error::PlanError};

/// Rejects missing and non-directory roots and detects overlap in either direction.
#[test]
fn validates_both_roots_and_rejects_overlap() {
    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let nested = base.join("nested");
    let sibling = fixture.path().join("base-sibling");
    let file = fixture.path().join("file");
    let missing = fixture.path().join("missing");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir(&sibling).unwrap();
    fs::write(&file, b"file").unwrap();

    assert!(
        matches!(plan_merge(&missing, &sibling), Err(PlanError::Inspect { path, .. }) if path == missing)
    );
    assert!(
        matches!(plan_merge(&base, &missing), Err(PlanError::Inspect { path, .. }) if path == missing)
    );
    assert!(matches!(plan_merge(&base, &file), Err(PlanError::UnsafeRoot(path)) if path == file));
    assert!(matches!(
        plan_merge(Path::new(""), &sibling),
        Err(PlanError::UnsafeRoot(_))
    ));
    for (left, right) in [
        (&base, &nested),
        (&nested, &base),
        (&base, &base),
        (&base, &nested.join("..")),
    ] {
        assert!(matches!(
            plan_merge(left, right),
            Err(PlanError::OverlappingRoots { .. })
        ));
    }
    assert!(plan_merge(&base, &sibling).is_ok());
}

/// Rejects symlink roots and symlink ancestors, even before a parent component.
#[cfg(unix)]
#[test]
fn refuses_symlink_root_components() {
    use std::os::unix::fs::symlink;

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let real = fixture.path().join("real");
    let link = fixture.path().join("link");
    fs::create_dir(&base).unwrap();
    fs::create_dir_all(real.join("nested")).unwrap();
    symlink(&real, &link).unwrap();

    for source in [
        link.clone(),
        link.join("nested"),
        link.join("../base"),
        link.join(""),
    ] {
        assert!(
            matches!(plan_merge(&base, &source), Err(PlanError::UnsafeRoot(path)) if path == link)
        );
    }
    assert!(
        matches!(plan_merge(&link.join("nested"), &base), Err(PlanError::UnsafeRoot(path)) if path == link)
    );
}

/// Reports links and special entries, and prunes blocked destination subtrees.
#[cfg(unix)]
#[test]
fn skips_links_and_special_entries_without_following_them() {
    use foldermerge::models::{Classification, EntryKind};
    use std::{os::unix::fs::symlink, path::PathBuf, process::Command};

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    let outside = fixture.path().join("outside");
    fs::create_dir(&base).unwrap();
    fs::create_dir_all(incoming.join("blocked")).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("target-file"), b"outside").unwrap();
    fs::write(incoming.join("blocked/child"), b"incoming").unwrap();
    fs::write(incoming.join("dangling"), b"no clobber").unwrap();
    symlink(&outside, incoming.join("link")).unwrap();
    symlink(&outside, base.join("blocked")).unwrap();
    symlink(outside.join("missing"), base.join("dangling")).unwrap();
    assert!(
        Command::new("mkfifo")
            .args([incoming.join("fifo"), base.join("base-fifo")])
            .status()
            .unwrap()
            .success()
    );
    fs::write(incoming.join("base-fifo"), b"no clobber").unwrap();

    let entries = plan_merge(&base, &incoming)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let map = entries
        .into_iter()
        .map(|entry| (entry.relative_path, entry.classification))
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(
        map,
        std::collections::BTreeMap::from([
            (
                PathBuf::from("link"),
                Classification::Skipped(EntryKind::Symlink)
            ),
            (
                PathBuf::from("fifo"),
                Classification::Skipped(EntryKind::Special)
            ),
            (
                PathBuf::from("blocked"),
                Classification::TypeConflict {
                    incoming: EntryKind::Directory,
                    destination: EntryKind::Symlink
                }
            ),
            (
                PathBuf::from("dangling"),
                Classification::TypeConflict {
                    incoming: EntryKind::File,
                    destination: EntryKind::Symlink
                }
            ),
            (
                PathBuf::from("base-fifo"),
                Classification::TypeConflict {
                    incoming: EntryKind::File,
                    destination: EntryKind::Special
                }
            ),
        ])
    );
    assert_eq!(fs::read(outside.join("target-file")).unwrap(), b"outside");
    assert_eq!(fs::read_link(base.join("blocked")).unwrap(), outside);
}

/// Verifies that destination lookup preserves non-UTF-8 path bytes.
#[cfg(unix)]
#[test]
fn matches_native_relative_paths_byte_for_byte() {
    use foldermerge::models::Classification;
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join(OsStr::from_bytes(b"base-\xff"));
    let incoming = fixture.path().join(OsStr::from_bytes(b"new-\xff"));
    let native = OsStr::from_bytes(b"file-\xff");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&incoming).unwrap();
    fs::write(base.join(native), b"old").unwrap();
    fs::write(incoming.join(native), b"new").unwrap();
    fs::write(incoming.join("file-\u{fffd}"), b"distinct").unwrap();
    let entries = plan_merge(&base, &incoming)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(
        entries
            .iter()
            .any(|entry| entry.relative_path == Path::new(native)
                && entry.classification == Classification::ExistingFileCandidate)
    );
    assert!(
        entries
            .iter()
            .any(|entry| entry.relative_path == Path::new("file-\u{fffd}")
                && entry.classification == Classification::MissingFile)
    );
}

/// Checks that unreadable incoming subtrees produce a visible error and preserve
/// independent records when the current user is subject to mode permissions.
#[cfg(unix)]
#[test]
fn reports_traversal_errors_and_continues_with_siblings() {
    use std::{os::unix::fs::PermissionsExt, process::Command};

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    let unreadable = incoming.join("unreadable");
    fs::create_dir(&base).unwrap();
    fs::create_dir_all(&unreadable).unwrap();
    fs::write(incoming.join("readable"), b"candidate").unwrap();
    let original = fs::metadata(&unreadable).unwrap().permissions();
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();
    let denied = fs::read_dir(&unreadable).is_err();
    let output = Command::new(env!("CARGO_BIN_EXE_foldermerge"))
        .args([&base, &incoming])
        .arg("--dry-run")
        .output();
    fs::set_permissions(&unreadable, original).unwrap();

    if denied {
        let output = output.unwrap();
        assert_eq!(output.status.code(), Some(1));
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains("cannot traverse") && error.contains("unreadable"),
            "{error}"
        );
        let preview = String::from_utf8(output.stdout).unwrap();
        assert!(preview.contains("MISSING FILE: \"readable\""), "{preview}");
    }
}

/// Ensures a destination permission error is reported and prunes its directory.
#[cfg(unix)]
#[test]
fn destination_lookup_failure_does_not_classify_children_as_missing() {
    use std::{os::unix::fs::PermissionsExt, process::Command};

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    let inaccessible = base.join("parent");
    fs::create_dir_all(&inaccessible).unwrap();
    fs::create_dir_all(incoming.join("parent/blocked")).unwrap();
    fs::write(incoming.join("parent/blocked/child"), b"incoming").unwrap();
    fs::write(incoming.join("independent"), b"incoming").unwrap();

    let original = fs::metadata(&inaccessible).unwrap().permissions();
    fs::set_permissions(&inaccessible, fs::Permissions::from_mode(0o000)).unwrap();
    let denied = fs::symlink_metadata(inaccessible.join("blocked"))
        .is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied);
    let output = Command::new(env!("CARGO_BIN_EXE_foldermerge"))
        .args([&base, &incoming])
        .arg("--dry-run")
        .output();
    fs::set_permissions(&inaccessible, original).unwrap();

    if denied {
        let output = output.unwrap();
        assert_eq!(output.status.code(), Some(1));
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains("cannot inspect") && error.contains("parent/blocked"),
            "{error}"
        );
        let preview = String::from_utf8(output.stdout).unwrap();
        assert!(
            preview.contains("MISSING FILE: \"independent\""),
            "{preview}"
        );
        assert!(preview.contains("Dry run incomplete."), "{preview}");
        assert!(!preview.contains("blocked"), "{preview}");
    }
}
