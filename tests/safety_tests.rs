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
                && entry.classification == Classification::ChangedFile)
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

/// Ensures that a file created after planning starts survives an addition attempt.
#[cfg(target_os = "linux")]
#[test]
fn destination_appearing_after_planning_is_never_clobbered() {
    use foldermerge::{engine::merge_additions, models::Classification};

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    fs::create_dir(&base).unwrap();
    fs::create_dir_all(incoming.join("parent")).unwrap();
    fs::write(incoming.join("parent/contested"), b"incoming bytes").unwrap();
    let mut additions = merge_additions(&base, &incoming).unwrap();
    let first = additions.next().unwrap().unwrap();
    assert_eq!(first.classification, Classification::AddedDirectory);
    assert_eq!(first.relative_path, Path::new("parent"));

    // The planner has already observed that the whole destination subtree was
    // missing. Its next child record still requests an addition.
    fs::write(base.join("parent/contested"), b"concurrent winner").unwrap();
    let next = additions.next().unwrap();
    assert!(matches!(
        next,
        Err(PlanError::Execute { source, .. })
            if source.kind() == std::io::ErrorKind::AlreadyExists
    ));
    assert!(additions.next().is_none());
    assert_eq!(
        fs::read(base.join("parent/contested")).unwrap(),
        b"concurrent winner"
    );
    assert_eq!(fs::read_dir(base.join("parent")).unwrap().count(), 1);
    assert_eq!(
        fs::read(incoming.join("parent/contested")).unwrap(),
        b"incoming bytes"
    );
}

/// Refuses a symlink substituted for a planned directory between execution steps.
#[cfg(target_os = "linux")]
#[test]
fn substituted_destination_parent_never_redirects_an_addition() {
    use foldermerge::engine::merge_additions;
    use std::os::unix::fs::symlink;

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    let outside = fixture.path().join("outside");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::create_dir_all(incoming.join("parent")).unwrap();
    fs::write(incoming.join("parent/file"), b"incoming").unwrap();

    let mut additions = merge_additions(&base, &incoming).unwrap();
    assert!(additions.next().unwrap().is_ok());
    fs::rename(base.join("parent"), base.join("moved")).unwrap();
    symlink(&outside, base.join("parent")).unwrap();

    assert!(matches!(
        additions.next().unwrap(),
        Err(PlanError::Execute { .. })
    ));
    assert!(additions.next().is_none());
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    assert_eq!(fs::read_dir(base.join("moved")).unwrap().count(), 0);
    assert_eq!(fs::read_link(base.join("parent")).unwrap(), outside);
}

/// Rejects a writable destination ancestor while allowing an independent addition.
#[cfg(target_os = "linux")]
#[test]
fn refuses_unsafe_ancestor_and_reports_partial_completion() {
    use std::{os::unix::fs::PermissionsExt, process::Command};

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    fs::create_dir_all(base.join("unsafe")).unwrap();
    fs::set_permissions(base.join("unsafe"), fs::Permissions::from_mode(0o777)).unwrap();
    fs::create_dir_all(incoming.join("unsafe")).unwrap();
    fs::write(incoming.join("unsafe/file"), b"no write").unwrap();
    fs::write(incoming.join("independent"), b"allowed").unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_foldermerge"))
        .args([&base, &incoming])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("unsafe directory ownership, permissions, or type"),
        "{error}"
    );
    assert!(error.contains("unsafe/file"), "{error}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Merge incomplete"));
    assert_eq!(fs::read_dir(base.join("unsafe")).unwrap().count(), 0);
    assert_eq!(fs::read(base.join("independent")).unwrap(), b"allowed");
}

/// Checks that write mode rejects overlapping root arguments before any addition.
#[cfg(target_os = "linux")]
#[test]
fn execution_rejects_overlapping_roots_before_writes() {
    use foldermerge::engine::merge_additions;

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = base.join("nested");
    fs::create_dir_all(&incoming).unwrap();
    fs::write(incoming.join("source"), b"original").unwrap();

    assert!(matches!(
        merge_additions(&base, &incoming),
        Err(PlanError::OverlappingRoots { .. })
    ));
    assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
    assert_eq!(fs::read(incoming.join("source")).unwrap(), b"original");
}

/// Refuses to add children below a directory created by a competing process.
#[cfg(target_os = "linux")]
#[test]
fn directory_race_blocks_its_dependent_children() {
    use foldermerge::{engine::merge_additions, models::Classification};

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    fs::create_dir(&base).unwrap();
    fs::create_dir_all(incoming.join("parent/contested/nested")).unwrap();
    fs::write(
        incoming.join("parent/contested/nested/child"),
        b"do not adopt",
    )
    .unwrap();
    let mut additions = merge_additions(&base, &incoming).unwrap();
    let first = additions.next().unwrap().unwrap();
    assert_eq!(first.classification, Classification::AddedDirectory);
    assert_eq!(first.relative_path, Path::new("parent"));

    let competing = base.join("parent/contested");
    fs::create_dir(&competing).unwrap();
    assert!(matches!(
        additions.next().unwrap(),
        Err(PlanError::Execute { source, .. })
            if source.kind() == std::io::ErrorKind::AlreadyExists
    ));
    assert!(additions.next().is_none());
    assert_eq!(fs::read_dir(competing).unwrap().count(), 0);
}

