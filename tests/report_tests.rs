//! Verifies reporting totals, cancellation, output failures, and actual tree outcomes.
#![deny(missing_docs)]

use std::{
    cell::Cell,
    io::{self, Write},
    path::PathBuf,
};

use foldermerge::{
    error::PlanError,
    models::{Classification, PlanEntry},
    report::{ReportMode, RunStatus, write_report},
};

/// Builds an entry used by the reporter's stream-only tests.
fn record(name: &str, classification: Classification) -> Result<PlanEntry, PlanError> {
    Ok(PlanEntry {
        relative_path: PathBuf::from(name),
        classification,
    })
}

/// Confirms cancellation preserves prior counts and stops consuming later records.
#[test]
fn cancellation_is_distinct_from_errors_and_stops_consumption() {
    for broken_prompt in [false, true] {
        let calls = Cell::new(0);
        let records = [
            record("added", Classification::AddedFile),
            Err(PlanError::Cancelled {
                path: PathBuf::from("changed"),
                source: broken_prompt.then(|| io::Error::other("lost terminal")),
            }),
            record("later", Classification::AddedFile),
        ]
        .into_iter()
        .inspect(|_| calls.set(calls.get() + 1));
        let mut output = Vec::new();
        let mut diagnostics = Vec::new();
        let status = write_report(
            ReportMode::Merge,
            Ok(records),
            &mut output,
            &mut diagnostics,
        )
        .unwrap();
        assert_eq!(status, RunStatus::Cancelled);
        assert_eq!(calls.get(), 2);
        let output = String::from_utf8(output).unwrap();
        let diagnostic = String::from_utf8(diagnostics).unwrap();
        assert!(output.contains("Merge cancelled."));
        assert!(output.contains("Files added: 1"));
        let errors = u8::from(broken_prompt);
        assert!(
            output
                .lines()
                .any(|line| line.trim() == format!("Errors: {errors}")),
            "{output}"
        );
        assert!(diagnostic.contains("CANCELLED:"));
        assert_eq!(diagnostic.contains("lost terminal"), broken_prompt);
        assert!(!output.contains("later"));
    }
}

/// A writer that simulates losing the report stream during its first record.
struct ClosedOutput;

impl Write for ClosedOutput {
    /// Fails any attempt to print a record.
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::BrokenPipe.into())
    }

    /// Has no buffered data.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Stops pulling records after failing to write a result.
#[test]
fn output_failure_stops_processing() {
    let calls = Cell::new(0);
    let records = [
        record("first", Classification::AddedFile),
        record("second", Classification::AddedFile),
    ]
    .into_iter()
    .inspect(|_| calls.set(calls.get() + 1));
    let error = write_report(
        ReportMode::Merge,
        Ok(records),
        &mut ClosedOutput,
        &mut Vec::new(),
    )
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(calls.get(), 1);
}

/// Logs setup errors separately and presents an empty summary.
#[test]
fn setup_failure_has_no_entries_and_one_error() {
    let setup = Err::<std::iter::Empty<_>, _>(PlanError::UnsafeRoot("bad".into()));
    let mut output = Vec::new();
    let mut diagnostics = Vec::new();
    let status = write_report(ReportMode::DryRun, setup, &mut output, &mut diagnostics).unwrap();
    assert_eq!(status, RunStatus::Failed);
    let output = String::from_utf8(output).unwrap();
    let diagnostic = String::from_utf8(diagnostics).unwrap();
    assert!(output.contains("Dry run incomplete."));
    assert!(output.contains("Entries reported: 0"));
    assert!(output.contains("Errors: 1"));
    assert!(diagnostic.starts_with("ERROR: unsafe directory component"));
}

