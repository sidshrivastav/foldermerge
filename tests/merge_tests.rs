//! Verifies read-only planning and the CLI listing with generated directory trees.
#![deny(missing_docs)]

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use foldermerge::{
    engine::plan_merge,
    models::{Classification, EntryKind},
};

/// Collects relative paths and contents from a fixture of directories and regular files.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    walkdir::WalkDir::new(root)
        .min_depth(1)
        .into_iter()
        .map(|item| {
            let item = item.unwrap();
            let contents = item
                .file_type()
                .is_file()
                .then(|| fs::read(item.path()).unwrap());
            (item.path().strip_prefix(root).unwrap().to_owned(), contents)
        })
        .collect()
}

/// Checks every regular-entry classification, blocked children, and unchanged trees.
#[test]
fn dry_run_lists_plan_and_preserves_trees() {
    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    fs::create_dir_all(base.join("shared")).unwrap();
    fs::create_dir_all(base.join("base-directory")).unwrap();
    fs::create_dir_all(incoming.join("shared")).unwrap();
    fs::create_dir_all(incoming.join("empty/nested")).unwrap();
    fs::create_dir_all(incoming.join("base-file")).unwrap();
    fs::write(base.join("shared/same-path"), b"base").unwrap();
    fs::write(incoming.join("shared/same-path"), b"incoming").unwrap();
    fs::write(base.join("base-file"), b"keep").unwrap();
    fs::write(base.join("base-only"), b"preserve").unwrap();
    fs::write(incoming.join("base-directory"), b"conflict").unwrap();
    fs::write(incoming.join("base-file/blocked-child"), b"conflict").unwrap();
    fs::write(incoming.join("empty/new-file"), b"add").unwrap();

    let before = (snapshot(&base), snapshot(&incoming));
    let entries = plan_merge(&base, &incoming)
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let positions = entries
        .iter()
        .map(|entry| entry.relative_path.as_path())
        .collect::<Vec<_>>();
    assert!(
        positions
            .iter()
            .position(|path| *path == Path::new("empty"))
            .unwrap()
            < positions
                .iter()
                .position(|path| *path == Path::new("empty/nested"))
                .unwrap()
    );
    let actual = entries
        .into_iter()
        .map(|entry| (entry.relative_path, entry.classification))
        .collect::<BTreeMap<_, _>>();
    let expected = [
        ("shared", Classification::MatchingDirectory),
        ("shared/same-path", Classification::ChangedFile),
        ("empty", Classification::MissingDirectory),
        ("empty/nested", Classification::MissingDirectory),
        ("empty/new-file", Classification::MissingFile),
        (
            "base-file",
            Classification::TypeConflict {
                incoming: EntryKind::Directory,
                destination: EntryKind::File,
            },
        ),
        (
            "base-directory",
            Classification::TypeConflict {
                incoming: EntryKind::File,
                destination: EntryKind::Directory,
            },
        ),
    ];
    assert_eq!(
        actual,
        BTreeMap::from(expected.map(|(path, kind)| (PathBuf::from(path), kind)))
    );

    let output = Command::new(env!("CARGO_BIN_EXE_foldermerge"))
        .args([&base, &incoming])
        .arg("--dry-run")
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert!(output.stderr.is_empty());
    let listing = String::from_utf8(output.stdout).unwrap();
    for (path, kind) in expected {
        assert!(
            listing
                .lines()
                .any(|line| line == format!("{kind}: {path:?}")),
            "{listing}"
        );
    }
    assert!(!listing.contains("blocked-child"));
    assert!(!listing.contains("base-only"));
    assert_eq!((snapshot(&base), snapshot(&incoming)), before);
}

/// Runs additions through the CLI and checks content, empty directories, and skips.
#[cfg(target_os = "linux")]
#[test]
fn merge_adds_nested_files_and_empty_directories_without_replacing_anything() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    fs::create_dir_all(base.join("matching")).unwrap();
    fs::create_dir_all(incoming.join("matching/empty")).unwrap();
    fs::create_dir_all(incoming.join("new/child")).unwrap();
    fs::create_dir_all(incoming.join("blocked")).unwrap();
    fs::write(base.join("changed"), b"original").unwrap();
    fs::write(incoming.join("changed"), b"incoming").unwrap();
    fs::write(base.join("blocked"), b"keep the file").unwrap();
    fs::write(incoming.join("blocked/hidden"), b"must not copy").unwrap();
    fs::write(base.join("base-only"), b"keep").unwrap();
    fs::write(base.join("identical"), b"same").unwrap();
    fs::write(incoming.join("identical"), b"same").unwrap();
    let new_contents = b"\x00\xffnested data".repeat(32_768);
    fs::write(incoming.join("new/child/added"), &new_contents).unwrap();
    let native_name = OsStr::from_bytes(b"new-\xff");
    fs::write(incoming.join(native_name), b"native bytes").unwrap();
    let before = (snapshot(&base), snapshot(&incoming));

    let preview = Command::new(env!("CARGO_BIN_EXE_foldermerge"))
        .args([&base, &incoming])
        .arg("--dry-run")
        .output()
        .unwrap();
    assert!(preview.status.success(), "{:?}", preview.stderr);
    assert_eq!((snapshot(&base), snapshot(&incoming)), before);

    let output = Command::new(env!("CARGO_BIN_EXE_foldermerge"))
        .args([&base, &incoming])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let listing = String::from_utf8(output.stdout).unwrap();
    assert!(
        listing.contains("ADD DIRECTORY: \"matching/empty\""),
        "{listing}"
    );
    assert!(
        listing.contains("ADD FILE: \"new/child/added\""),
        "{listing}"
    );
    assert!(
        listing.contains("CONFLICT (replacement requires a terminal): \"changed\""),
        "{listing}"
    );
    assert!(
        listing.contains("TYPE CONFLICT (incoming directory, base file): \"blocked\""),
        "{listing}"
    );
    assert!(
        listing.contains("SKIP (identical file): \"identical\""),
        "{listing}"
    );

    let (mut expected_base, original_incoming) = before;
    for directory in ["matching/empty", "new", "new/child"] {
        expected_base.insert(PathBuf::from(directory), None);
    }
    expected_base.insert(PathBuf::from("new/child/added"), Some(new_contents));
    expected_base.insert(PathBuf::from(native_name), Some(b"native bytes".to_vec()));
    assert_eq!(snapshot(&base), expected_base);
    assert_eq!(snapshot(&incoming), original_incoming);
}
