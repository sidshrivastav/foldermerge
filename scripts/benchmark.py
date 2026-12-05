#!/usr/bin/env python3
"""Benchmark the release CLI on fresh, deterministic Linux fixtures."""

import argparse
from datetime import datetime
import hashlib
import os
from pathlib import Path
import platform
import random
import re
import shlex
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass

REPO = Path(__file__).resolve().parent.parent
KIB = 1024
MIB = KIB * KIB
GIB = KIB * MIB
WORKERS = (1, 8)
BASELINE_KIB = 64
EXPERIMENTAL_KIB = 256
GROUP_SIZE = 128
WARMUPS = 1


@dataclass(frozen=True)
class Profile:
    traversal_files: int
    comparison_pairs: int
    pair_bytes: int
    merge_additions: int
    addition_bytes: int


PROFILES = {
    "small": Profile(1200, 96, 512 * KIB, 256, 32 * KIB),
    "massive": Profile(1_000_000, 1024, MIB, 100_000, 16 * KIB),
}


@dataclass
class Fixture:
    source: Path
    seed: Path
    files: int
    planned: dict[str, int]
    copied_bytes: int = 0
    expected_tree: dict[str, str | None] | None = None


@dataclass(frozen=True)
class Timing:
    elapsed_ms: float
    cpu_ms: float
    rss_kib: int


def arguments():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repeats", type=int, default=3, help="measured samples per variant (default: 3)")
    parser.add_argument("--profile", choices=PROFILES, default="small")
    parser.add_argument("--allow-massive", action="store_true", help="opt in to generating the massive fixture")
    parser.add_argument("--scratch-dir", type=Path, default=None, help="parent for a disposable benchmark directory")
    parser.add_argument("--external", action="store_true", help="also compare available local copy tools")
    parser.add_argument("--trace", action="store_true", help="print a separate strace syscall summary for a mixed merge")
    args = parser.parse_args()
    if args.repeats < 1:
        parser.error("--repeats must be at least 1")
    if args.profile == "massive":
        print("Disk warning: massive generates up to one million files in one workload. "
              "Use scratch space with at least 10 GiB free and 1.1 million free inodes.", file=sys.stderr)
        if not args.allow_massive:
            parser.error("massive requires --allow-massive")
    return args


def tool_version(name, *version_args):
    path = shutil.which(name)
    if not path:
        return None
    result = subprocess.run([path, *version_args], capture_output=True, text=True)
    lines = result.stdout.splitlines() or result.stderr.splitlines()
    return (path, lines[0]) if result.returncode == 0 and lines else None


def environment(root, timer, args):
    cpu = next((line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text().splitlines()
                if line.startswith("model name")), platform.machine())
    filesystem = subprocess.check_output(["stat", "-f", "-c", "%T", root], text=True).strip()
    rustc = subprocess.check_output(["rustc", "--version"], cwd=REPO, text=True).strip()
    print(f"# Run started: {datetime.now().astimezone().isoformat(timespec='seconds')}")
    print(f"# Linux {platform.release()} | {cpu} | {len(os.sched_getaffinity(0))} available CPUs")
    print(f"# Scratch: {root} ({filesystem}) | {rustc} | Python {platform.python_version()} | {timer[1]}")
    for name, filename in (("CPU quota", "/sys/fs/cgroup/cpu.max"),
                           ("Memory limit", "/sys/fs/cgroup/memory.max")):
        path = Path(filename)
        if path.is_file():
            print(f"# {name}: {path.read_text().strip()}")
    print(f"# {args.profile} profile | {WARMUPS} warmup + {args.repeats} measured sample(s) per row")
    print("# Warm-cache runs, no cache drops. Standard output goes to a scratch file.")
    print("# CPU is user + system time. Read counters are from a separate /proc I/O probe.")


