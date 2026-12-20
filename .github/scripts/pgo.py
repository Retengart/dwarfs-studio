"""Exercise an instrumented desktop build and compare independent test images."""

import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from performance import benchmark, check_regressions, fixture, measure, pack


def train(app, window_id):
    from Xlib import X, display, protocol

    def x(*args):
        subprocess.run(["xdotool", *args], check=True, timeout=10)

    wid = str(window_id)
    x("windowfocus", wid)
    x("mousemove", "--window", wid, "500", "340", "click", "--repeat", "12", "5")
    x("key", "ctrl+f")
    x("type", "sample-1")
    time.sleep(1)
    x("key", "ctrl+a", "BackSpace")
    time.sleep(0.5)
    # SIGTERM would skip LLVM's exit handler. Xvfb has no window manager.
    server = display.Display()
    window = server.create_resource_object("window", window_id)
    window.send_event(
        protocol.event.ClientMessage(
            window=window,
            client_type=server.intern_atom("WM_PROTOCOLS"),
            data=(32, [server.intern_atom("WM_DELETE_WINDOW"), X.CurrentTime, 0, 0, 0]),
        )
    )
    server.sync()
    server.close()
    if app.wait(timeout=20) != 0:
        raise RuntimeError("Training process did not exit cleanly")


def large_image(work):
    # 65,536 paths with a shared prefix over 2 KiB exhaust the 128 MiB
    # index budget without writing a million files on the runner.
    source = work / "large"
    folder = source.joinpath(*["x" * 230] * 9)
    folder.mkdir(parents=True)
    for i in range(65536):
        (folder / f"entry-{i}.txt").touch()
    return pack(work, source)


if __name__ == "__main__":
    os.environ.pop("WAYLAND_DISPLAY", None)
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        if sys.argv[1] == "train":
            source = work / "training"
            source.mkdir()
            for i in range(8192):
                (source / f"sample-{i}.txt").write_text(f"Sample {i}\n")
            measure(Path(sys.argv[2]), pack(work, source), train=train)
        elif sys.argv[1] == "compare":
            binaries = Path(sys.argv[2])
            failures = benchmark(
                binaries, "ThinLTO", fixture(work), 4096, "pgo-small.json"
            )
            large = work / "holdout"
            large.mkdir()
            failures.extend(
                benchmark(
                    binaries, "ThinLTO", large_image(large), 65536, "pgo-large.json"
                )
            )
            check_regressions(failures)
        else:
            raise SystemExit("Expected train or compare")
