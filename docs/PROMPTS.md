# Codex milestones (paste one at a time)

Each prompt is standalone in this repository. Start from the previous reviewed milestone. AGENTS.md is mandatory, RULES.md is the source of product behavior, and OPEN_QUESTIONS.md contains proposed defaults rather than approvals. For each milestone use a separate branch, document all code, run build/test/fmt/clippy/doc checks from AGENTS.md, report actual results and limitations. Do not introduce features from later milestones or touch real user directories. Where scope is undecided, use the conservative suggested default and record it. First milestone is terminal-visible; last is platform packaging.

## 01 — CLI shell

> Read AGENTS.md, docs/RULES.md and docs/OPEN_QUESTIONS.md. On branch milestone/01-cli, replace hello-world with a minimal Rust Clap CLI accepting BASE and NEW and showing --help, --version and --dry-run. Create src/cli.rs, src/constants.rs and tests/cli_tests.rs; keep src/main.rs thin. No filesystem writes or actual merging. If invoked normally, explicitly say merge is not implemented yet and exit nonzero rather than pretending success. Document arguments, native path types and future options without exposing unsupported flags. Add the display unit conversion helper and tests. Use pinned dependencies. Run all AGENTS.md checks and summarize in plain English.
>
> Done when: `cargo run -- --help` displays two folder arguments and dry-run help; running with two sample paths visibly states that merging is not implemented and changes nothing.

## 02 — Safe read-only scanning and plan

> Read AGENTS.md and docs/RULES.md; use conservative defaults from docs/OPEN_QUESTIONS.md. On milestone/02-plan, create src/lib.rs, src/models.rs, src/error.rs, src/engine/{mod,scanner,planner}.rs and tests/merge_tests.rs, tests/safety_tests.rs. Traverse incoming only with Walkdir; validate roots, overlap and native relative paths, refuse unsafe ancestors and skip links/special entries. Classify new files, directories, matching directories, and existing-file candidates/type conflicts. No writes. Preserve empty dirs in plan. Report errors instead of silent skipping. Expose dry-run listing and tests using tempfile. Document race limitations. Run all AGENTS.md checks and report results.
>
> Done when: with disposable base and incoming trees, --dry-run visibly lists missing files and folders, existing candidates and type conflicts, while both trees remain unchanged.

## 03 — Exact comparison

> Read AGENTS.md and docs/RULES.md. On milestone/03-compare, create src/engine/comparator.rs and tests/comparison_tests.rs, update planner/models/constants. Compare regular files by size then reusable chunks, early exit at first difference, handle short reads and errors. Use 64 KiB initial buffer (assumed), centralize it, preserve native paths and report source/destination changes. Strict only; no full-file allocation, timestamps-only shortcut or unconditional hashing. Unit-test empty, same-size changed, identical, binary, large, early/late differences and read errors. Keep read-only. Run all AGENTS.md checks and summarize.
>
> Done when: dry-run labels identical files SKIP and changed same-name files CONFLICT, including equal-length files with different text, without modifying either folder.

## 04 — Safe staged execution for additions

> Read AGENTS.md and safety rules in docs/RULES.md. On milestone/04-additions, create src/filesystem/{mod,copy,atomic,metadata}.rs, src/engine/executor.rs; extend tests/safety_tests.rs and merge_tests.rs. Before enabling any writes, define threat model, no-follow/path containment approach, root overlap checks, no-clobber publication and limitations for concurrent hostile changes; fail closed if unsafe. Stage copy in destination filesystem and clean failed temporary files; create parent directories before children, report errors, keep source and base-only files unchanged. Use OS-native copy where safe, handle errors and changing source. No replacements yet; dry-run never writes. Add failure/race/type conflict tests. Run all AGENTS.md checks and summarize.
>
> Done when: a disposable merge visibly adds a new nested file and empty folder, preserves existing and incoming files, skips changed conflicts, and never clobbers an addition created concurrently.

## 05 — Interactive replacement

> Read AGENTS.md, docs/RULES.md and docs/OPEN_QUESTIONS.md. On milestone/05-conflicts, create src/conflict/{mod,resolver}.rs and tests/conflict_tests.rs; update CLI, executor and atomic module. Serialize permission prompts with path and sizes, Y/N default N, A/S/Q only if adopted and documented; no implicit approvals on EOF/non-TTY. Stage replacement in same filesystem; revalidate approval and source/destination state, do not truncate original, document atomic visibility versus crash durability and any concurrency limits. Never replace type conflicts. Test reject, approve, cancellation, stale approvals, failed copy and unavailable terminal using injected prompt decisions. Run all AGENTS.md checks and summarize.
>
> Done when: answering N preserves the original, answering Y replaces only the approved file, and aborting or losing input never silently authorizes a replacement.

