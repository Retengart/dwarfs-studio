"""Compare browser memory on the same host. Without --full, run a small smoke test."""

import argparse
import csv
import json
import os
import shutil
import statistics
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BASELINE = "b4d35f42dd14c038e73993cc49966e879297c3e8"
SOURCES = ("Cargo.toml", "Cargo.lock", "build.rs", "src", "tests", "locales")
# Additional filename bytes and number of simultaneously open trees.
CASES = {
    "short": (0, 1),
    "boundary": (20, 1),
    "forced_disk": (32, 1),
    "shuffled": (32, 1),
    "folder": (32, 1),
    "pair": (32, 2),
    "tabs": (0, 4),
}


def build(variant, work):
    # Separate target directories prevent reusing a test executable from the
    # other checkout. Keep just the executable between builds.
    with tempfile.TemporaryDirectory(dir=work) as directory:
        source = Path(directory)
        if variant == "baseline":
            archive = subprocess.check_output(
                ["git", "archive", BASELINE, "--", *SOURCES]
            )
            subprocess.run(["tar", "-x"], cwd=source, input=archive, check=True)
        else:
            for name in SOURCES:
                copy = shutil.copytree if (ROOT / name).is_dir() else shutil.copyfile
                copy(ROOT / name, source / name)
        shutil.copyfile(
            Path(__file__).with_suffix(".rs"), source / "src/browser/tree_memory.rs"
        )
        with (source / "src/browser.rs").open("a") as out:
            out.write("\n#[cfg(test)]\nmod tree_memory;\n")
        target = source / "target"
        output = subprocess.check_output(
            [
                "cargo",
                "test",
                "--release",
                "--locked",
                "--no-default-features",
                "--lib",
                "--no-run",
                "--message-format=json-render-diagnostics",
            ],
            env=dict(os.environ, CARGO_TARGET_DIR=target, CARGO_BUILD_BUILD_DIR=target),
            cwd=source,
            text=True,
        )
        messages = map(json.loads, output.splitlines())
        (executable,) = [row["executable"] for row in messages if row.get("executable")]
        shutil.copy(executable, work / variant)


def measure(binary, case, files, pad, tabs):
    with tempfile.TemporaryDirectory(dir=binary.parent) as scratch:
        result = subprocess.run(
            [binary, "--exact", "browser::tree_memory::measure", "--nocapture"],
            cwd=scratch,
            env=dict(
                os.environ,
                TMPDIR=scratch,
                XDG_CACHE_HOME=scratch,
                TREE_FILES=str(files),
                TREE_CASE=case,
                TREE_PAD=str(pad),
                TREE_TABS=str(tabs),
            ),
            stdout=subprocess.PIPE,
            text=True,
            check=True,
            timeout=300,
        )
    samples = [
        json.loads(line.removeprefix("TREE_MEMORY "))
        for line in result.stdout.splitlines()
        if line.startswith("TREE_MEMORY ")
    ]
    # --exact with an outdated name exits successfully after running zero tests.
    if not samples or samples[-1]["stage"] != "closed":
        raise RuntimeError(f"No complete measurement for {binary.name} {case}")
    return samples


def summarize(samples):
    opened = [row for row in samples if row["stage"] == "open"]
    times = {row["stage"]: row["elapsed_us"] / 1000 for row in samples}
    stages = {row["stage"]: row for row in samples}
    name_peak = stages["name"]["peak_kib"]
    return (
        opened[-1]["disk_tabs"],
        opened[-1]["rss_kib"] / 1024,
        max(row["peak_kib"] for row in samples) / 1024,
        samples[-1]["rss_kib"] / 1024,
        sum(row["elapsed_us"] for row in opened) / 1000,
        times["search"],
        times["size"],
        times["name"],
        name_peak / 1024,
        max(0, name_peak - stages["size"]["rss_kib"]) / 1024,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--full", action="store_true")
    parser.add_argument("--output", type=Path, default=Path("tree-memory"))
    args = parser.parse_args()
    files, rounds = (1_000_000, 3) if args.full else (1024, 1)
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=False)
    os.chdir(ROOT)
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    if subprocess.check_output(["git", "status", "--porcelain", "--", *SOURCES]):
        revision += " (working tree modified)"
    rust = subprocess.check_output(["rustc", "--version"], text=True).strip()
    summary = [
        "### Browser memory",
        "",
        f"Baseline `{BASELINE}`, candidate `{revision}`, `{rust}`.",
        f"{files:,} files per tree. Medians of {rounds} runs in separate processes.",
        "RSS is sampled after opening all tabs and after closing them.",
        "Peak is the process VmHWM. Open time excludes fixture generation.",
        "Each query covers all open tabs. Search filters by extension.",
        "Size filters by type and sorts by size. Name filters by extension and sorts by basename.",
        "Shuffled uses a forced disk index and 16 folders with the same basenames in different orders.",
        "Each run checks every result against the expected order, including preorder ties.",
        "Name peak resets VmHWM before the name query. Extra is the increase over pre-query RSS.",
        "",
        "| Case | Revision | Disk tabs | Open RSS MiB | Peak MiB | Closed RSS MiB | Open ms | Search ms | Size ms | Name ms | Name peak MiB | Extra MiB |",
        "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    failures = []
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        variants = ("baseline", "candidate")
        for variant in variants:
            build(variant, work)
        with (out / "samples.csv").open("w", newline="") as stream:
            writer = None
            for case, (pad, tabs) in CASES.items():
                results = {variant: [] for variant in variants}
                for run in range(rounds):
                    for variant in variants if run % 2 == 0 else reversed(variants):
                        print(f"{case} {run + 1}/{rounds} {variant}", flush=True)
                        rows = measure(work / variant, case, files, pad, tabs)
                        results[variant].append(summarize(rows))
                        for sample in rows:
                            row = dict(
                                variant=variant,
                                case=case,
                                run=run + 1,
                                files=files,
                                name_bytes=14 + pad,
                                tabs=tabs,
                                **sample,
                            )
                            if writer is None:
                                writer = csv.DictWriter(stream, fieldnames=row.keys())
                                writer.writeheader()
                            writer.writerow(row)
                peaks = {}
                for variant, values in results.items():
                    (
                        disk,
                        rss,
                        peak,
                        closed,
                        ms,
                        search,
                        size,
                        name,
                        name_peak,
                        extra,
                    ) = map(statistics.median, zip(*values))
                    peaks[variant] = name_peak
                    summary.append(
                        f"| {case} | {variant} | {disk}/{tabs} | {rss:.1f} | {peak:.1f} "
                        f"| {closed:.1f} | {ms:.1f} | {search:.1f} | {size:.1f} | {name:.1f} "
                        f"| {name_peak:.1f} | {extra:.1f} |"
                    )
                limit = peaks["baseline"] + max(16, 0.1 * peaks["baseline"])
                if args.full and peaks["candidate"] > limit:
                    failures.append(
                        f"- {case} name peak {peaks['candidate']:.1f} MiB exceeds {limit:.1f} MiB"
                    )
    if args.full:
        summary.extend(
            [
                "",
                "Median name peak may grow by at most 16 MiB or 10% of baseline, whichever is larger.",
                "",
                *(failures or ["All cases passed the memory check."]),
            ]
        )
    (out / "summary.md").write_text("\n".join(summary) + "\n")
    if failures:
        raise SystemExit("Name query memory regression\n" + "\n".join(failures))


if __name__ == "__main__":
    main()
