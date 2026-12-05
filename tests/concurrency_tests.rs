//! Compares worker counts with mixed trees, serialized prompts, and filesystem races.
#![deny(missing_docs)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use foldermerge::constants::{MAX_WORKER_THREADS, SEQUENTIAL_THREADS};

/// Multiple workers to compare with the baseline in disposable fixtures.
const PARALLEL_THREADS: u16 = 8;

/// Creates a mixed incoming tree large enough to span multiple comparison windows.
fn populate_incoming(root: &Path) {
    fs::create_dir_all(root.join("nested/empty")).unwrap();
    fs::write(root.join("nested/added"), b"copy this").unwrap();
    fs::write(root.join("blocked"), b"type conflict").unwrap();
    for index in 0..98 {
        let data = vec![index; 132_001];
        fs::write(root.join(format!("pair-{index:03}")), data).unwrap();
    }
}

/// Creates the same base contents for each worker count.
fn populate_base(root: &Path) {
    fs::create_dir_all(root.join("blocked")).unwrap();
    fs::write(root.join("base-only"), b"preserve this").unwrap();
    for index in 0..98 {
        let mut data = vec![index; 132_001];
        if index % 3 != 0 {
            data[132_000] = index ^ 0xff;
        }
        fs::write(root.join(format!("pair-{index:03}")), data).unwrap();
    }
}

/// Captures all fixture paths and bytes so tests detect unintended writes.
fn snapshot(root: &Path) -> std::collections::BTreeMap<PathBuf, Option<Vec<u8>>> {
    walkdir::WalkDir::new(root)
        .min_depth(1)
        .into_iter()
        .map(|entry| {
            let entry = entry.unwrap();
            let file = entry
                .file_type()
                .is_file()
                .then(|| fs::read(entry.path()).unwrap());
            (entry.path().strip_prefix(root).unwrap().to_owned(), file)
        })
        .collect()
}

/// Compares complete dry-run output and verifies that parallel reads leave both trees intact.
#[test]
fn dry_run_records_match_at_one_and_eight_workers() {
    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    populate_incoming(&incoming);
    populate_base(&base);
    let before = (snapshot(&base), snapshot(&incoming));

    let outputs = [SEQUENTIAL_THREADS, PARALLEL_THREADS].map(|threads| {
        let output = Command::new(env!("CARGO_BIN_EXE_foldermerge"))
            .args([&base, &incoming])
            .args(["--dry-run", "--threads", &threads.to_string()])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.stderr.is_empty());
        output.stdout
    });
    assert_eq!(outputs[0], outputs[1]);
    let listing = String::from_utf8_lossy(&outputs[0]);
    assert!(listing.contains("Changed files awaiting approval: 65"));
    assert!(listing.contains("Identical files skipped: 33"));
    assert_eq!((snapshot(&base), snapshot(&incoming)), before);
}

