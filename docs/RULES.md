# Product specification and research record

Status legend: **Confirmed** = user stated; **Proposed (assumed)** = previous assistant design, not expressly approved; **Illustrative** = examples, not targets. All runtime numbers and tuning defaults must live in one `src/constants.rs` module (manifest/toolchain metadata and benchmark fixture data are exceptions). No performance SLA was set.

## Confirmed

Rust tool; receives base folder and new folder; recursively merges new into base; keeps original files intact unless same-name changed file replacement is permitted; performance matters. Linux target, openSUSE first. Codex primary. Experienced developer, extremely detailed documentation. No explicit first-version exclusions supplied.

## Merge semantics (proposed, assumed unless directly implied above)

Match by relative path, not basename globally. Base-only entries remain; new-only regular files are copied, new-only folders including empty ones created; common directories recurse. Identical same-path files skipped; changed same-path files prompt, refusal preserves base. Incoming tree stays unchanged. This is whole-file replacement, not line merging, move or mirror synchronization. File/directory collision is reported and skipped by default, never recursively removed. Skip symlinks, junction equivalents and special files until policy is decided. No global rollback promised. No timestamp-only inference in default strict mode.

## Comparison and traversal (proposed)

Traverse incoming only, derive relative path via strip_prefix and join to validated base. Never enumerate unrelated base paths. Existence and type checks first, then sizes; unequal size proves difference. Strict: compare equal-size regular files in chunks, stop at first mismatch; handle short reads, EOF, IO errors and concurrent changes. Fast mode: equal size + modification time heuristic, explicitly may miss changes. Hash mode: BLAKE3 after size check, optional feature, no collision-free claim. No persistent cache initially (suggested). Avoid reading full files into RAM. Native OS copy via std::fs::copy where safe; use handle-based alternative if needed for safety. Linux copy_file_range/sendfile/splice and reflinks are research options, not promised APIs. No hardlink-based copy that aliases source. macOS clonefile/fcopyfile and Windows CopyFileEx/CopyFile2 were prior cross-platform research, now outside Linux scope. No Tokio initially; io_uring only if measured need.

## Safety (proposed implementation of preservation rule)

Validate distinct, non-overlapping directory roots before writes. Check path components and destination ancestors, handle non-UTF-8 paths natively. Linux symlink attacks and TOCTOU need explicit design; mere canonicalize/recheck is insufficient against hostile concurrent writers. Prefer directory-handle relative operations/no-follow semantics; fail closed if a required guarantee cannot be provided. Document trusted/quiescent-tree limitation if necessary; no unconditional security claims. Revalidate source and destination identity/state at commit, invalidate stale approvals, and fail safely if changed. Use temporary file in target filesystem; copy, check source stability and copy result, then atomically publish where supported. Additions use atomic no-clobber, replacements only after explicit approval. Never truncate original, delete base-only entries, or remove a directory to resolve type conflict. Handle disk full, denied permission, locked files, case-folded names, deep trees, loops, interrupted copy and errors. Atomic visibility differs from power-loss durability; fsync policy unresolved. Backup optional, name collision policy unresolved. Dry run must not create files/directories/temp files in either tree. Abort stops scheduling new operations; report completed work, no implied rollback. Noninteractive defaults fail closed, never implicitly approve. Preserve file mode/timestamps/ACL/xattrs policy unresolved; never silently promise all metadata.

## Pipeline / performance (proposed)

Scanner -> comparison -> add/identical/conflict -> one prompt coordinator -> bounded execution pool -> report. Workers never prompt. Parents created before children. No thread per file; no unbounded queue or open-file count; reusable buffers. Start sequential for correctness then benchmark Walkdir vs jwalk/custom, Rayon or bounded workers. Prevent deadlocks when prompt blocks or queue fills; do not hold filesystem locks while waiting for input. Batch progress and lazy text diff. Benchmark before claiming improvements. O(N) incoming entry visits rather than O(B+N), ignoring lookup cost.

| Research number | Meaning/status |
|---|---|
| 1,000,000 base / 1,000 incoming | Illustrative scan savings |
| 64–256 KiB | Suggested starting reusable buffer range; default 64 KiB (assumed) |
| HDD 1–2; SATA SSD 2–4; NVMe 4–8; network 4–16 | Suggested worker sweep, not measured; default sequential until tuned |
| 1 GB each; difference in first 64 KB; 2 GB vs 128 KB | Illustrative full hashing vs early exit; units approximate |
| 8 threads | Example CLI override, not default |
| 3 warmups | Example Hyperfine command, not required |
| opt-level 3, thin LTO, codegen-units 1, strip true | Proposed release-profile benchmark candidate, not applied to scaffold |
| target-cpu=native | Local benchmark only, not distributable default |

