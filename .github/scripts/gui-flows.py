"""Exercise the English 1120x744 desktop under a private 1280x900 Xvfb.

Use run-xvfb.sh 1280x900 /usr/bin/python3 -B .github/scripts/gui-flows.py BINARY.
Requires python3-xlib, xdotool, xclip, system DwarFS and desktop dependencies.
"""

import argparse
import json
import os
import signal
import subprocess
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

from Xlib import X, display


def run(*args):
    return subprocess.check_output(list(map(str, args)), text=True, timeout=30).strip()


class Desktop:
    def __init__(self, process, server):
        self.process = process
        self.pid = process.pid
        self.wid = run(
            "xdotool", "search", "--onlyvisible", "--sync", "--pid", self.pid
        ).splitlines()[0]
        self.window = server.create_resource_object("window", int(self.wid))
        geometry = self.window.get_geometry()
        if (geometry.width, geometry.height) != (1120, 744):
            raise RuntimeError("Expected the default 1120x744 window")
        run("xdotool", "windowfocus", self.wid)

    def wait(self, ready, description, timeout=25):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if self.process.poll() is not None:
                raise RuntimeError(f"Studio exited while waiting for {description}")
            if ready():
                return
            time.sleep(0.05)
        raise TimeoutError(f"Studio did not show {description}")

    def control(self, x, y, width, height, description, *, visible=True):
        # A transitional frame can show the new text before the new hit
        # targets are active. Require the same glyphs across consecutive polls.
        previous = None

        def drawn():
            nonlocal previous
            pixels = self.window.get_image(x, y, width, height, X.ZPixmap, 0xFFFFFFFF)
            stable = pixels.data == previous
            previous = pixels.data
            return stable and (len(set(pixels.data[::4])) > 8) == visible

        self.wait(drawn, description)

    def extract_selection(self):
        # The primary action wraps to the left on a second row with wider fonts.
        # Check its light fill above the text and wait for the checked row too.
        previous = None

        def ready():
            nonlocal previous
            def filled(x, y):
                data = self.window.get_image(x, y, 4, 4, X.ZPixmap, 0xFFFFFFFF).data
                return min(data[::4]) > 140

            if not filled(229, 267):
                return False
            matches = [x for x in (1060, 285) if filled(x, 671)]
            stable = matches == previous
            previous = matches
            return stable and len(matches) == 1

        self.wait(ready, "checked file and Extract selection button")
        self.click(previous[0], 683)

    def click(self, x, y):
        # Deliver motion and button events separately so GPUI sees the hover.
        run(
            "xdotool",
            "mousemove",
            "--window",
            self.wid,
            x,
            y,
            "sleep",
            "0.1",
            "click",
            1,
        )

    def field(self, x, y, value):
        self.click(x, y)
        run("xdotool", "key", "ctrl+a")
        run("xdotool", "type", "--delay", 5, value)

    def copy_output(self, y=549):
        self.click(1000, y)
        return run("xclip", "-o", "-selection", "clipboard")

    def create(self, source, image):
        self.control(332, 580, 98, 21, "Create image")
        self.field(430, 262, source)
        self.field(430, 337, image)
        self.click(365, 590)


@contextmanager
def studio(binary, work, *args):
    server = display.Display()
    env = dict(
        os.environ,
        HOME=str(work),
        TMPDIR=str(work),
        XDG_CACHE_HOME=str(work),
        XDG_CONFIG_HOME=str(work),
        XDG_RUNTIME_DIR=str(work),
        LANG="C.UTF-8",
    )
    for key in ("WAYLAND_DISPLAY", "LC_ALL", "LC_MESSAGES"):
        env.pop(key, None)
    with subprocess.Popen([binary, *args], cwd=work, env=env) as process:
        try:
            yield Desktop(process, server)
        finally:
            server.close()
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()


def check_report(report, first, second):
    expected = {
        "Result\tDifferences found",
        f"First source\t{first}",
        f"Second source\t{second}",
        "Changed\t1",
        "Matching\t1",
        "Only in first\t1",
        "Only in second\t1",
    }
    lines = report.splitlines()
    if not expected.issubset(lines) or not any("SHA-256" in line for line in lines):
        raise RuntimeError("Unexpected content comparison totals or sources")
    for status, name in (
        ("Changed", "beta.bin"),
        ("Only in first", "b.txt"),
        ("Only in second", "a.txt"),
    ):
        if not any(line.startswith(f"{status}\t{name} ") for line in lines):
            raise RuntimeError(f"Missing comparison row for {name}")