/// Shows that native case variants never clobber an entry with different spelling.
#[cfg(target_os = "linux")]
#[test]
fn case_variants_are_distinct_or_rejected_as_an_alias() {
    use foldermerge::{conflict::Decision, engine::merge_with_conflicts, models::Classification};

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&incoming).unwrap();
    fs::write(base.join("Report"), b"keep this").unwrap();
    fs::write(incoming.join("report"), b"incoming").unwrap();
    let aliases = base.join("report").exists();

    let result = merge_with_conflicts(&base, &incoming, |_| Ok(Decision::Approve))
        .unwrap()
        .next()
        .unwrap();
    if aliases {
        assert!(
            matches!(result, Err(PlanError::Execute { source, .. }) if source.to_string().contains("case alias"))
        );
        assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
    } else {
        assert_eq!(result.unwrap().classification, Classification::AddedFile);
        assert_eq!(fs::read(base.join("report")).unwrap(), b"incoming");
    }
    assert_eq!(fs::read(base.join("Report")).unwrap(), b"keep this");
    assert_eq!(fs::read(incoming.join("report")).unwrap(), b"incoming");
}

/// Reports a symlink root ancestor as a setup error and leaves its target untouched.
#[cfg(target_os = "linux")]
#[test]
fn write_mode_reports_symlink_ancestor_without_following_it() {
    use std::{os::unix::fs::symlink, process::Command};

    let fixture = tempfile::tempdir().unwrap();
    let outside = fixture.path().join("outside");
    let incoming = fixture.path().join("incoming");
    let alias = fixture.path().join("alias");
    fs::create_dir_all(outside.join("base")).unwrap();
    fs::create_dir(&incoming).unwrap();
    symlink(&outside, &alias).unwrap();
    fs::write(incoming.join("new"), b"not copied").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_foldermerge"))
        .arg(alias.join("base"))
        .arg(&incoming)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let diagnostics = String::from_utf8(output.stderr).unwrap();
    assert!(
        diagnostics.contains("ERROR: unsafe directory component") && diagnostics.contains("alias"),
        "{diagnostics}"
    );
    let summary = String::from_utf8(output.stdout).unwrap();
    assert!(
        summary.contains("Entries reported: 0") && summary.contains("Errors: 1"),
        "{summary}"
    );
    assert_eq!(fs::read_dir(outside.join("base")).unwrap().count(), 0);
}

/// Reports a native path without conflating non-UTF-8 and Unicode spelling.
#[cfg(target_os = "linux")]
#[test]
fn dry_run_reports_distinct_non_utf8_paths_without_writes() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt, process::Command};

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&incoming).unwrap();
    let names = [OsStr::from_bytes(b"file-\xff"), OsStr::new("file-\u{fffd}")];
    for name in names {
        fs::write(incoming.join(name), b"bytes").unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_foldermerge"))
        .args([&base, &incoming])
        .arg("--dry-run")
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let listing = String::from_utf8(output.stdout).unwrap();
    for name in names {
        assert!(
            listing.contains(&format!("MISSING FILE: {:?}", Path::new(name))),
            "{listing}"
        );
    }
    assert!(listing.contains("Planned file additions: 2"));
    assert_eq!(fs::read_dir(&base).unwrap().count(), 0);
}

/// Reports destination write permission failures without counting phantom additions.
#[cfg(target_os = "linux")]
#[test]
fn denied_destination_writes_are_reported_as_errors() {
    use std::{os::unix::fs::PermissionsExt, process::Command};

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&incoming).unwrap();
    fs::write(incoming.join("new"), b"bytes").unwrap();

    // SAFETY: geteuid takes no arguments and does not access caller memory.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let original = fs::metadata(&base).unwrap().permissions();
    fs::set_permissions(&base, fs::Permissions::from_mode(0o500)).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_foldermerge"))
        .args([&base, &incoming])
        .output();
    fs::set_permissions(&base, original).unwrap();

    let output = result.unwrap();
    assert_eq!(output.status.code(), Some(1));
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert!(
        diagnostic.contains("ERROR: cannot stage file for"),
        "{diagnostic}"
    );
    let summary = String::from_utf8(output.stdout).unwrap();
    assert!(
        summary.contains("Files added: 0") && summary.contains("Errors: 1"),
        "{summary}"
    );
    assert_eq!(fs::read_dir(base).unwrap().count(), 0);
    assert_eq!(fs::read(incoming.join("new")).unwrap(), b"bytes");
}