## CLI milestone (confirmed)

The requested M01 interface accepts two required native paths, `BASE` and `NEW`, stored as `PathBuf`. Clap exposes help, version and `--dry-run`. Normal operation reports that merging is unavailable and fails.

`bytes_to_kib` converts bytes to fractional binary kibibytes for display. Keep the original `u64` byte count for exact comparisons.

## Read-only planning milestone (confirmed)

M02 implements the requested dry-run listing. Following the suggested safety defaults in OPEN_QUESTIONS.md, it requires two existing directories, rejects symlinks in either root path, and rejects equal or nested roots. Unix root validation also checks device and inode identity against the other root's validated path components. Walkdir enumerates only the incoming tree, in discovery order with parents first. Each path maps to the base through its native relative components. The planner streams metadata-based classifications, preserves empty directories as missing-directory records, reports skipped incoming links and special files, and prunes subtrees at destination conflicts or failed lookups.

Conflicts and skips are preview records. Traversal and inspection errors are reported and yield a failed dry run. Independent branches can still be listed. M02 classified regular file candidates from metadata. M03 adds the content comparison described below.

M02 assumes trusted, quiescent trees. Path checks and traversal are separate lookups, so concurrent mutations can make the preview stale or redirect a lookup. Mount points are traversed, and overlap hidden by mounts inside the selected trees is outside the root checks. Directory reads can update access timestamps depending on filesystem policy.

## Strict comparison milestone (confirmed)

M03 compares same-path regular files. Unequal sizes produce `CONFLICT` without reading file contents. Equal sizes use two reusable buffers, initially 64 KiB each as requested for this milestone. The comparison handles fragmented reads and stops after the first differing chunk. It emits `SKIP` only after an exact match and end of file on both sides. Read failures and file changes are reported against the affected path and make the preview incomplete.

On Unix the comparator opens files read-only with final-component no-follow and nonblocking flags. It compares the observed type, size, device, inode, modification time, and status-change time against the open descriptor and checks both paths again before accepting the result. Timestamps help detect changes during comparison. They do not establish content equality. The checks cannot pin parent paths or guarantee a consistent snapshot during concurrent changes. Files in virtual filesystems that produce more or fewer bytes than their reported size yield a comparison error instead of an equality result. Reading may update access times. There is no merge or write stage.

## Additions-only execution milestone

M04 writes on Linux within trusted directory trees. It protects against occupied destination names, and refuses directory ancestry writable by untrusted users. Checked directories must be owned by the effective user or root and cannot be group- or other-writable. Sticky shared directories such as `/tmp` are allowed only above the selected roots, where the ownership checks protect each child on the selected path. A hostile process with the same effective UID, root privileges, or control over the mount namespace is outside this model. Keep the selected roots and their ancestry stable. Handle-relative operations and late identity checks reduce race exposure. A directory can still be moved after the last check by an actor able to rename it.

Root validation rejects overlapping paths and direct inode aliases. Execution resolves both roots without following symlinks and checks their identities against validation. It also rejects same-device roots reached through different mount IDs, as those may be overlapping bind aliases. Beneath either root, directory resolution refuses symlinks and mount crossings. The executor reopens and checks the relevant roots and destination parent before publication. Unsafe or uncheckable branches fail and their dependent additions are skipped.

Directories are created parent first with exclusive `mkdirat`. Files are copied into anonymous `O_TMPFILE` inodes in the destination parent. Open descriptors keep the copy anchored to the verified source and staging inode. The executor checks the copy length and source identity, size, and modification and status-change times before publication. It also reopens the source path safely to detect replacement. Normal reads can update access times. Copy uses the standard library descriptor-based copy path, which can use native Linux offload.

Publication links the completed inode into its final name with `linkat`, which fails if the name already exists. The verified Linux procfs descriptor directory provides access to the open temporary inode without relying on a mutable staging name. A failed staging operation leaves no named temporary file. Unsupported kernel, filesystem, and procfs operations are reported as errors. There is no fallback to a replacement or an in-place write. File and directory additions use owner-only permissions subject to umask. Source ownership, timestamps, and other metadata are outside this milestone's copy policy.

Published files become visible atomically. This milestone does not fsync and provides no power-loss durability guarantee. Directories may be visible while children are added, and completed additions remain after later errors. Dry-run stays read-only. Existing entries, including changed conflicts and type conflicts, are preserved without prompts.