## 06 — Reporting, safety regression and CLI policies

> Read AGENTS.md and docs/RULES.md. On milestone/06-report, create src/report.rs, tests/report_tests.rs and expand safety tests. Implement consistent counts and ADD/SKIP/CONFLICT/REPLACED/errors, exit status and cancellation semantics (record decisions), --interactive and --skip-existing if adopted. --overwrite is only an explicit regular-file bulk approval if implemented; reject incompatible options. Handle permissions, disk-full simulation, symlink ancestors, non-UTF-8 paths and case collisions where relevant. Keep unsupported flags out of help. Do not promise rollback or durability beyond implementation. Document manual examples in README. Run all AGENTS.md checks and summarize.
>
> Done when: a small mixed fixture produces a readable summary whose counts match actual files, with errors and skipped conflicts visibly distinguished and dry-run making no changes.

## 07 — Bounded concurrency

> Read AGENTS.md and docs/RULES.md. On milestone/07-workers, create src/engine/worker_pool.rs and tests/concurrency_tests.rs. Keep sequential baseline, add bounded worker pipeline using Rayon or documented alternative, reusable buffers and --threads override. Bound pending work and file descriptors, maintain parent-before-child ordering, one prompt coordinator, cancellation and safe commit semantics. Avoid queue/prompt deadlocks; do not hold locks while awaiting user input. Centralize tuning defaults. Compare sequential/parallel output and safety under stress; no performance claim without evidence. Run all AGENTS.md checks and summarize.
>
> Done when: disposable runs with --threads 1 and --threads 8 produce equivalent results and readable prompts without overlapping or hanging.

## 08 — Benchmarks and measured optimization

> Read AGENTS.md and benchmark rules in docs/RULES.md. On milestone/08-benchmarks, create benches/traversal.rs, benches/comparison.rs, benches/merge.rs or an explicitly documented equivalent harness, scripts/benchmark.sh and docs/BENCHMARKS.md. Verify versions before adding Criterion or external tools. Generate deterministic disposable fixture sets; massive workloads opt-in with disk warning. Measure actual elapsed time, CPU/RSS, throughput, read bytes where feasible; reset base for each copy, record hardware/filesystem/cache and equivalent rsync/rclone/cp policies. Compare worker counts and buffer sizes, Walkdir baseline before considering jwalk, native copy/reflink only if safe. Record missing tools/measurements, never fabricate. Run all AGENTS.md checks and summarize.
>
> Done when: a small benchmark runs locally and prints measured results for sequential and concurrent variants, with a report explaining setup and no invented speedups.

## 09 — Optional scope and release hardening

> Read AGENTS.md, docs/RULES.md and docs/OPEN_QUESTIONS.md. On milestone/09-hardening, create docs/RELEASE_SCOPE.md, tests/end_to_end.rs, and only create feature modules if scope is explicitly approved. Review proposed fast/hash comparison (BLAKE3 optional feature), backup, keep-both, text diff, JSON, exclusion, cache, reflinks and resume. Default defer unresolved optional features; do not silently expand scope. Ensure documented supported flags match actual behavior, review failure paths, lint docs and dependency licences. Verify all preservation rules and update README. Run all AGENTS.md checks and summarize.
>
> Done when: help and release scope list exactly what works, what is deferred, and a disposable end-to-end merge passes with original-only files intact.

## 10 — openSUSE release build

> Read AGENTS.md, README.md and docs/RELEASE_SCOPE.md. On milestone/10-linux-release, create docs/RELEASE.md and scripts/package-linux.sh. Build native release on openSUSE with committed Cargo.lock, verify version, CLI help and disposable end-to-end smoke test. Record OS edition, architecture, filesystem, rustc/Cargo and dependencies, checksums and dynamic library requirements; avoid target-cpu=native for broadly distributed binaries. Document other Linux installation paths and untested targets. RPM packaging optional pending decision; no store or publish until licence and permission resolved. Do not claim openSUSE tested if host differs. Run all AGENTS.md checks and summarize.
>
> Done when: on openSUSE, the release binary runs `--help` and merges a disposable example safely; the release notes specify exactly what was tested and where to find the binary and checksum.

## Two-agent workflow

Codex builds on the milestone branch. A separate Codex session (or Claude Code using CLAUDE.md) reviews the diff against AGENTS.md and RULES.md, focusing on unauthorized overwrites, path races, error handling, test coverage, performance evidence and documentation. Reviewer should report findings before editing; builder fixes and reruns checks. Human reviews the visible Done when result, then merges and starts the next branch. Never have two agents edit the same working tree concurrently; use separate worktrees if needed.
