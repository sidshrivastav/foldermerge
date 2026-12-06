# FolderMerge

Merge one folder into another on Linux. FolderMerge adds missing files and directories, keeps files that exist only in the destination, and asks before replacing a changed file.

## Quick start

Pass the destination folder first and the incoming folder second. Both must already exist and must be separate, non-overlapping directories.

```sh
# Preview the merge
foldermerge "./my project" "./incoming update" --dry-run

# Apply the merge
foldermerge "./my project" "./incoming update"
```

Running from a checkout? [Build the executable](#first-build), then use `./target/release/foldermerge` in place of `foldermerge`.

FolderMerge compares files at the same relative path by size and contents. It skips identical files, preserves file-versus-directory conflicts, and skips incoming symlinks and special files. It adds missing directories even when they are empty.

## When a file has changed

The prompt shows the relative path and the size of each version.

| Input | Result |
|---|---|
| `Y` | Replace this destination file with the incoming version. |
| `N` or Enter | Keep the destination file and continue. |
| `Q` or end of input | Stop the merge. Completed changes stay in place. |

Prompts require both standard input and standard error to be terminals. With redirected input or diagnostics, FolderMerge keeps changed destination files and continues adding missing entries. The summary lists additions, replacements, skips, and errors.

## Try it on disposable folders

After building, run this from the repository root. The preview shows one planned file addition and one changed file. In the second run, choose `N` to keep `settings.txt` while adding `notes.txt`.

```sh
sample=$(mktemp -d)
mkdir -p "$sample/base" "$sample/incoming"
printf 'keep this\n' > "$sample/base/original.txt"
printf 'before\n' > "$sample/base/settings.txt"
printf 'after\n' > "$sample/incoming/settings.txt"
printf 'new notes\n' > "$sample/incoming/notes.txt"

./target/release/foldermerge "$sample/base" "$sample/incoming" --dry-run
./target/release/foldermerge "$sample/base" "$sample/incoming"
```

## Options and exit status

| Option | Purpose |
|---|---|
| `--dry-run` | Preview additions, skips, and conflicts without changing either tree. |
| `--threads N` | Use 1–32 comparison workers. The default is 1. Prompts and writes stay sequential. |
| `-h`, `--help` | Show usage. |
| `-V`, `--version` | Show the version. |

Exit status `0` means the run completed, including deliberate skips. Status `1` means an error or cancellation. Status `2` means invalid arguments.

Use trusted folders that stay stable during the merge. File additions and approved replacements become visible atomically, with no rollback or power-loss durability guarantee. New and replaced files use owner-only permissions subject to your umask. See the [release scope](docs/RELEASE_SCOPE.md) for filesystem requirements and safety limits.

## First build

The project is verified on openSUSE Tumbleweed. On openSUSE, install the build prerequisites if needed.

```sh
sudo zypper install gcc glibc-devel make
```

With rustup available, run these commands from the repository root. The checkout selects the pinned Rust toolchain.

```sh
cargo build --release --locked
./target/release/foldermerge --help
```

## Development and license

See [AGENTS.md](AGENTS.md) for project checks and [the benchmark report](docs/BENCHMARKS.md) for measured results and reproduction commands.

FolderMerge is licensed under the [MIT License](LICENSE).