/// Checks the CLI preview and injected merge against one mixed filesystem fixture.
#[cfg(target_os = "linux")]
#[test]
fn mixed_fixture_reports_actual_changes_and_distinct_skips_and_errors() {
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
        path::Path,
        process::Command,
    };

    use foldermerge::{conflict::Decision, engine::merge_with_conflicts};

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    for root in [&base, &incoming] {
        fs::create_dir_all(root.join("shared")).unwrap();
        fs::create_dir_all(root.join("unsafe")).unwrap();
        fs::write(root.join("identical"), b"same").unwrap();
    }
    fs::set_permissions(base.join("unsafe"), fs::Permissions::from_mode(0o777)).unwrap();
    for name in ["approve", "decline", "unattended"] {
        fs::write(base.join(name), b"original").unwrap();
        fs::write(incoming.join(name), b"incoming").unwrap();
    }
    fs::write(base.join("blocked"), b"base file").unwrap();
    fs::create_dir_all(incoming.join("blocked")).unwrap();
    fs::create_dir_all(incoming.join("empty")).unwrap();
    fs::write(incoming.join("shared/added"), b"addition").unwrap();
    fs::write(incoming.join("unsafe/failure"), b"rejected write").unwrap();
    symlink("identical", incoming.join("link")).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_foldermerge"))
        .args([&base, &incoming])
        .arg("--dry-run")
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let preview = String::from_utf8(output.stdout).unwrap();
    for expected in [
        "Entries reported: 11",
        "Planned file additions: 2",
        "Planned directory additions: 1",
        "Changed files awaiting approval: 3",
        "Identical files skipped: 1",
        "Type conflicts skipped: 1",
        "Unsupported entries skipped: 1",
        "Matching directories: 2",
        "Errors: 0",
    ] {
        assert!(
            preview.lines().any(|line| line.trim() == expected),
            "{preview}"
        );
    }
    assert!(!base.join("shared/added").exists());
    assert!(!base.join("empty").exists());
    assert_eq!(fs::read(base.join("approve")).unwrap(), b"original");

    let mut output = Vec::new();
    let mut diagnostics = Vec::new();
    let records = merge_with_conflicts(&base, &incoming, |conflict| {
        Ok(match conflict.relative_path.to_str().unwrap() {
            "approve" => Decision::Approve,
            "decline" => Decision::Reject,
            "unattended" => Decision::Unavailable,
            unexpected => panic!("unexpected conflict {unexpected}"),
        })
    });
    assert_eq!(
        write_report(ReportMode::Merge, records, &mut output, &mut diagnostics).unwrap(),
        RunStatus::Failed
    );
    let listing = String::from_utf8(output).unwrap();
    for expected in [
        "Entries reported: 10",
        "Files added: 1",
        "Directories added: 1",
        "Files replaced: 1",
        "Changed conflicts skipped: 2 (declined: 1, no terminal: 1)",
        "Identical files skipped: 1",
        "Type conflicts skipped: 1",
        "Unsupported entries skipped: 1",
        "Matching directories: 2",
        "Errors: 1",
    ] {
        assert!(
            listing.lines().any(|line| line.trim() == expected),
            "{listing}"
        );
    }
    let diagnostics = String::from_utf8(diagnostics).unwrap();
    assert!(
        diagnostics.contains("ERROR:") && diagnostics.contains("unsafe/failure"),
        "{diagnostics}"
    );
    assert_eq!(fs::read(base.join("shared/added")).unwrap(), b"addition");
    assert_eq!(fs::read_dir(base.join("empty")).unwrap().count(), 0);
    assert_eq!(fs::read(base.join("approve")).unwrap(), b"incoming");
    for name in ["decline", "unattended"] {
        assert_eq!(fs::read(base.join(name)).unwrap(), b"original");
        assert_eq!(fs::read(incoming.join(name)).unwrap(), b"incoming");
    }
    assert_eq!(fs::read(base.join("blocked")).unwrap(), b"base file");
    assert!(!base.join("unsafe/failure").exists());
    assert!(!base.join("link").exists());
    assert!(incoming.join(Path::new("link")).is_symlink());
}
