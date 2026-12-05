# FolderMerge

A Linux-first Rust CLI for non-destructive directory merging. openSUSE is the first build target. The current milestone implements argument parsing. Read AGENTS.md and docs/RULES.md before coding.

## Usage

```text
foldermerge <BASE> <NEW> [--dry-run]
foldermerge --help
foldermerge --version
```

`BASE` is the folder that would receive entries. `NEW` is the incoming folder. Both arguments are required for an operation. The CLI accepts native `PathBuf` values, so Linux paths can contain non-UTF-8 bytes. Quote paths containing spaces when invoking the program from a shell.

Normal invocations report on standard error that merging is not implemented yet and exit with status 1. The `--dry-run` option reserves a read-only preview and currently reports that previewing is unavailable, also with status 1. Both modes leave the supplied paths untouched. Clap returns status 0 for help and version, and status 2 for invalid arguments.

Future milestones will add folder validation, a dry-run plan and conflict handling. Additional controls for comparison, backups and reporting are proposals in docs/RULES.md.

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

No GUI, font, art, sound, database, or licence download is needed for development. Project licence is not chosen; do not publish until resolved. System package versions depend on distribution release and are not pinned. Install Codex via the official instructions at https://developers.openai.com/codex/cli/ and authenticate; it is not a runtime dependency.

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

For a manual check with empty disposable folders, run the following. Help lists both folder arguments and explains dry-run. The sample operation prints the unavailable message and exits with status 1. The final command prints no entries.

```sh
sample=$(mktemp -d)
mkdir "$sample/base" "$sample/new"
cargo run --locked -- "$sample/base" "$sample/new"
find "$sample/base" "$sample/new" -mindepth 1 -print
```

## Verification status

M01 was verified on openSUSE Tumbleweed 20261202 with Rust and Cargo 1.100.1. See docs/BUILD_STATUS.md for the initial scaffold verification.

The pinned Clippy lint flagged an undocumented private function and struct field in a disposable probe, but missed a function declared inside another function. During review, inspect changed Rust function bodies and require documentation on locally declared items before merging. The M01 code contains no locally declared items that require documentation.
