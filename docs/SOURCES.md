# Research and versions

Checked 2026-12-05. Rust 1.100.1 released 2026-11-27: https://blog.rust-lang.org/2026/11/27/Rust-1.100.1/ ; stable channel schedule: https://forge.rust-lang.org/index.html . Cargo, rustfmt and Clippy come from this pinned toolchain; component binaries could not be queried locally. Official installer: https://rustup.rs/ . Rustup version not pinned (installer-managed). Edition 2024 is an assumed choice.

| Crate | Verified docs.rs latest | Why |
|---|---|---|
| clap | [4.6.10](https://docs.rs/crate/clap/4.6.10) | CLI derive |
| walkdir | [2.5.1](https://docs.rs/crate/walkdir/2.5.1) | traversal |
| rayon | [1.12.0](https://docs.rs/crate/rayon/1.12.0) | parallelism |
| dialoguer | [0.12.0](https://docs.rs/crate/dialoguer/0.12.0) | prompt |
| tempfile | [3.27.0](https://docs.rs/crate/tempfile/3.27.0) | staging and tests |
| blake3 | [1.8.9](https://docs.rs/crate/blake3/1.8.9) | optional content hash |

System package names are distribution-dependent installation guidance, not verified installed versions. SUSE development package conventions: https://documentation.suse.com/container/all/ ; openSUSE Rust availability background: https://docs.kernel.org/7.2/rust/quick-start.html (kernel-specific packages not needed for this CLI). Verify with zypper search/info on target host. No other native library dependencies deliberately introduced.

Prior research reference starting points: https://doc.rust-lang.org/std/fs/fn.copy.html ; https://rsync.samba.org/ ; https://rclone.org/commands/rclone_copy/ ; https://docs.rs/jwalk/ ; https://docs.rs/tempfile/ ; https://github.com/BLAKE3-team/BLAKE3 ; https://github.com/sharkdp/hyperfine ; https://bheisler.github.io/criterion.rs/book/ . Optional future crates and profiling utilities not version-pinned because they are not selected; verify at adoption. No benchmark was performed.

## M03 file-open flags

The manifest uses `libc = "=0.2.191"` on Unix for the target-specific `O_NOFOLLOW` and `O_NONBLOCK` constants. This avoids hard-coded Linux flag values across CPU architectures. Version 0.2.191 was already resolved in Cargo.lock through the scaffold's dependencies. The source is the [libc package on crates.io](https://crates.io/crates/libc/0.2.191), with the registry source and checksum recorded in Cargo.lock.
