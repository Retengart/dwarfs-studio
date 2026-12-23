"""Measure release startup through a successful image load on one Linux runner."""

import hashlib
import json
import os
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

# Require both a relative and an absolute change to limit noisy CI failures.
LIMITS = {
    "open_ms": (1.5, 250),
    "rss_mib": (1.25, 32),
    "peak_rss_mib": (1.25, 32),
}
ROUNDS = 5


def fixture(work):
    source = work / "tree"
    source.mkdir()
    for i in range(64):
        folder = source / f"group-{i:02}"
        folder.mkdir()
        for j in range(64):
            (folder / f"document-{j:02}.txt").write_text(f"Document {i}/{j}\n" * 64)
    return pack(work, source)


def pack(work, source):
    image = work / "sample.dwarfs"
    subprocess.run(
        ["/usr/bin/mkdwarfs", "-i", source, "-o", image, "-l", "1", "--no-history"],
        check=True,
    )
    return image


def measure(binary, image, train=None):
    with tempfile.TemporaryDirectory(dir=image.parent) as config:
        library = Path(config) / "dwarfs-studio/library.json"
        library.parent.mkdir()
        library.write_text('{"remember":true}')
        env = dict(os.environ, XDG_CONFIG_HOME=config, TMPDIR=config)
        start = time.monotonic()
        with subprocess.Popen([binary, image], env=env) as app:
            try:
                while app.poll() is None and time.monotonic() - start < 25:
                    # Studio adds the image to recents only after loading its tree.
                    if json.loads(library.read_text()).get("recent", [])[:1] == [
                        str(image)
                    ]:
                        window = subprocess.run(
                            [
                                "xdotool",
                                "search",
                                "--onlyvisible",
                                "--all",
                                "--pid",
                                str(app.pid),
                            ],
                            stdout=subprocess.PIPE,
                            check=False,
                            timeout=3,
                        )
                        if window.returncode == 0:
                            break
                    time.sleep(0.025)
                else:
                    raise RuntimeError(f"{binary.name} did not open the test image")
                elapsed = time.monotonic() - start
                time.sleep(0.75)
                if train:
                    train(app, int(window.stdout.splitlines()[0]))
                    return
                status = Path(f"/proc/{app.pid}/status").read_text()
                memory = {
                    line.split(":")[0]: int(line.split()[1]) / 1024
                    for line in status.splitlines()
                    if line.startswith(("VmRSS:", "VmHWM:"))
                }
                return {
                    "open_ms": round(elapsed * 1000, 2),
                    "rss_mib": memory["VmRSS"],
                    "peak_rss_mib": memory["VmHWM"],
                }
            finally:
                app.terminate()
                try:
                    app.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    app.kill()


def compare(edition, samples, tag):
    failures = []
    for metric, (ratio, delta) in LIMITS.items():
        before = samples["baseline"]["median"][metric]
        after = samples["candidate"]["median"][metric]
        print(f"{edition} {metric}: {tag} {before:.2f}, candidate {after:.2f}")
        if after > max(before * ratio, before + delta):
            failures.append(f"{edition} {metric}")
    return failures


def benchmark(work, tag, image, files, output, *, upx=False):
    # Comparing a binary to its unpacked copy is observational. Release
    # regression thresholds only apply to comparisons between builds.
    report = {
        "baseline": tag,
        "files": files,
        "limits": {} if upx else LIMITS,
        "failures": [],
    }
    if upx:
        report["candidate"] = "UPX"
    for edition in ("system", "bundled"):
        samples = {}
        for variant in ("baseline", "candidate"):
            binary = work / f"{edition}-{variant}"
            samples[variant] = {
                "sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
                "bytes": binary.stat().st_size,
                "warmup": measure(binary, image),
                "runs": [],
            }
        for i in range(ROUNDS):
            for variant in reversed(samples) if i % 2 else samples:
                result = measure(work / f"{edition}-{variant}", image)
                samples[variant]["runs"].append(result)
        for sample in samples.values():
            sample["median"] = {
                key: statistics.median(run[key] for run in sample["runs"])
                for key in LIMITS
            }
        report[edition] = samples
        if not upx:
            report["failures"].extend(compare(edition, samples, tag))
    Path(output).write_text(json.dumps(report, indent=2) + "\n")
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with Path(summary).open("a") as out:
            title = "UPX startup cost" if upx else "Opening an image"
            print(f"### {title} with {files:,} files", file=out)
            print(f"Median of {ROUNDS} measured runs after warmup.", file=out)
            label = report.get("candidate", "Candidate")
            print(f"| Edition | Metric | {tag} | {label} | Change |", file=out)
            print("|---|---|---:|---:|---:|", file=out)
            for edition in ("system", "bundled"):
                for key in (*LIMITS, "bytes"):
                    before = report[edition]["baseline"]
                    after = report[edition]["candidate"]
                    baseline = before[key] if key == "bytes" else before["median"][key]
                    candidate = after[key] if key == "bytes" else after["median"][key]
                    delta = (candidate / baseline - 1) * 100
                    print(
                        f"| {edition} | {key} | {baseline:.2f} | {candidate:.2f} | {delta:+.1f}% |",
                        file=out,
                    )
    return [f"{files:,} files, {failure}" for failure in report["failures"]]


def check_regressions(failures):
    if failures:
        raise SystemExit("Performance regression: " + ", ".join(failures))


if __name__ == "__main__":
    work = Path(sys.argv[1])
    if sys.argv[2] == "--upx":
        benchmark(work, "Unpacked", fixture(work), 4096, "upx.json", upx=True)
    else:
        failures = benchmark(work, sys.argv[2], fixture(work), 4096, "performance.json")
        check_regressions(failures)
