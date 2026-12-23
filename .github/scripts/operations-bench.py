"""Measure verified Linux Studio backend operations without the desktop toolkit."""

import argparse
import json
import os
import random
import shutil
import signal
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCES = ("Cargo.toml", "Cargo.lock", "build.rs", "src", "tests", "locales")
OPERATIONS = ("pack", "extract", "compare", "duplicates")


def build(work, commit):
    archive = subprocess.check_output(
        ["git", "archive", commit, "--", *SOURCES], cwd=ROOT
    )
    subprocess.run(["tar", "-xm"], input=archive, cwd=work, check=True)
    shutil.copyfile(
        Path(__file__).with_suffix(".rs"), work / "src/operations/operations_bench.rs"
    )
    with (work / "src/operations.rs").open("a") as out:
        out.write("\n#[cfg(test)]\nmod operations_bench;\n")
    target = work / "target"
    output = subprocess.check_output(
        [
            "cargo",
            "test",
            "--release",
            "--lib",
            "--locked",
            "--no-default-features",
            "--no-run",
            "--message-format=json-render-diagnostics",
        ],
        env=dict(os.environ, CARGO_TARGET_DIR=target, CARGO_BUILD_BUILD_DIR=target),
        cwd=work,
        text=True,
    )
    messages = map(json.loads, output.splitlines())
    (binary,) = [row["executable"] for row in messages if row.get("executable")]
    return binary


def fixture(root, files):
    rng = random.Random(37)
    source = root / "source"
    for folder in ("data", "copies", "records"):
        (source / folder).mkdir(parents=True)
    for i in range(files // 4):
        payload = rng.randbytes(8192)
        for folder in ("data", "copies"):
            (source / folder / f"{i}.bin").write_bytes(payload)
        for j in (2 * i, 2 * i + 1):
            line = f"record {j:08d} ".encode()
            (source / "records" / f"{j}.txt").write_bytes(line * (16384 // len(line)))
    return sum(p.stat().st_size for p in source.rglob("*") if p.is_file())


def verify_and_edit(root):
    source, restored = root / "source", root / "restored"
    paths = {p.relative_to(source) for p in source.rglob("*")}
    if paths != {p.relative_to(restored) for p in restored.rglob("*")}:
        raise RuntimeError("extracted tree differs")
    for path in paths:
        expected, actual = source / path, restored / path
        if actual.is_symlink() or expected.is_file() != actual.is_file():
            raise RuntimeError("file type mismatch")
        if expected.is_file() and expected.read_bytes() != actual.read_bytes():
            raise RuntimeError("restored bytes differ")
    # Keep the edited file size unchanged to exercise SHA-256 comparison.
    changed = restored / "data/0.bin"
    data = changed.read_bytes()
    changed.write_bytes(bytes([data[0] ^ 1]) + data[1:])
    (restored / "data/1.bin").rename(restored / "new.bin")


def sample(pid):
    # Children belong to the spawning thread, including the Rust test thread.
    pending = {pid}
    seen = set()
    rss = 0
    while pending:
        current = pending.pop()
        seen.add(current)
        proc = Path("/proc") / str(current)
        try:
            status = (proc / "status").read_bytes()
            for line in status.splitlines():
                if line.startswith(b"VmRSS:"):
                    rss += int(line.split()[1])
            for task in (proc / "task").iterdir():
                try:
                    pending.update(map(int, (task / "children").read_bytes().split()))
                except (FileNotFoundError, ProcessLookupError):
                    continue
            pending.difference_update(seen)
        except (FileNotFoundError, ProcessLookupError):
            continue
    return rss, len(seen)


def measure(binary, root, files, operation):
    peak = processes = samples = 0
    deadline = time.monotonic() + 300
    with subprocess.Popen(
        [binary, "--exact", "operations::operations_bench::measure", "--nocapture"],
        cwd=root,
        start_new_session=True,
        stdout=subprocess.PIPE,
        text=True,
        env=dict(
            os.environ,
            TMPDIR=root,
            XDG_CACHE_HOME=root,
            BENCH_FILES=str(files),
            BENCH_OPERATION=operation,
        ),
    ) as child:
        try:
            while child.poll() is None:
                if time.monotonic() >= deadline:
                    raise TimeoutError(operation)
                rss, count = sample(child.pid)
                peak = max(peak, rss)
                processes = max(processes, count)
                samples += 1
                time.sleep(0.005)
        finally:
            if child.poll() is None:
                os.killpg(child.pid, signal.SIGKILL)
        if child.returncode:
            raise RuntimeError(f"{operation} exited with {child.returncode}")
        (elapsed,) = [
            int(line.split()[1])
            for line in child.stdout
            if line.startswith("OPERATIONS_US ")
        ]
    if not peak or not elapsed:
        raise RuntimeError(f"missing measurement for {operation}")
    return {
        "operation": operation,
        "elapsed_us": elapsed,
        "peak_rss_kib": peak,
        "max_processes": processes,
        "samples": samples,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true")
    args = parser.parse_args()
    rounds, files = (5, 8192) if args.full else (2, 512)
    commit = subprocess.check_output(
        ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
    ).strip()
    rows = []
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        binary = build(work, commit)
        for run in range(1, rounds + 1):
            with tempfile.TemporaryDirectory(dir=work) as scratch:
                root = Path(scratch)
                source_bytes = fixture(root, files)
                for operation in OPERATIONS:
                    print(f"{run}/{rounds} {operation}", flush=True)
                    row = measure(binary, root, files, operation)
                    rows.append(dict(run=run, **row))
                    if operation == "pack":
                        row_size = (root / "archive.dwarfs").stat().st_size
                        rows[-1]["image_bytes"] = row_size
                    if operation == "extract":
                        verify_and_edit(root)
    summary = [
        "### Studio backend operations",
        "",
        f"Commit `{commit}`, system DwarFS, {files:,} files. Medians of {rounds} runs.",
        "Level 1 packing includes integrity verification. Extraction is verified byte for byte.",
        "Content comparison checks an equal-size edit, a removal and an addition.",
        "Duplicate detection checks groups, independent copies and logical duplicate bytes.",
        "",
        "Elapsed time excludes fixture preparation and result assertions. Peak RSS sums",
        "the test process and descendants sampled every 5 ms plus collection time.",
        "Short peaks can be missed and shared pages can count more than once.",
        "",
        "| Operation | Elapsed ms | Logical MiB/s | Peak RSS MiB | Runs with sampled children |",
        "| --- | ---: | ---: | ---: | ---: |",
    ]
    for operation in OPERATIONS:
        samples = [r for r in rows if r["operation"] == operation]
        ms = statistics.median(r["elapsed_us"] for r in samples) / 1000
        rss = statistics.median(r["peak_rss_kib"] for r in samples) / 1024
        children = sum(r["max_processes"] > 1 for r in samples)
        # Count the original logical data once, including copies. This is
        # workload throughput, not the number of bytes read from the disk.
        rate = source_bytes / (1024 * 1024) / (ms / 1000)
        summary.append(
            f"| {operation} | {ms:.1f} | {rate:.1f} | {rss:.1f} | {children}/{rounds} |"
        )
    output = Path("operations-bench")
    output.mkdir(exist_ok=True)
    (output / "summary.md").write_text("\n".join(summary) + "\n")
    (output / "samples.json").write_text(
        json.dumps(
            {
                "commit": commit,
                "files": files,
                "source_bytes": source_bytes,
                "runs": rows,
            },
            indent=2,
        )
        + "\n"
    )


if __name__ == "__main__":
    main()
