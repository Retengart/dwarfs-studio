"""Measure wheel-to-visible-row latency and retained Studio memory on Xvfb.

Use run-xvfb.sh 1280x900 /usr/bin/python3 -B .github/scripts/viewport-bench.py
quick|full /path/to/standalone.bin report.json. Requires python3-xlib and system DwarFS.
The latency includes X11 round trips and polling, not physical display scanout.
"""

import argparse
import json
import math
import os
import shutil
import statistics
import tempfile
import time
from pathlib import Path

from performance import measure, pack
from Xlib import X, display
from Xlib.ext import xtest


def memory(pid):
    fields = Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines()
    values = {line.split(":")[0]: int(line.split()[1]) for line in fields[1:]}
    return {f"{key.lower()}_mib": values[key] / 1024 for key in ("Rss", "Pss")}


def summary(samples):
    return {
        "median_ms": round(statistics.median(samples), 3),
        "p95_ms": sorted(samples)[math.ceil(len(samples) * 0.95) - 1],
    }


def rows(window):
    # Two strips of filenames away from the mouse, hover row and scrollbar.
    return tuple(
        window.get_image(290, y, 180, 75, X.ZPixmap, 0xFFFFFFFF).data
        for y in (230, 500)
    )


def scroll(server, window, button):
    before = rows(window)
    start = time.monotonic()
    xtest.fake_input(server, X.ButtonPress, button)
    xtest.fake_input(server, X.ButtonRelease, button)
    server.flush()
    while time.monotonic() - start < 3:
        if all(a != b for a, b in zip(before, rows(window))):
            latency = (time.monotonic() - start) * 1000
            time.sleep(0.075)
            return round(latency, 3)
        time.sleep(0.002)
    raise RuntimeError(f"No visible row change for wheel button {button}")


def exercise(app, wid, report, passes):
    server = display.Display()
    try:
        window = server.create_resource_object("window", wid)
        window.set_input_focus(X.RevertToParent, X.CurrentTime)
        window.warp_pointer(500, 440)
        server.sync()
        time.sleep(0.25)
        top = rows(window)
        start = time.monotonic()
        samples = []
        for number in range(passes + 1):
            # One complete warm-up pass before the initial memory sample.
            times = [
                scroll(server, window, button)
                for button in (5, 4)
                for _ in range(report["steps_per_direction"])
            ]
            time.sleep(0.25)
            if app.poll() is not None or rows(window) != top:
                raise RuntimeError(f"Pass {number} did not return to the initial rows")
            usage = memory(app.pid)
            if not number:
                report["baseline"] = usage
                continue
            samples.extend(times)
            report["passes"].append(
                {"pass": number, **usage, **summary(times), "latency_ms": times}
            )
        report.update(
            seconds=round(time.monotonic() - start, 2),
            samples=len(samples),
            **summary(samples),
        )
        for field in ("rss", "pss"):
            key = field + "_mib"
            report[field + "_growth_mib"] = usage[key] - report["baseline"][key]
    finally:
        server.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("quick", "full"))
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    files, passes, steps = (10000, 3, 12) if args.mode == "quick" else (100000, 20, 60)
    report = {
        "mode": args.mode,
        "files": files,
        "steps_per_direction": steps,
        "passes": [],
    }
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        # Fixed filename strips assume the English left-to-right layout.
        for key in ("WAYLAND_DISPLAY", "LC_ALL", "LC_MESSAGES"):
            os.environ.pop(key, None)
        os.environ.update(HOME=tmp, XDG_RUNTIME_DIR=tmp, LANG="C.UTF-8")
        tree = work / "tree"
        tree.mkdir()
        for i in range(files):
            (tree / f"sample-{i:06}.txt").touch()
        image = pack(work, tree)
        shutil.rmtree(tree)
        measure(
            args.binary.resolve(strict=True),
            image,
            lambda app, wid: exercise(app, wid, report, passes),
        )
    # Engine and desktop subprocesses can write diagnostics to stdout.
    args.output.write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
