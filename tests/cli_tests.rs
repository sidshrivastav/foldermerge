//! Exercises the compiled CLI with disposable folders and checks display units.
#![deny(missing_docs)]

use std::process::Command;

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

/// Confirms unadopted execution policies are neither advertised nor accepted.
#[test]
fn unsupported_policies_are_rejected_and_absent_from_help() {
    let help = foldermerge().arg("--help").output().unwrap();
    let help = String::from_utf8(help.stdout).unwrap();
    for flag in ["--interactive", "--skip-existing", "--overwrite"] {
        assert!(!help.contains(flag));
        let output = foldermerge().args(["base", "new", flag]).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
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

/// Checks that a native Linux path containing invalid UTF-8 reaches the CLI.
#[cfg(unix)]
#[test]
fn paths_can_contain_non_utf8_bytes() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let output = foldermerge()
        .arg(OsStr::from_bytes(b"base-\xff"))
        .arg(OsStr::from_bytes(b"new-\xfe"))
        .arg("--dry-run")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("cannot inspect")
    );
}

/// Checks that the display conversion preserves exact binary fractions.
#[test]
fn bytes_convert_to_fractional_kibibytes() {
    for (bytes, kibibytes) in [(0, 0.0), (1, 1.0 / 1024.0), (1024, 1.0), (1536, 1.5)] {
        assert_eq!(bytes_to_kib(bytes), kibibytes);
    }
}