## Interactive replacement milestone

M05 adopts a single serialized decision for each changed regular file, in incoming discovery order. The prompt prints the escaped relative path and both exact byte sizes. Y applies only to the two compared versions for that path. N, an empty line, or an unrecognized answer preserves the base file. Q or EOF stops execution. An incomplete or oversized response also stops execution. A prompt I/O failure stops execution and reports the error. Without terminal input and prompt output, conflicts are reported and skipped while independent additions can continue. Dry-run never asks for approval. There is no bulk approval or prompt for a type conflict.

An approval is bound to the original comparison metadata. After approval, the executor opens both regular files safely and rejects changes in identity, size, or modification history. It takes a nonblocking advisory lock on the approved base inode so concurrent FolderMerge replacements of that inode cannot both validate and proceed under the lock. The base file must have trusted ownership and no group or other write permission. The executor copies to an exclusively created owner-only stage in the checked destination parent, rechecks the copied source and the destination parent and file, and then atomically renames the stage over the approved name. Normal failures clean up the named stage. Abrupt process termination or cleanup errors may leave a stage with the `.foldermerge-` prefix. Replacements use owner-only permissions subject to umask and do not preserve timestamps, ownership, ACLs, or extended attributes.

The Linux rename publishes a complete file atomically without truncating the old inode. It does not implement compare-and-swap on the destination name. An external writer that ignores the advisory lock could change the target after the last check. M04's trusted, stable-tree requirements still apply. The code does not fsync and offers no crash durability. On cancellation or other failure, already completed changes remain in place. Explicit declines and skips without a terminal allow successful completion. Cancellation or execution errors give a failed exit status.

## Reporting and exit policies milestone

M06 counts classification records reported during one incoming traversal. The preview lists planned file and directory additions and pending regular-file approvals. Execution counts only successful publications and directory creations as changes. Identical files, declines, conflicts skipped for lack of a terminal, type conflicts, unsupported entries, and matching directories retain separate counts. The changed-conflicts-skipped subtotal combines declines and unattended conflicts. A failed entry counts once as an error instead of a successful outcome. Setup errors produce a summary with zero entries and one error. Pruned descendants and base-only entries are outside the counts.

Exit status 0 means all available work was processed, including deliberate skips and declines. Status 1 covers operational failures and cancellation. Q and EOF are reported as cancellation without an error count. Prompt I/O failures cancel and count as errors. A report stream failure stops processing and exits 1. Clap uses 2 for invalid arguments and 0 for help and version. Success counts are kept for work completed before a failure or cancellation. They imply neither rollback nor crash durability.

The milestone retains the default terminal-based interactive mode and the existing non-TTY skip policy. It does not adopt `--interactive`, `--skip-existing`, or `--overwrite`. No bulk approval is available.

Paths use native spelling. Case-sensitive filesystems can hold distinct case variants. Additions rely on the destination filesystem's atomic no-clobber operations for occupied names. Before replacing a file, execution also checks the exact stored spelling of each destination component below the base root. It enumerates only those directories on an approved path, stopping at the first exact match per component, so a case-folded lookup alone cannot authorize a differently spelled replacement. If exact spelling cannot be verified, the operation fails and leaves the destination in place.

## Bounded comparison workers milestone

M07 keeps the unbuffered sequential path by default. `--threads` accepts 1–32 in dry-run and write mode. With more than one worker, a private Rayon pool compares consecutive regular-file entries in batches of at most four jobs per worker. A directory, non-regular entry, or traversal error ends the batch. Each active partition reuses one pair of 64 KiB buffers and opens at most two comparison inputs at a time. Job and result slots scale with the configured worker count. Walkdir is limited to ten open directory streams and can buffer unread sibling entries when it closes older streams during deep traversal.

The coordinator receives each batch in incoming discovery order. It handles directory creation, source copying, staging, publication, and all prompts serially. Workers finish the batch before any prompt, with no background queue to drain while waiting. Worker results hold metadata and paths without open file handles. Replacement locks are acquired only after approval. In write mode, later results in a batch are inspected again before use after a possible file addition or conflict prompt. This preserves observed destination semantics, including case aliases and changes while waiting for input. The existing revalidation and no-clobber checks still govern commits.

Cancellation stops consuming results and schedules no more work. Any reads in the current bounded batch have already completed, and completed writes remain in place. Copying and commits remain serial pending measurement. There is no speedup claim.

## Terminal screens and future options (proposed)

The current CLI and deferred features are listed in [Release scope](RELEASE_SCOPE.md). The table below records future proposals.

