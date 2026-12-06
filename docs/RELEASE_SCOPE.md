# FolderMerge 0.1.0 release scope

Milestone 09 fixes the initial local release scope. The build target is native Linux, with openSUSE Tumbleweed on x86-64 verified first. Publishing a packaged build is a separate release task that requires maintainer approval.

## Supported command line

```text
foldermerge [OPTIONS] <BASE> <NEW>
```

Both arguments are required for a merge or preview and must be existing, non-overlapping directories. `BASE` is the destination. `NEW` supplies incoming entries. Paths use native filesystem names, including Linux names with non-UTF-8 bytes.

| Option | Behavior |
|---|---|
| `--dry-run` | Lists planned additions, skips, and conflicts. It performs no writes and requests no approval. |
| `--threads N` | Sets the comparison worker count to an integer from 1 to 32, with a default of 1. Traversal, prompts, staging, and commits stay ordered. |
| `-h`, `--help` | Shows the command, arguments, and supported options. |
| `-V`, `--version` | Prints the package version. |

Matching relative paths are compared strictly by size and bytes. A merge adds missing regular files and directories, including empty directories, while retaining base-only entries. Identical pairs are skipped. A changed regular file prompts only when standard input and standard error are terminals. The prompt displays the path and exact byte sizes. `Y` approves that pair, Enter or `N` preserves the original, and `Q` or EOF cancels. With redirected input or diagnostics, changed files are reported and preserved. Type conflicts are preserved, and incoming symlinks and special entries are skipped.

| Exit status | Meaning |
|---|---|
| `0` | Work completed, including deliberately skipped entries, or help or version was displayed. |
| `1` | Setup, scanning, comparison, execution, or output failed, or the merge was cancelled. Completed writes stay in place. |
| `2` | Clap rejected the command line. |

## Preservation and failure behavior

| Situation | Behavior |
|---|---|
| Overlapping roots or symlink root ancestors | Fail root validation before starting a merge. |
| Unsafe writable ancestry, substituted paths, or mount crossings beneath a root | Write operations refuse unsafe paths. Independent safe operations can still complete after a per-entry error. |
| Destination name becomes occupied during an addition | Publication fails exclusively. The competing entry survives, and a competing directory receives no dependent additions from that branch. |
| Permission, read, staging, lock, disk-space, or publication error | Report the error and exit 1. Failed comparisons provide no equality result. Failed copies do not publish partial contents. |
| Approval becomes stale | File identity, size, modification history, and stored destination spelling are checked again. Observable changes invalidate the approval. |
| Stage or process is interrupted | Anonymous addition stages have no name to leak. A failed replacement is cleaned up on normal error paths. Abrupt termination or cleanup errors can leave a named `.foldermerge-` stage. |
| Prompt read or output fails | Stop requesting decisions and leave the current conflict untouched. Ordinary diagnostics or report output failure also stops further execution. |
| Case variants and special entries | Use native names. A case-folded lookup cannot authorize replacing an entry with a different stored spelling. Links and special entries are outside the copy policy. |

Write mode requires Linux descriptor-relative no-follow resolution, procfs, and destination support for anonymous staging and exclusive linking. Keep the selected trees stable. Approvals use advisory locking and late checks, while external writers that ignore the lock can race the final rename. Atomic visibility covers individual published files. There is no transaction rollback or fsync durability guarantee. A dry run can propose an action that fails safety or permission checks during execution. Read access can update access times. New and replaced files use owner-only permissions subject to umask. Metadata preservation and privileged filesystem layouts are outside this release scope.

## Deferred capabilities

| Proposal | M09 decision |
|---|---|
| Fast comparison | Defer. A size and timestamp shortcut would weaken strict equality. |
| BLAKE3 hash comparison | Defer. The existing pinned optional Cargo dependency can be built, but exposes no comparison mode and is unused by the CLI. |
| Backup and keep-both | Defer until placement, names, no-clobber behavior, and retention are specified. |
| Text diff | Defer until size, encoding, and binary-file policies are specified. |
| JSON reporting | Defer until the report schema and native-path encoding are specified. |
| Exclusion rules | Defer until relative glob syntax and subtree pruning are specified. |
| Persistent cache | Defer until invalidation, storage, and trust rules are specified. |
| Explicit reflinks | Defer until safe platform behavior and measurements support a policy. The existing descriptor-based copy can use kernel offload. |
| Resume | Defer. A rerun performs a fresh scan. There is no persisted plan or approval journal. |
| Alternate approval and verbosity flags | Defer `--interactive`, `--skip-existing`, `--overwrite`, and `--verbose`. The supported prompt and nonterminal policies are described above. |

## Dependency license review

The repository's existing [MIT License](../LICENSE) is reflected in Cargo package metadata. Registry publication is disabled in the manifest. The default and all-features dependency graphs for `x86_64-unknown-linux-gnu` were checked using locked Cargo metadata and the cached package license texts. The graphs contained 40 and 48 registry packages respectively, including build dependencies. Every reviewed package declared a license and had a license or copying file in its cached source. [Cargo manifest license fields](https://doc.rust-lang.org/cargo/reference/manifest.html#the-license-and-license-file-fields)

| Direct dependency | Locked version | Manifest license | Release use |
|---|---|---|---|
| Clap | 4.6.10 | `MIT OR Apache-2.0` | CLI parsing |
| Walkdir | 2.5.1 | `Unlicense/MIT` | Incoming traversal |
| Rayon | 1.12.0 | `MIT OR Apache-2.0` | Optional worker count at runtime |
| Dialoguer | 0.12.0 | `MIT` | Unused starter dependency |
| tempfile | 3.27.0 | `MIT OR Apache-2.0` | Replacement staging and disposable tests |
| BLAKE3 | 1.8.9 | `CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception` | Unused optional dependency |
| libc | 0.2.191 | `MIT OR Apache-2.0` | Unix and Linux filesystem operations |

The transitive graph includes MIT and Apache-2.0 variants, Unlicense/MIT in `same-file`, and LLVM-exception alternatives in `rustix` and `linux-raw-sys`. `constant_time_eq` in the all-features graph declares `CC0-1.0 OR MIT-0 OR Apache-2.0`. The `unicode-ident` declaration adds `Unicode-3.0` to its MIT-or-Apache terms. The distribution bundle still needs an inventory and the corresponding notices for what it actually ships. The review covers the pinned Linux graph and does not cover other architectures, system libraries, or a packaged artifact. [Unicode License v3](https://spdx.org/licenses/Unicode-3.0.html)

```sh
cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-unknown-linux-gnu
cargo metadata --locked --offline --format-version 1 --filter-platform x86_64-unknown-linux-gnu --all-features
```

## Local verification

Run `cargo run --locked -- --help` to inspect the option list and `cargo test --locked --test end_to_end` for the real CLI and terminal tests. The tests passed with disposable fixtures on tmpfs and Btrfs. The fixture checks a read-only preview, selective approval, EOF, a repeat merge, and preservation of base-only files, incoming files, conflicts, and external link targets. The [README example](../README.md#first-build) uses a disposable tree for manual verification.