def build_binaries(root):
    subprocess.run(["cargo", "build", "--release", "--locked", "--target-dir", root / "target"],
                   cwd=REPO, check=True, stdout=sys.stderr)
    normal = root / "target/release/foldermerge"
    baseline = root / "foldermerge-64k"
    shutil.copy2(normal, baseline)

    # Use the exact project source in scratch and change only the comparator's tuning constant.
    experiment = root / "experiment"
    experiment.mkdir()
    for name in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml"):
        shutil.copy2(REPO / name, experiment / name)
    shutil.copytree(REPO / "src", experiment / "src")
    constants = experiment / "src/constants.rs"
    source = constants.read_text()
    declaration = "const COMPARISON_CHUNK_BYTES: usize = "
    old = f"{declaration}{BASELINE_KIB} * BYTES_PER_KIB as usize;"
    new = f"{declaration}{EXPERIMENTAL_KIB} * BYTES_PER_KIB as usize;"
    if source.count(old) != 1:
        raise RuntimeError("comparison constant differs from the benchmark's expected baseline")
    constants.write_text(source.replace(old, new))
    subprocess.run(["cargo", "build", "--release", "--locked", "--target-dir", root / "target"],
                   cwd=experiment, check=True, stdout=sys.stderr)
    return baseline, normal


def numbered_path(index):
    return Path(f"group-{index // GROUP_SIZE:05}") / f"file-{index:07}.bin"


def payload(index, size):
    return random.Random(index).randbytes(size)


def write_fixture(root, relative, data):
    path = root / relative
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)


def pair_files(source, seed, count, size):
    """Generate equal-sized pairs with identical, first-byte, and last-byte variants."""
    for index in range(count):
        path = Path("paired") / numbered_path(index)
        data = payload(index, size)
        write_fixture(source, path, data)
        if index % 3 == 1:
            other = bytes([data[0] ^ 1]) + data[1:]
        elif index % 3 == 2:
            other = data[:-1] + bytes([data[-1] ^ 1])
        else:
            other = data
        write_fixture(seed, path, other)
    return (count + 2) // 3


def signature(root):
    """Read file hashes and directory names outside measurement for copy verification."""
    result = {}
    for directory, folders, files in os.walk(root):
        directory = Path(directory)
        for name in folders:
            result[str((directory / name).relative_to(root))] = None
        for name in files:
            path = directory / name
            with path.open("rb") as stream:
                result[str(path.relative_to(root))] = hashlib.file_digest(stream, "sha256").hexdigest()
    return result


def make_fixture(root, profile, workload):
    source, seed = root / "incoming", root / "base-seed"
    source.mkdir()
    seed.mkdir()
    if workload == "traversal":
        for index in range(profile.traversal_files):
            write_fixture(source, numbered_path(index), payload(index, KIB))
        return Fixture(source, seed, profile.traversal_files,
                       {"Planned file additions": profile.traversal_files, "Errors": 0})
    if workload == "comparison":
        count = profile.comparison_pairs
        identical = pair_files(source, seed, count, profile.pair_bytes)
        return Fixture(source, seed, count, {"Identical files skipped": identical,
                                             "Changed files awaiting approval": count - identical, "Errors": 0})

    paired = profile.comparison_pairs if workload == "mixed-merge" else 0
    identical = pair_files(source, seed, paired, profile.pair_bytes)
    for index in range(profile.merge_additions):
        write_fixture(source, Path("new") / numbered_path(index), payload(index, profile.addition_bytes))
    (source / "empty").mkdir()
    (seed / "base-only").write_bytes(b"preserve this")
    expected = signature(source) | signature(seed)
    additions = profile.merge_additions
    counts = {"Files added": additions, "Directories added": 2 + (additions + GROUP_SIZE - 1) // GROUP_SIZE,
              "Files replaced": 0, "Identical files skipped": identical, "Changed conflicts skipped": paired - identical, "Errors": 0}
    return Fixture(source, seed, paired + additions, counts, additions * profile.addition_bytes, expected)


def tail(stream):
    stream.seek(max(0, stream.seek(0, os.SEEK_END) - 8192))
    return stream.read().decode(errors="replace")


def read_counters(command, stdout, stderr):
    """Sample the direct process's /proc I/O counters before reaping its zombie."""
    actions = [(os.POSIX_SPAWN_OPEN, 0, os.devnull, os.O_RDONLY, 0),
               (os.POSIX_SPAWN_DUP2, stdout.fileno(), 1),
               (os.POSIX_SPAWN_DUP2, stderr.fileno(), 2)]
    pid = os.posix_spawnp(command[0], command, os.environ, file_actions=actions)
    try:
        os.waitid(os.P_PID, pid, os.WEXITED | os.WNOWAIT)
        stats = {}
        try:
            stats = {key: int(value) for key, value in
                     (line.split(":", 1) for line in Path(f"/proc/{pid}/io").read_text().splitlines())}
        except OSError:
            pass
    finally:
        _, status = os.waitpid(pid, 0)
    return os.waitstatus_to_exitcode(status), (stats.get("rchar"), stats.get("read_bytes"))


