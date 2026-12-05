# FolderMerge — starter hand-off

A Linux-first Rust CLI for non-destructive directory merging. openSUSE is the first build target. This is intentionally a hello-world scaffold, not an implemented merger. Name, edition, initial dependency selection and release number are assumed starter choices. Read AGENTS.md and docs/RULES.md before coding.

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
cargo build
cargo run
cargo test --all-targets
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
RUSTDOCFLAGS='-D warnings' cargo doc --no-deps --document-private-items --all-features
```

Expected output from the program: `Hello, world!`. First build resolves dependencies and creates Cargo.lock; commit it, then use `--locked` for repeatable builds. No lockfile is fabricated here.

```sh
git init -b main
git add .
git commit -m 'Initialize documented FolderMerge scaffold'
git switch -c milestone/01-cli
codex
```

Paste milestone 01 from docs/PROMPTS.md. Use one branch per milestone, review and merge before starting the next. Never use personal folders as test inputs.

## Verification status

Versions checked 2026-12-05 against Rust release blog and docs.rs (see docs/SOURCES.md). The preparation shell was Debian 13, had no rustup/rustc/cargo, and `curl` to static.rust-lang.org failed with DNS resolution error 6. Therefore compilation, dependency resolution, lint, docs and tests were not run. Run the above commands locally; openSUSE compatibility is not yet verified. No performance results exist.
