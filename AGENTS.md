# Agent rulebook

## Product in five lines

1. Merge an incoming directory recursively into an existing base directory.
2. Preserve base-only files and the incoming directory; add missing entries.
3. Detect identical files and skip them; ask before replacing changed same-path files.
4. Prioritize safe, efficient local filesystem operations and bounded memory.
5. Deliver a native Rust CLI on openSUSE first, then other Linux distributions.

## Authority and workflow

User-confirmed requirements outrank proposals. RULES.md labels proposals and illustrative numbers; OPEN_QUESTIONS.md lists suggested defaults, not approvals. For an unresolved safety choice, use the conservative non-destructive default and document it; for other choices record the assumption in the milestone summary. No feature code exists yet. Codex is primary. CLAUDE.md is an alias only. One milestone per branch, no unrelated refactors, no new dependencies without a written justification/version/source. Never test on real user files. Never run destructive shell commands outside disposable fixtures. No publishing or system installation without permission.

## Toolchain and commands

Rust/Cargo 1.100.1, Rust edition 2024 (assumed), rustfmt and Clippy from the pinned toolchain. Dependency versions are pinned in Cargo.toml and sourced in docs/SOURCES.md. System prerequisites and first build are in README.md. Run these from the repository root; after first Cargo.lock exists, add --locked to Cargo build/test/clippy/doc/run commands as appropriate.

```sh
cargo build
cargo test --all-targets --all-features
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings -W clippy::missing_docs_in_private_items
RUSTDOCFLAGS='-D warnings' cargo doc --no-deps --document-private-items --all-features
cargo run
cargo build --release --locked
```

After M01: `cargo run -- --help`. After M02: `cargo run -- /tmp/example-base /tmp/example-new --dry-run` only with prepared fixtures. After benchmarks exist: `cargo bench` (if harness added). Report actual commands, exit results and anything not run.

## Hard rules

No deletion of base-only data, no modifications to incoming tree, no unauthorized overwrite, no silent error-as-identical. Use exact comparison by default (proposed). Do not follow symlinks or special files by default; reject overlapping roots and unsafe destination ancestors. Never truncate a destination in place. Stage files in destination filesystem, commit with no-clobber for additions and revalidate approved replacements. Do not claim race-free security or crash durability without tests and a suitable implementation. Explicitly distinguish atomic visibility from fsync durability. See RULES.md.

## Units / UI / assets

No visual coordinate system, drawing layers, anchors, fonts, fixed resolution or scaling apply: CLI only (assumed from research). Paths are native Path/OsStr values, not UTF-8 strings. Relative source paths map into base; no absolute or parent escape. Bytes use u64, durations use Duration; KiB = 1024 bytes. Proposed conversion helper `bytes_to_kib` in `src/constants.rs` for display only; preserve raw byte counts for comparison. Implement later, not in scaffold. All tuning constants belong there. Text UI order: scan/plan, serialized prompts, execution messages, summary; no overlapping prompts. Colour optional, never sole status signal; no fixed palette was approved.

| Path | Purpose |
|---|---|
| assets/README.md | Inventory; no actual media or datasets supplied |
| docs/RULES.md | Product rules, examples, numbers and proposed CLI |
| docs/PROMPTS.md | Ordered agent instructions |
| docs/OPEN_QUESTIONS.md | Decisions awaiting confirmation |
| docs/MISSING_ASSETS.md | Missing assets and test data |
| docs/SOURCES.md | Version and technical research references |
| docs/BUILD_STATUS.md | Actual scaffold verification |
| Cargo.toml / rust-toolchain.toml | Dependencies and pinned compiler |
| src/main.rs | Hello-world only at delivery |
| tests/ (planned) | Generated temporary fixtures; never external absolute asset paths |
| benches/ (planned) | Generated workload definitions and benchmark harness |

## Planned code layout

`src/main.rs` is thin CLI entry; `src/lib.rs` exposes engine; `cli.rs`, `constants.rs`, `models.rs`, `error.rs`, `report.rs`; `engine/{mod,scanner,comparator,planner,executor,worker_pool}.rs`; `conflict/{mod,resolver,diff}.rs`; `filesystem/{mod,copy,atomic,metadata}.rs`. Create modules only when needed. Keep pure decisions independent of IO, CLI and Rayon; inject filesystem and prompt boundaries where useful. Unit-test pure logic, integration-test actual filesystem in tempfile directories. Planned tests: merge_tests, conflict_tests, safety_tests; planned benches: traversal, comparison, merge.

## Documentation standard: experienced, extremely documented

Every Rust file has a module-level explanation; every type, field, enum variant, function, method and nontrivial constant (including private items) has plain-English documentation covering purpose, when called, inputs, outputs, applicable rule, side effects, errors, invariants and safety/concurrency where relevant. Explain why in step comments for tricky algorithms, races and error paths. Document limitations rather than promising guarantees. Keep docs synchronized with code. Use `#![deny(missing_docs)]` in each crate root and the Clippy private-item documentation lint above; check lint availability and coverage, add a documented enforcement check if gaps remain (e.g. local functions or fields). Rustdoc alone does not enforce private docs. Do not silence lints to evade documentation. Update README and rules if decisions change, with provenance. Every task ends with a plain-English summary, affected files, checks, assumptions, limitations and manual verification steps.