def validate_counts(stdout, expected):
    for key, value in expected.items():
        if not re.search(rf"^  {re.escape(key)}: {value}(?:$| \()", stdout, re.MULTILINE):
            raise RuntimeError(f"expected report counter {key}={value}\n{stdout}")


def sample(root, fixture, command, timer, *, copy, foldermerge, action):
    with tempfile.TemporaryDirectory(dir=root) as scratch, \
            tempfile.TemporaryFile(dir=root) as output, tempfile.TemporaryFile(dir=root) as diagnostics:
        scratch = Path(scratch)
        base = scratch / "base" if copy else fixture.seed
        if copy:
            shutil.copytree(fixture.seed, base)
        argv = [os.fspath(value) for value in command(base, fixture.source)]
        kwargs = {"stdin": subprocess.DEVNULL, "stdout": output, "stderr": diagnostics}
        result = None
        if action == "read":
            status, result = read_counters(argv, output, diagnostics)
        elif action == "time":
            metrics = scratch / "timing"
            start = time.perf_counter_ns()
            status = subprocess.run([timer, "-f", "%U %S %M", "-o", metrics, "--", *argv], **kwargs).returncode
            elapsed = (time.perf_counter_ns() - start) / 1_000_000
            if status == 0:
                user, system, rss = metrics.read_text().split()
                result = Timing(elapsed, (float(user) + float(system)) * 1000, int(rss))
        else:
            status = subprocess.run(argv, **kwargs).returncode
        if status != 0:
            raise RuntimeError(f"{shlex.join(argv)} exited {status}\n{tail(diagnostics)}\n{tail(output)}")
        if action == "trace":
            print(tail(diagnostics))
        if foldermerge:
            validate_counts(tail(output), fixture.planned)
        if copy and signature(base) != fixture.expected_tree:
            raise RuntimeError(f"unexpected output tree from {shlex.join(argv)}")
        return result


def foldermerge_command(binary, workers, dry_run):
    def command(base, source):
        options = ["--threads", str(workers)]
        if dry_run:
            options.append("--dry-run")
        return [binary, base, source, *options]
    return command


def benchmark_row(root, fixture, label, command, timer, repeats, *, copy=False, foldermerge=True):
    for _ in range(WARMUPS):
        sample(root, fixture, command, timer, copy=copy, foldermerge=foldermerge, action="warmup")
    runs = [sample(root, fixture, command, timer, copy=copy, foldermerge=foldermerge, action="time")
            for _ in range(repeats)]
    rchar, read_bytes = sample(root, fixture, command, timer, copy=copy, foldermerge=foldermerge, action="read")
    elapsed = statistics.median(run.elapsed_ms for run in runs)
    cpu = statistics.median(run.cpu_ms for run in runs)
    rss = statistics.median(run.rss_kib for run in runs)
    files_s = fixture.files * 1000 / elapsed
    copied = f"{fixture.copied_bytes * 1000 / elapsed / MIB:.2f}" if copy else "-"
    values = (label, f"{elapsed:.3f}", f"{cpu:.1f}", f"{rss:g}", f"{files_s:.0f}", copied,
              "-" if rchar is None else str(rchar), "-" if read_bytes is None else str(read_bytes))
    print("| " + " | ".join(values) + " |", flush=True)


