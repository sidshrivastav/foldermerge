# FolderMerge

A Linux-first Rust CLI for non-destructive directory merging. openSUSE is the first build target. FolderMerge adds missing entries and asks before replacing changed files. Read AGENTS.md and docs/RULES.md before coding.

## Usage

```text
foldermerge <BASE> <NEW> [--dry-run] [--threads N]
foldermerge --help
foldermerge --version
```

`BASE` is the folder that would receive entries. `NEW` is the incoming folder. Both arguments are required for an operation. The CLI accepts native `PathBuf` values, so Linux paths can contain non-UTF-8 bytes. Quote paths containing spaces when invoking the program from a shell.

With `--dry-run`, both paths must be existing, non-overlapping directories. The preview walks the incoming tree and lists missing files and directories, matching directories, and type conflicts. Empty directories are included. For same-path regular files, the preview prints `SKIP` for identical bytes and `CONFLICT` for a size or content difference. Equal-size files are compared byte for byte using two reusable 64 KiB buffers. The preview reports skipped incoming links and special files and omits descendants of blocked destinations. Paths are quoted and escaped to keep control characters and non-UTF-8 bytes distinguishable.

Use `--threads N` to set the number of comparison workers from 1 to 32. The default is 1. Multiple workers inspect bounded batches of regular files. Directory traversal, prompts, staging, and commits stay in discovery order. A batch completes before the next prompt, and queued reads after a possible write or prompt are checked again before use.

Without `--dry-run`, missing files and directories are added to the base. At a terminal, each changed regular file prompts with its relative path and both sizes. Enter `Y` to replace that file, press Enter or enter `N` to preserve it, or enter `Q` to stop. EOF also stops the merge. Without terminal input and prompt output, changed files are reported and preserved. Type conflicts are always preserved.

An approval applies to the versions compared for that one path. On a case-folding filesystem, a differently spelled destination is preserved. Approved replacements require enumeration access to the destination path's parent directories. If either file changes before publication, the executor can reject the stale approval. Approved replacements become visible atomically by rename. Keep the selected trees stable because an external writer can race with the final checks.

A completed run exits 0, including when replacements are declined or skipped. Cancellation exits 1 and leaves completed changes in place. Setup, scan, copy, publication, and output errors are reported to standard error and exit 1. Independent entries can still be processed after an entry fails, and completed additions remain in place. Clap returns status 0 for help and version, and status 2 for invalid arguments.

The summary counts reported entries by outcome. Dry-run lists prospective additions and pending approvals. Merge counts only files and directories actually added and files actually replaced. It gives separate counts for identical files, changed conflicts skipped, type conflicts, unsupported entries, matching directories, and errors. The total for changed conflicts skipped includes declined files and files skipped for lack of a terminal. A failed path contributes to errors, and pruned descendants contribute no records. Cancellation has its own outcome. A prompt I/O failure also contributes one error.

Write mode requires Linux with checked directory lookups, procfs, and destination filesystem support for anonymous staging and exclusive linking. It rejects untrusted writable directory ancestry and mount crossings below either root. New and replaced files use owner-only permissions subject to umask. Keep both roots and their ancestry stable. File publication is atomic, and this milestone provides no fsync durability. Reads can update access timestamps according to filesystem policy. See docs/RULES.md for mount limitations and future options.

See the [release scope](docs/RELEASE_SCOPE.md) for supported options, deferred features, filesystem limits, and the dependency license review.

## Install

On openSUSE (Leap/Tumbleweed edition not specified):

```sh
sudo zypper refresh
sudo zypper install gcc glibc-devel make git curl ca-certificates
```

Other Linux distributions (secondary, untested):

```sh
# Debian / Ubuntu
sudo apt update && sudo apt install build-essential git curl ca-certificates
# Fedora
sudo dnf install gcc glibc-devel make git curl ca-certificates
# Arch
sudo pacman -S --needed base-devel git curl ca-certificates
```

Use the official rustup installer from https://rustup.rs/ (review the downloaded script before running):

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o /tmp/foldermerge-rustup.sh
sh /tmp/foldermerge-rustup.sh -y --profile minimal --default-toolchain 1.100.1
. "$HOME/.cargo/env"
rustup component add --toolchain 1.100.1 rustfmt clippy
```

FolderMerge is licensed under the [MIT License](LICENSE). The repository release workflow requires maintainer approval before publishing a packaged build. System package versions depend on distribution release and are not pinned. Install Codex via the official instructions at https://developers.openai.com/codex/cli/ and authenticate; it is not a runtime dependency.

## First build

From this folder:

```sh
rustc --version
cargo --version
cargo build --locked
cargo run --locked -- --help
cargo test --locked --all-targets --all-features
cargo fmt --all -- --check
cargo clippy --locked --all-targets --all-features -- -D warnings -W clippy::missing_docs_in_private_items
RUSTDOCFLAGS='-D warnings' cargo doc --locked --no-deps --document-private-items --all-features
cargo build --release --locked
```

For a manual check, create two disposable folders. The preview reports one planned file addition, two planned directory additions, one changed file awaiting approval, one identical file, and one type conflict. The two dry-run worker counts should print the same report for the same fixture. The noninteractive run adds those three entries and counts one changed conflict skipped for lack of a terminal. The final interactive run lets you try `N` or `Y` on `changed`.

```sh
sample=$(mktemp -d)
mkdir -p "$sample/base" "$sample/new/empty" "$sample/new/blocked" "$sample/new/nested"
touch "$sample/base/shared" "$sample/new/shared" "$sample/base/blocked"
printf %s added > "$sample/new/nested/added"
printf %s before > "$sample/base/changed"
printf %s 'after!' > "$sample/new/changed"
cargo run --locked -- "$sample/base" "$sample/new" --dry-run --threads 1
cargo run --locked -- "$sample/base" "$sample/new" --dry-run --threads 8
cargo run --locked -- "$sample/base" "$sample/new" </dev/null
cargo run --locked -- "$sample/base" "$sample/new"
find "$sample/base" "$sample/new" -mindepth 1 -print | sort
```

## Benchmarks

Run `scripts/benchmark.sh` for the small, deterministic Linux suite. Use `--external` to include available local copy tools and `--trace` for a separate syscall summary. The harness creates and cleans its own fixtures and builds. See [the benchmark report](docs/BENCHMARKS.md) for requirements, measured results, and the massive-workload opt-in.

## Verification status

M01 through M09 were verified on openSUSE Tumbleweed 20261202 with Rust and Cargo 1.100.1. The M09 end-to-end tests passed on tmpfs and Btrfs. See docs/BUILD_STATUS.md for the initial scaffold verification.

The pinned Clippy lint flagged an undocumented private function and struct field in a disposable probe, but missed a function declared inside another function. During review, inspect changed Rust function bodies and require documentation on locally declared items before merging. The M09 code contains no locally declared items that require documentation.