/// Checks that invalid worker counts fail argument parsing before filesystem access.
#[test]
fn cli_rejects_invalid_thread_counts() {
    for count in [
        String::from("0"),
        (MAX_WORKER_THREADS + 1).to_string(),
        String::from("many"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_foldermerge"))
            .args(["unused-base", "unused-incoming", "--threads", &count])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
}

/// Verifies identical reports, trees, and coordinator-only prompts under mixed workloads.
#[cfg(target_os = "linux")]
#[test]
fn parallel_merge_keeps_the_same_prompt_and_commit_order() {
    use foldermerge::{
        conflict::resolve,
        engine::merge_with_threads,
        report::{ReportMode, RunStatus, write_report},
    };

    let fixture = tempfile::tempdir().unwrap();
    let incoming = fixture.path().join("incoming");
    populate_incoming(&incoming);
    let original = snapshot(&incoming);
    let coordinator = std::thread::current().id();

    let results = [SEQUENTIAL_THREADS, PARALLEL_THREADS].map(|threads| {
        let base = fixture.path().join(format!("base-{threads}"));
        populate_base(&base);
        let mut prompts = Vec::new();
        let records = merge_with_threads(&base, &incoming, threads, |conflict| {
            assert_eq!(std::thread::current().id(), coordinator);
            let mut rendered = Vec::new();
            let mut answer = if prompts.len() % 2 == 0 {
                &b"Y\n"[..]
            } else {
                &b"N\n"[..]
            };
            let decision = resolve(conflict, true, &mut answer, &mut rendered)?;
            prompts.push(rendered);
            Ok(decision)
        });
        let mut output = Vec::new();
        let mut diagnostics = Vec::new();
        assert_eq!(
            write_report(ReportMode::Merge, records, &mut output, &mut diagnostics).unwrap(),
            RunStatus::Complete
        );
        assert!(diagnostics.is_empty());
        assert_eq!(prompts.len(), 65);
        assert!(
            prompts
                .iter()
                .all(|prompt| prompt.starts_with(b"Replace ") && prompt.ends_with(b"[y/N/q] "))
        );
        let listing = String::from_utf8_lossy(&output);
        assert!(listing.contains("Files replaced: 33"));
        assert!(listing.contains("Changed conflicts skipped: 32 (declined: 32, no terminal: 0)"));
        assert!(
            listing.find("ADD DIRECTORY: \"nested\"").unwrap()
                < listing.find("ADD FILE: \"nested/added\"").unwrap()
        );
        assert_eq!(fs::read(base.join("nested/added")).unwrap(), b"copy this");
        assert_eq!(fs::read(base.join("base-only")).unwrap(), b"preserve this");
        assert!(base.join("nested/empty").is_dir());
        assert!(base.join("blocked").is_dir());
        (output, prompts, snapshot(&base))
    });
    assert_eq!(results[0], results[1]);
    assert_eq!(snapshot(&incoming), original);
}

/// Rechecks prefetched outcomes after a callback changes a later conflict.
#[cfg(target_os = "linux")]
#[test]
fn conflict_decision_invalidates_remaining_parallel_results() {
    use foldermerge::{
        conflict::Decision,
        engine::{merge_with_threads, plan_merge},
        models::Classification,
    };

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&incoming).unwrap();
    for path in ["one", "two"] {
        fs::write(base.join(path), b"original").unwrap();
        fs::write(incoming.join(path), b"changed").unwrap();
    }
    let order = plan_merge(&base, &incoming)
        .unwrap()
        .map(|entry| entry.unwrap().relative_path)
        .collect::<Vec<_>>();
    let mut calls = 0;
    let results = merge_with_threads(&base, &incoming, PARALLEL_THREADS, |conflict| {
        calls += 1;
        assert_eq!(conflict.relative_path, order[0]);
        fs::write(base.join(&order[1]), b"changed").unwrap();
        Ok(Decision::Reject)
    })
    .unwrap()
    .collect::<Result<Vec<_>, _>>()
    .unwrap();
    assert_eq!(calls, 1);
    assert_eq!(
        results[0].classification,
        Classification::RejectedReplacement
    );
    assert_eq!(results[1].classification, Classification::IdenticalFile);
}

/// Cancels with a full comparison window and confirms no later approval or write.
#[cfg(target_os = "linux")]
#[test]
fn cancellation_stops_after_first_prompt_with_parallel_work_pending() {
    use foldermerge::{conflict::Decision, engine::merge_with_threads, error::PlanError};

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&incoming).unwrap();
    for index in 0..97 {
        let name = index.to_string();
        fs::write(base.join(&name), b"old").unwrap();
        fs::write(incoming.join(&name), b"new").unwrap();
    }
    let before = (snapshot(&base), snapshot(&incoming));
    let mut prompts = 0;
    let mut records = merge_with_threads(&base, &incoming, PARALLEL_THREADS, |_| {
        prompts += 1;
        Ok(Decision::Cancel)
    })
    .unwrap();
    assert!(matches!(
        records.next(),
        Some(Err(PlanError::Cancelled { .. }))
    ));
    assert!(records.next().is_none());
    drop(records);
    assert_eq!(prompts, 1);
    assert_eq!((snapshot(&base), snapshot(&incoming)), before);
}

/// Confirms a concurrent destination creation still wins over a parallel merge.
#[cfg(target_os = "linux")]
#[test]
fn competing_creation_remains_no_clobber_with_workers_enabled() {
    use foldermerge::{
        conflict::Decision, engine::merge_with_threads, error::PlanError, models::Classification,
    };

    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().join("base");
    let incoming = fixture.path().join("incoming");
    fs::create_dir(&base).unwrap();
    fs::create_dir_all(incoming.join("new-parent")).unwrap();
    fs::write(incoming.join("new-parent/contested"), b"incoming").unwrap();

    let mut results = merge_with_threads(&base, &incoming, PARALLEL_THREADS, |_| {
        Ok(Decision::Unavailable)
    })
    .unwrap();
    assert_eq!(
        results.next().unwrap().unwrap().classification,
        Classification::AddedDirectory
    );
    fs::write(base.join("new-parent/contested"), b"keep the winner").unwrap();
    assert!(
        matches!(results.next(), Some(Err(PlanError::Execute { source, .. })) if source.kind() == std::io::ErrorKind::AlreadyExists)
    );
    assert!(results.next().is_none());
    assert_eq!(
        fs::read(base.join("new-parent/contested")).unwrap(),
        b"keep the winner"
    );
}
