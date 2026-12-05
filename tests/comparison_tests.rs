//! Verifies strict comparison in the CLI with disposable directory trees.
#![deny(missing_docs)]

use std::{fs, process::Command};

/// Checks equal-length text conflicts, identical binary files, and unchanged contents.
#[test]
fn dry_run_shows_identical_and_equal_length_changed_files() {
    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&incoming).unwrap();

    let pairs = [
        (
            "equal.bin",
            &b"\x00\xff\x80"[..],
            &b"\x00\xff\x80"[..],
            "SKIP",
        ),
        ("changed.txt", &b"before"[..], &b"after!"[..], "CONFLICT"),
        (
            "different-size.txt",
            &b"short"[..],
            &b"longer"[..],
            "CONFLICT",
        ),
        ("empty", &b""[..], &b""[..], "SKIP"),
    ];
    for (name, old, new, _) in pairs {
        fs::write(base.join(name), old).unwrap();
        fs::write(incoming.join(name), new).unwrap();
    }

    let output = Command::new(env!("CARGO_BIN_EXE_foldermerge"))
        .args([&base, &incoming])
        .arg("--dry-run")
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert!(output.stderr.is_empty());
    let listing = String::from_utf8(output.stdout).unwrap();
    for (name, old, new, label) in pairs {
        assert!(
            listing
                .lines()
                .any(|line| line.starts_with(label) && line.ends_with(&format!("{name:?}"))),
            "{listing}"
        );
        assert_eq!(fs::read(base.join(name)).unwrap(), old);
        assert_eq!(fs::read(incoming.join(name)).unwrap(), new);
    }
    assert_eq!(fs::read_dir(&base).unwrap().count(), pairs.len());
    assert_eq!(fs::read_dir(&incoming).unwrap().count(), pairs.len());
}

/// Ensures unreadable equal-size files are errors while unequal sizes need no reads.
#[cfg(unix)]
#[test]
fn unreadable_files_report_errors_only_when_contents_are_needed() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&incoming).unwrap();
    fs::write(incoming.join("same-length"), b"aaa").unwrap();
    fs::write(incoming.join("other-length"), b"a").unwrap();

    for name in ["same-length", "other-length"] {
        let path = base.join(name);
        fs::write(&path, b"bbb").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    }
    let denied = fs::File::open(base.join("same-length"))
        .is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied);
    let output = Command::new(env!("CARGO_BIN_EXE_foldermerge"))
        .args([&base, &incoming])
        .arg("--dry-run")
        .output()
        .unwrap();
    if denied {
        assert_eq!(output.status.code(), Some(1));
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains("cannot read file") && error.contains("same-length"),
            "{error}"
        );
        let listing = String::from_utf8(output.stdout).unwrap();
        assert!(
            listing.contains("CONFLICT (changed file): \"other-length\""),
            "{listing}"
        );
        assert!(!listing.contains("same-length"), "{listing}");
    }
}
