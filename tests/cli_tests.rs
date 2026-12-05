//! Exercises the compiled CLI with disposable folders and checks display units.
#![deny(missing_docs)]

use std::{fs, process::Command};

use foldermerge::constants::bytes_to_kib;

/// Creates a command for the executable built by Cargo for this test suite.
fn foldermerge() -> Command {
    Command::new(env!("CARGO_BIN_EXE_foldermerge"))
}

/// Checks that help describes both folder arguments and the preview option.
#[test]
fn help_lists_folders_and_dry_run() {
    let output = foldermerge().arg("--help").output().unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    for text in ["<BASE>", "<NEW>", "--dry-run", "without writing files"] {
        assert!(help.contains(text), "{help}");
    }
}

/// Checks that the version comes from the package manifest.
#[test]
fn version_matches_package() {
    let output = foldermerge().arg("--version").output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim_end(),
        concat!("foldermerge ", env!("CARGO_PKG_VERSION"))
    );
}

/// Checks that either missing folder and an unsupported flag produce parse errors.
#[test]
fn invalid_arguments_fail() {
    for arguments in [&[][..], &["base"][..], &["base", "new", "--overwrite"][..]] {
        let output = foldermerge().args(arguments).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8(output.stderr).unwrap().contains("error:"));
    }
}

/// Checks that normal mode reports failure and preserves both folders.
#[test]
fn unavailable_merge_leaves_both_folders_unchanged() {
    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base folder");
    let new = fixture.path().join("new folder");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&new).unwrap();
    fs::write(base.join("base.txt"), b"base data").unwrap();
    fs::write(new.join("new.txt"), b"incoming data").unwrap();

    let output = foldermerge().args([&base, &new]).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("Merging is not implemented yet.")
    );
    assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
    assert_eq!(fs::read_dir(&new).unwrap().count(), 1);
    assert_eq!(fs::read(base.join("base.txt")).unwrap(), b"base data");
    assert_eq!(fs::read(new.join("new.txt")).unwrap(), b"incoming data");
}

/// Checks that a native Linux path containing invalid UTF-8 reaches the CLI.
#[cfg(unix)]
#[test]
fn paths_can_contain_non_utf8_bytes() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let output = foldermerge()
        .arg(OsStr::from_bytes(b"base-\xff"))
        .arg(OsStr::from_bytes(b"new-\xfe"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("Merging is not implemented yet.")
    );
}

/// Checks that the display conversion preserves exact binary fractions.
#[test]
fn bytes_convert_to_fractional_kibibytes() {
    for (bytes, kibibytes) in [(0, 0.0), (1, 1.0 / 1024.0), (1024, 1.0), (1536, 1.5)] {
        assert_eq!(bytes_to_kib(bytes), kibibytes);
    }
}