def cancel_and_retry(binary, work):
    source = work / "input"
    source.mkdir()
    payload = os.urandom(16 * 1024 * 1024)
    (source / "data").write_bytes(payload)
    image = work / "retry.dwarfs"
    with studio(binary, work) as ui:
        # Hold only our own packer while waiting for the Cancel button to render.
        # A pidfd cannot be redirected to a different process by PID reuse.
        def packer():
            for task in Path(f"/proc/{ui.pid}/task").glob("*/children"):
                try:
                    for child in task.read_text().split():
                        pid = int(child)
                        args = Path(f"/proc/{pid}/cmdline").read_bytes().split(b"\0")
                        if b"--input" in args and bytes(source) in args:
                            return pid
                except (FileNotFoundError, ProcessLookupError):
                    continue
            return None

        ui.create(source, image)
        ui.wait(packer, "active packer", timeout=5)
        pid = packer()
        if pid is None:
            raise RuntimeError("Packer finished before cancellation")
        fd = os.pidfd_open(pid)
        try:
            if packer() != pid:
                raise RuntimeError("Packer changed before cancellation")
            signal.pidfd_send_signal(fd, signal.SIGSTOP)
            # The previous form's Privacy label overlaps Cancel. First wait
            # for a progress-only label in an otherwise blank region.
            ui.control(791, 314, 105, 18, "Memory usage")
            ui.control(320, 478, 43, 16, "Cancel button")
            ui.click(343, 487)
            ui.wait(
                lambda: packer() is None and not any(work.glob(".dwarfs-gui-*")),
                "cancelled packer and staging cleanup",
            )
        finally:
            try:
                signal.pidfd_send_signal(fd, signal.SIGCONT)
            except ProcessLookupError:
                pass
            os.close(fd)
        if image.exists():
            raise RuntimeError("Cancelled image was published")
        ui.control(332, 580, 98, 21, "Create image after cancellation")
        ui.click(365, 590)
        ui.wait(image.is_file, "retried image")
        run("/usr/bin/dwarfsck", "-i", image, "--check-integrity")
        restored = work / "restored"
        restored.mkdir()
        run("/usr/bin/dwarfsextract", "-i", image, "-o", restored)
        if (restored / "data").read_bytes() != payload:
            raise RuntimeError("Retry did not restore the original data")
        print("Cancelled, cleaned up and retried the same destination", flush=True)


def flows(binary, work):
    # The different bytes in beta.bin have identical size in both images.
    for name in ("a", "b"):
        source = work / name
        source.mkdir()
        (source / "alpha.txt").write_bytes(b"alpha")
        (source / "beta.bin").write_text(name)
        (source / f"{name}.txt").write_text(name)
    other = work / "b.dw"
    run("/usr/bin/mkdwarfs", "-i", work / "b", "-o", other, "-l", 0, "--no-history")
    library = work / "dwarfs-studio/library.json"
    library.parent.mkdir()
    library.write_text(json.dumps({"remember": True, "recent": [str(other)]}))
    image = work / "c.dw"
    restored = work / "restored"
    with studio(binary, work) as ui:
        ui.create(work / "a", image)
        ui.wait(image.is_file, "published image")
        run("/usr/bin/dwarfsck", "-i", image, "--check-integrity")
        ui.control(940, 149, 83, 29, "100% on the completed image")
        ui.control(510, 580, 68, 20, "Inspect result")
        ui.click(545, 590)
        ui.control(289, 265, 85, 19, "second file")
        ui.click(235, 274)
        ui.extract_selection()
        ui.control(310, 478, 240, 20, "selection summary")
        ui.field(430, 370, restored)
        ui.click(365, 536)
        ui.wait(restored.is_dir, "extracted directory")
        selected = restored / "alpha.txt"
        if list(restored.iterdir()) != [selected] or selected.read_bytes() != b"alpha":
            raise RuntimeError("Selection restored unexpected paths or content")
        print("Created and verified image, restored only the selected file", flush=True)

        ui.control(240, 623, 180, 22, "extraction output")
        ui.click(64, 378)  # Profiles and recent images
        ui.control(806, 85, 184, 20, "Profiles and recent images")
        ui.control(935, 314, 42, 22, "second recent image")
        ui.click(955, 325)
        ui.wait(
            lambda: (
                json.loads(library.read_text())["recent"][:2]
                == [str(other), str(image)]
            ),
            "second loaded image",
        )
        ui.control(303, 48, 57, 19, "SHA-256 comparison")
        ui.control(289, 265, 85, 19, "second image rows")
        ui.click(331, 58)
        ui.control(667, 135, 120, 22, "comparison summary")
        check_report(ui.copy_output(y=64), other, image)
        print("Verified SHA-256 comparison totals and all differences", flush=True)

    # Copy must not disclose a hidden process log. Support still needs the original
    # diagnostic when the user explicitly opens the technical details.
    incomplete = work / "incomplete.dwarfs"
    incomplete.write_bytes(image.read_bytes()[:-10])
    with studio(binary, work, "--verify", incomplete) as ui:
        ui.control(236, 584, 215, 22, "incomplete image explanation")
        summary = ui.copy_output()
        if not summary.startswith("Could not read the entire image") or "bwrap" in summary:
            raise RuntimeError("Copy did not return just the image error explanation")
        ui.click(290, 549)
        ui.control(235, 601, 225, 15, "technical diagnostic")
        diagnostic = ui.copy_output()
        if "truncated section data" not in diagnostic:
            raise RuntimeError("Missing original DwarFS diagnostic")
        print("Verified the image error explanation and technical details", flush=True)

    # Start a new process. The previous failure must survive a restart and
    # Escape must dismiss the prompt without granting permission or writing data.
    with studio(binary, work, "--extract-folder", incomplete) as ui:
        ui.control(312, 506, 105, 46, "Extract all")
        ui.click(350, 528)
        ui.control(15, 15, 175, 24, "recovery prompt replacing the sidebar", visible=False)
        run("xdotool", "key", "Escape")
        ui.control(234, 578, 168, 22, "cancelled recovery")
        if ui.copy_output() != "Operation cancelled." or incomplete.with_suffix("").exists():
            raise RuntimeError("Declining recovery must leave the destination untouched")
        print("Verified the recovery prompt and cancellation after restart", flush=True)


def terminate(signum, _frame):
    # Unwind the Studio process and both private directories on CI timeout.
    raise SystemExit(128 + signum)


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, terminate)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        flows(args.binary.resolve(strict=True), Path(tmp))
    with tempfile.TemporaryDirectory() as tmp:
        cancel_and_retry(args.binary.resolve(strict=True), Path(tmp))
