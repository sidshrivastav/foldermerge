# Open questions

All defaults below are suggestions (assumed), not confirmed user requirements. Record adopted choices and rationale in RULES.md. Do not block conservative milestones on nonessential questions.

| Unresolved | Suggested default |
|---|---|
| Project name / version / licence | foldermerge 0.1.0; private until licence chosen |
| CLI vs GUI | CLI only as previously researched |
| openSUSE release, CPU, filesystem | Test installed openSUSE version and native CPU; include Btrfs if available; record details |
| Missing base directory | Require both existing dirs |
| First release exclusions | Core strict merge, dry-run, safety, prompts, benchmark; defer cache, diff, backup, hash/fast modes, keep-both, JSON, exclude, resume, reflinks unless explicitly selected; no GUI |
| Approval scope | Per file default N; optional explicit bulk approval regular files only |
| No TTY | Fail closed or skip with reported conflict; never overwrite without explicit flag |
| Path races / adversarial trees | Handle-relative no-follow operations, otherwise restrict to trusted quiescent trees and report limitation |
| Concurrent mutations | Reject stale plans/approvals, no promise of atomic compare-and-swap from plain rename |
| Metadata | Preserve source permission bits where safe, not ownership/special bits by default; document timestamp/ACL/xattr limitations |
| Durability | Atomic visibility mandatory, fsync mode considered separately |
| Symlinks, mounts, hardlinks, special files | Skip links and special files, decide mount boundary policy; copy bytes not hardlink aliases |
| Type conflicts | Skip and report; no automatic destructive replacement |
| Keep-both naming / backup placement | Unique no-clobber suffix; backup outside input trees if enabled; document retention |
| Error policy / exit codes | Continue independent safe operations; nonzero for failures; define cancellation/conflict codes before release |
| Prompt ordering | Single coordinator, deterministic path order if cost acceptable; otherwise documented discovery order |
| Queue size / max descriptors / worker default | Bounded, benchmark-driven; sequential baseline; central constants |
| Fast/hash modes | Strict default; opt-in warning on heuristic; BLAKE3 optional, no cache at first |
| Text diff limits / encodings | On-demand UTF-8 only, capped size to be measured |
| Exclusion semantics | If added, document relative path glob syntax and directory pruning |
| Report schema / colors | Plain labels, optional TTY colors, JSON later with versioned schema |
| Benchmark targets | No numerical SLA; publish actual results and equivalent workloads |
| Packaging | Native Linux release binary first, RPM later if desired; no publishing until licence chosen |
| Dependencies | Six verified starter crates are proposed; add others only with evidence |
| Documentation lint coverage | Clippy private item lint plus manual review or additional checker for uncovered fields/local items |