def external_tools():
    tools = {}
    cp = tool_version("cp", "--version")
    if cp and "GNU coreutils" in cp[1]:
        flags = subprocess.check_output([cp[0], "--help"], text=True)
        if "none,none-fail" in flags and "--reflink" in flags:
            tools["cp"] = (cp[1], lambda base, source: [cp[0], "-R", "--update=none", "--reflink=never",
                                                        "--", f"{source}/.", base])
    rsync = tool_version("rsync", "--version")
    if rsync:
        flags = subprocess.check_output([rsync[0], "--help"], text=True)
        if "--ignore-existing" not in flags or "--whole-file" not in flags:
            rsync = None
    if rsync:
        tools["rsync"] = (rsync[1], lambda base, source: [rsync[0], "-r", "--ignore-existing", "--whole-file",
                                                         "--", f"{source}/", f"{base}/"])
    rclone = tool_version("rclone", "version")
    if rclone:
        flags = subprocess.check_output([rclone[0], "help", "flags"], text=True)
        options = subprocess.check_output([rclone[0], "copy", "--help"], text=True)
        if "--ignore-existing" not in flags or "--create-empty-src-dirs" not in options:
            rclone = None
    if rclone:
        tools["rclone"] = (rclone[1], lambda base, source: [rclone[0], "copy", "--ignore-existing",
                                                          "--create-empty-src-dirs", "--config", os.devnull, source, base])
    for name in ("cp", "rsync", "rclone"):
        print(f"# {name}: {tools[name][0] if name in tools else 'missing or required options unavailable'}")
    return tools


def run_suite(root, args, timer):
    profile = PROFILES[args.profile]
    baseline, experiment = build_binaries(root)
    components = ["traversal", "comparison", "mixed-merge"]
    tools = external_tools() if args.external else {}
    if args.external:
        components.append("additions-only")
    print("| Workload and variant | Wall ms | CPU ms | Peak RSS KiB | Files/s | Copied MiB/s | rchar bytes | Storage read bytes |")
    print("|---|---:|---:|---:|---:|---:|---:|---:|", flush=True)
    for workload in components:
        with tempfile.TemporaryDirectory(prefix=f"{workload}-", dir=root) as directory:
            directory = Path(directory)
            fixture = make_fixture(directory, profile, workload)
            copy = fixture.expected_tree is not None
            source_before = signature(fixture.source) if copy else None
            binaries = [(BASELINE_KIB, baseline)]
            if workload == "comparison":
                binaries.append((EXPERIMENTAL_KIB, experiment))
            for kib, binary in binaries:
                for workers in WORKERS:
                    command = foldermerge_command(binary, workers, dry_run=not copy)
                    benchmark_row(directory, fixture, f"{workload} / FolderMerge {workers}t {kib} KiB",
                                  command, timer, args.repeats, copy=copy)
            if workload == "additions-only":
                for name, (_, command) in tools.items():
                    benchmark_row(directory, fixture, f"{workload} / {name}", command,
                                  timer, args.repeats, copy=True, foldermerge=False)
            if copy and signature(fixture.source) != source_before:
                raise RuntimeError(f"{workload} changed its incoming fixture")
    if args.trace:
        trace_run(root, profile, baseline, timer)


def trace_run(root, profile, baseline, timer):
    tracer = tool_version("strace", "--version")
    if not tracer:
        print("# strace unavailable; syscall counts were skipped")
        return
    print(f"# Untimed mixed-merge syscall summary ({tracer[1]})")
    with tempfile.TemporaryDirectory(prefix="trace-", dir=root) as directory:
        directory = Path(directory)
        fixture = make_fixture(directory, profile, "mixed-merge")
        command = foldermerge_command(baseline, 1, dry_run=False)
        prefix = [tracer[0], "-f", "-qq", "-c", "-e",
                  "trace=read,pread64,write,openat,openat2,newfstatat,statx,getdents64,copy_file_range,sendfile,splice,mkdirat,linkat,rename,renameat,renameat2,unlinkat"]
        sample(directory, fixture, lambda base, source: [*prefix, *command(base, source)], timer,
               copy=True, foldermerge=True, action="trace")


def main():
    args = arguments()
    os.environ["LC_ALL"] = "C"
    timer = tool_version("time", "--version")
    if not timer or "GNU Time" not in timer[1]:
        raise RuntimeError("GNU time is required for CPU time and peak RSS. Use the executable, not shell time.")
    with tempfile.TemporaryDirectory(prefix="foldermerge-benchmark-", dir=args.scratch_dir) as temp:
        root = Path(temp).resolve()
        stats = os.statvfs(root)
        if args.profile == "massive" and (stats.f_bavail * stats.f_frsize < 10 * GIB
                                         or (stats.f_files and stats.f_favail < 1_100_000)):
            raise RuntimeError("insufficient free bytes or inodes for massive; choose a different scratch parent")
        environment(root, timer, args)
        run_suite(root, args, timer[0])


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        sys.exit(f"Benchmark failed: {error}")
