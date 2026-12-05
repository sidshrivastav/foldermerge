# FolderMerge benchmarks

Run the small suite from a Linux shell with the project's pinned Rust toolchain, Python 3.11 or newer, and GNU Time. The scratch parent must have trusted ancestry and support FolderMerge's Linux write operations. The harness uses a fresh temporary directory and removes it when the run ends.

```sh
scripts/benchmark.sh
scripts/benchmark.sh --external --trace
```

This is the script-based equivalent of separate Cargo traversal, comparison, and merge benches. `scripts/benchmark.sh` launches `scripts/benchmark.py`, which runs the actual locked release CLI. `cargo bench --locked` checks the Cargo bench profile and reports zero measured benchmarks.

## Fixtures and measurement

| Workload | Small fixture | What the timed command does |
|---|---|---|
| Traversal | 1,200 incoming files of 1 KiB, grouped in directories of up to 128, with an empty base | Run the Walkdir-based dry-run planner, perform destination lookups, and print the report. File contents are outside this workload. |
| Comparison | 96 same-path file pairs at 512 KiB per file. One third identical, one third different in the first byte, and one third different in the last byte. | Run strict dry-run comparison and report the results. Compare 1 and 8 workers at both 64 and 256 KiB. |
| Mixed merge | The 96 pairs, another 256 incoming files of 32 KiB, an empty directory, and a base-only sentinel | Run with stdin disconnected. Compare same-path files, skip changed conflicts, and publish 8 MiB of additions. |
| Additions only | The 256 new files, an empty directory, and the base-only sentinel | Copy the missing entries. This fixture is shared by FolderMerge and the optional external tools. |

The generator uses the file index as the pseudorandom seed. Build time, fixture generation, base resets, and verification are outside the measurements. The harness recreates the base from its seed before every copy sample, including warmups and I/O probes. It verifies the resulting paths and SHA-256 file contents and checks the incoming tree after the copy workload. The 256 KiB experiment builds a scratch copy of the project with only the comparison constant changed. Production keeps the 64 KiB default.

Each row uses one untimed warmup and three measured samples by default. The table reports the median wall time, CPU time, and peak RSS independently. Wall time includes process startup, the GNU Time launcher, and CLI output redirected to a scratch file. GNU Time reports user plus system CPU time at 10 ms resolution in this run. A displayed zero can mean the CPU sample was below that resolution. Peak RSS is the GNU Time reading and represents peak resident memory rather than the summed memory of all children.

Files/s is the incoming fixture file count divided by median wall time. Copied MiB/s uses newly published payload divided by the whole command's wall time. A separate untimed run samples the main PID's Linux `/proc/PID/io` counters before reaping it. `rchar` is kernel process accounting and includes reads outside the comparison payload, such as startup I/O. Storage bytes are the kernel's `read_bytes` counter. The harness prints a dash if a counter is unavailable. A `--trace` run reports selected syscalls separately from the timing rows.

Fixture generation, verification, and the warmup leave the working set warm. No cache drops or cold-storage runs were performed. The massive fixture is opt-in. It can create one million files in a single workload, and the script checks for 10 GiB of free space and 1.1 million available inodes where the filesystem reports inode limits.

```sh
scripts/benchmark.sh --profile massive --allow-massive --scratch-dir /path/to/scratch-parent
```

## External copy policies

All tools run locally on the additions-only fixture, with preservation of existing entries as the copy policy. The harness checks matching directory names and file bytes in the resulting tree. Tool-specific metadata, output, and atomicity guarantees differ. The external rows do not represent FolderMerge's strict comparison or prompted replacement workloads.

- GNU cp 9.12 ran with `-R --update=none --reflink=never -- "$source/." "$base"`.
- rsync 3.5.2 ran with `-r --ignore-existing --whole-file -- "$source/" "$base/"`.
- rclone was unavailable. The optional local policy is `rclone copy --ignore-existing --create-empty-src-dirs --config /dev/null "$source" "$base"` when the installed build advertises both flags. [rclone copy](https://rclone.org/commands/rclone_copy/) · [rclone ignore-existing](https://rclone.org/docs/#ignore-existing)

## Recorded small run

Ran `scripts/benchmark.sh --external --trace` on 2026-12-06 at 00:09:32 IST. The host was openSUSE Tumbleweed, Linux 7.3.6-2-default on x86-64, with an Intel Core i5-12450H, 12 CPUs available to the process, and 16,053,000 KiB of reported RAM. Scratch and both merge trees were on `/tmp` tmpfs. Tools included Rust and Cargo 1.100.1, Python 3.13.18, GNU Time 1.10, and strace 7.3. Cargo used locked Walkdir 2.5.1 and Rayon 1.12.0.

| Workload and variant | Wall ms | CPU ms | Peak RSS KiB | Files/s | Copied MiB/s | rchar bytes | Storage read bytes |
|---|---:|---:|---:|---:|---:|---:|---:|
| Traversal / FolderMerge 1t 64 KiB | 5.829 | 0.0 | 2924 | 205872 | — | 6398 | 0 |
| Traversal / FolderMerge 8t 64 KiB | 5.746 | 0.0 | 2900 | 208838 | — | 6403 | 0 |
| Comparison / FolderMerge 1t 64 KiB | 12.984 | 10.0 | 2984 | 7394 | — | 71309566 | 0 |
| Comparison / FolderMerge 8t 64 KiB | 5.785 | 10.0 | 4060 | 16595 | — | 71309571 | 0 |
| Comparison / FolderMerge 1t 256 KiB | 13.763 | 10.0 | 3412 | 6975 | — | 83892522 | 0 |
| Comparison / FolderMerge 8t 256 KiB | 6.621 | 20.0 | 7036 | 14499 | — | 83892527 | 0 |
| Mixed merge / FolderMerge 1t 64 KiB | 23.984 | 10.0 | 3148 | 14676 | 333.55 | 79698174 | 0 |
| Mixed merge / FolderMerge 8t 64 KiB | 27.446 | 30.0 | 4212 | 12825 | 291.48 | 147724547 | 0 |
| Additions only / FolderMerge 1t 64 KiB | 14.891 | 10.0 | 3004 | 17191 | 537.23 | 8395006 | 0 |
| Additions only / FolderMerge 8t 64 KiB | 15.717 | 10.0 | 3112 | 16288 | 509.02 | 8395011 | 0 |
| Additions only / GNU cp | 11.380 | 10.0 | 2304 | 22496 | 702.99 | 8395476 | 0 |
| Additions only / rsync | 55.819 | 10.0 | 8420 | 4586 | 143.32 | 16850171 | 0 |

The comparison-only fixture finished sooner with eight workers at both buffer sizes. The 256 KiB comparison rows reported about 12 MiB more `rchar` than their 64 KiB counterparts. The workload's first-byte mismatches cause larger initial reads when the buffer grows. The mixed merge finished later with eight workers and showed more read traffic, which is consistent with the executor rechecking speculative results after conflicts. These medians describe one warm-cache tmpfs run. The defaults remain one worker and 64 KiB.

The untimed one-worker mixed merge recorded 23,535 selected syscalls, including 12,223 `statx`, 7,243 `openat2`, 1,413 `read`, 256 `copy_file_range`, and 256 `linkat` calls. This confirms the native copy path was exercised on the measured fixture. The benchmark used the existing safe publication path. Dedicated reflink, jwalk, cold-cache, massive, and rclone timings were outside this run.