No graphical screen, art, fixed colors or layout. Prior visual diagrams represented CLI flow only. CLI: `foldermerge <BASE> <NEW> [OPTIONS]`. Help -> scan -> compare -> conflict prompt -> copy/replace -> summary. Use text labels with optional terminal color; quiet non-TTY output. Conflict screen shows relative path, existing and incoming sizes (example 4.2 KB vs 5.8 KB, not fixed). Default N. Actions: Y replace; N skip; A approve all remaining regular-file conflicts; S skip all remaining; K keep both with unique no-clobber name; D view diff then return; Q abort. A is explicit bulk approval, never includes type conflicts. Text diff on demand, binary/large file handling unresolved. Example diff: config.toml [server], port 8080 -> 3000, workers 8 added, host localhost unchanged. No exact colors were agreed.

| Deferred flag | Proposed behavior |
|---|---|
| --interactive | Default permission prompt |
| --overwrite | Explicit opt-in to approve regular replacements, not types |
| --skip-existing | Preserve all existing files |
| --keep-both | Copy conflicting incoming under unique name |
| --compare strict / fast / hash | Exact default / heuristic / BLAKE3 |
| --backup | Backup replaced files |
| --exclude "*.log" | Exclude matching paths |
| --json | Machine-readable report |
| --verbose | Detailed operations |

Resolve conflicting flags with validation; do not silently override policies. M09 defers these options for the initial local release. Report labels ADD, SKIP, CONFLICT, REPLACED; final counts: scanned, copied new, identical, conflicts, replaced, conflicts skipped, errors. Illustrative prior screen: 10,000 scanned, 1,200 added, 8,500 identical, 300 conflicts, 240 replaced, 60 skipped, 0 errors. These are not expected actual run counts. Keep count definitions consistent and report type conflicts/failures separately.

## Example tree (illustrative, no actual files provided)

```
base/                new/                 result/
  src/main.rs          src/main.rs          src/main.rs (compare/prompt)
  src/utils.rs         src/auth.rs          src/utils.rs (preserve)
  config.toml          config.toml          src/auth.rs (add)
  README.md            LICENSE              config.toml (compare/prompt)
                                            README.md (preserve)
                                            LICENSE (add)
```

## Benchmark plan and measurement

M08 uses a script-based equivalent of separate traversal, comparison, and merge benchmarks. It runs the actual release CLI, pins Walkdir as the traversal baseline, and compares worker counts and an alternate buffer built only in scratch. The [benchmark report](BENCHMARKS.md) records the scoped measurements and reproduction instructions.

### Proposed dataset sizes

| Dataset | Files | Size |
|---|---:|---|
| Small project | 1,000 | 1–10 KB |
| Large codebase | 100,000 | 1–100 KB |
| Massive directory | 1,000,000 | 1–4 KB |
| Media | 100 | 100 MB–1 GB |
| Identical | 100,000 | Mixed |
| Mostly changed | 10,000 | Mixed |
| Deep tree | 10,000 | Mixed |

Generate deterministically in disposable fixtures, warn before large disk usage, never generate massive sets by default. Measure elapsed time, CPU, peak RSS, files/s, copy bytes/s, comparison bytes read, filesystem operations, warm/cold caches (record method; no privileged cache dropping without permission). Compare equivalent rsync, rclone, GNU cp behavior; Robocopy historical Windows comparator only. Reset base for each copying run. Criterion microbenchmarks and Hyperfine CLI; perf, strace, flamegraph optional. Example: `hyperfine --warmup 3 'foldermerge ./base ./new --dry-run --compare strict' 'foldermerge ./base ./new --dry-run --compare fast'` with fixtures. Strict vs fast not equivalent correctness. No speedup or throughput claim before measurement.

## Prior roadmap and dependency options

MVP recursive merge, compare, prompt, dry run, errors; reliability atomic staging/backups/path safety; performance bounded parallelism; advanced diff/cache/exclusions/JSON/reflinks/resume; distribution. Safety required before enabling writes, even though earlier roadmap placed some hardening later. Proposed initial crates std::fs, clap, walkdir, rayon, dialoguer, tempfile; optional blake3. Other previously mentioned candidates jwalk, crossbeam-channel, indicatif, similar, thiserror, criterion (not selected; verify versions before adding). Git content comparison, rsync incremental checks, rclone copy and concurrency, GNU cp confirmations are inspirations. Crates.io/GitHub/Homebrew/Scoop/Winget were earlier distribution ideas; Linux packaging now takes priority, no store required.
