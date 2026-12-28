"""Compare two trusted committed versions of DwarFS Studio on Linux.

Run from the repo root after cargo fetch --locked for each revision:
    uv run --no-project python scripts/benchmark-ui.py 043620c HEAD > result.jsonl

Requires rustup, Xvfb, xauth, xdotool, ImageMagick, Vulkan and system DwarFS.
Close competing loads. All instrumentation, image data and builds are temporary.
Coordinates target the English 1120 x 744 UI. Each revision uses its locked
gpui-fast version. Revalidate coordinates after layout changes. Never ship
these binaries. A fake compression producer streams ten updates a second
with a diagnostic every 2.5 seconds.

Each JSON row reports process CPU % (100 = one core), end RSS/PSS in MiB,
CPU draw_roots p50/p95/p99 in ms including marker overhead (no GPU present),
frame count, layout totals [views built/reused, nodes created/reused] and
component calls. CPU excludes child processes and the virtual display server.
"""

import collections
import contextlib
import json
import math
import os
import shutil
import subprocess as sp
import sys
import tempfile
import time
import tomllib
from pathlib import Path


def build(source, work):
    lock = tomllib.loads((source / "Cargo.lock").read_text())
    (version,) = [p["version"] for p in lock["package"] if p["name"] == "gpui-fast"]
    gpui = work / f"gpui-fast-{version}"
    if not gpui.exists():
        registry = (
            Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "registry/src"
        )
        shutil.copytree(next(registry.glob(f"*/{gpui.name}")), gpui)
        path = gpui / "src/fast/stats.rs"
        gate = '#[cfg(any(test, feature = "test-support"))]'
        head, tail = path.read_text().split("impl TaffyLayoutEngine {", 1)
        path.write_text(head + "impl TaffyLayoutEngine {" + tail.replace(gate, "", 2))
        path = gpui / "src/window.rs"
        hook = """self.layout_engine.as_mut().unwrap().reset_stats();
            let bench_time = std::time::Instant::now();
            self.draw_roots(cx);
            let ns = bench_time.elapsed().as_nanos();
            let st = self.layout_engine.as_ref().unwrap().stats();
            eprintln!("FRAME {ns} {} {} {} {}", st.views_built, st.views_reused, st.nodes_created, st.nodes_reused);"""
        assert path.read_text().count("self.draw_roots(cx);") == 1
        path.write_text(path.read_text().replace("self.draw_roots(cx);", hook))
    cargo = sp.check_output(["rustup", "which", "cargo"], text=True).strip()
    os.environ.update(
        RUSTC=str(Path(cargo).with_name("rustc")),
        RUSTDOC=str(Path(cargo).with_name("rustdoc")),
        RUSTC_WRAPPER="",
        RUSTC_WORKSPACE_WRAPPER="",
    )
    sp.run(
        [
            cargo,
            "build",
            "--offline",
            "--release",
            "--manifest-path",
            str(source / "Cargo.toml"),
            "--target-dir",
            str(work / "target"),
            "--config",
            f'patch.crates-io.gpui-fast.path="{gpui}"',
        ],
        check=True,
    )


def instrument(source, work):
    trace = work / "pack-trace"
    trace.write_text(
        "#!"
        + sys.executable
        + """
import time,sys
start=time.monotonic()
for n in range(650):
    if n%25==0:print('\\rI diagnostic marker', n)
    print(f'\\r--------\\n2 dirs, 0/0 soft/hard links, {n}/650 files, 0 other\\noriginal size: 2 GiB, hashed: 0 B (0 files, 0 B/s)\\nscanned: {n} MiB (1 files, 0 B/s)\\nsaved by deduplication: 3 MiB (1 files), saved by segmenting: 2.5 MiB\\nfilesystem: 2 GiB in 650 blocks (8 chunks, 2 inodes)\\ncompressed filesystem: {n} blocks/{n} MiB written, using 50 MiB of RAM\\n====  = {n//7}% -',flush=True)
    time.sleep(max(0,start+(n+1)*0.1-time.monotonic()))
sys.exit(1)
"""
    )
    trace.chmod(0o700)
    f = source / "src/operations.rs"
    assert f.read_text().count('"/usr/bin/mkdwarfs"') == 1
    f.write_text(f.read_text().replace('"/usr/bin/mkdwarfs"', json.dumps(str(trace))))
    for file, name, method in [
        ("view", "Gui", "render"),
        ("sidebar", "Sidebar", "sidebar"),
        ("sidebar", "Tabs", "tabs"),
        ("packing", "PackingProgress", "pack_view"),
        ("log", "OutputPanel", "log_view"),
        ("log", "StatusBar", "status_bar"),
        ("explorer", "ImageBrowser", "explorer"),
    ]:
        f = source / f"src/ui/{file}.rs"
        text = f.read_text()
        anchor = f"impl Render for {name} "
        if anchor in text:
            i = text.index("fn render(", text.index(anchor))
        else:
            i = text.index("fn " + method + "(")
        i = text.index("{", i) + 1
        f.write_text(text[:i] + f'\n eprintln!("CALL {name}");\n' + text[i:])


def x(*args):
    return sp.check_output(["xdotool", *map(str, args)], text=True, timeout=12).strip()


def click(w, x1, y1):
    x("mousemove", "--window", w, x1, y1, "click", 1)
    time.sleep(0.15)


@contextlib.contextmanager
def app(work, binary, image=None, recent=()):
    config = work / "config" / "dwarfs-studio"
    config.mkdir(parents=True, exist_ok=True)
    (config / "library.json").write_text(
        json.dumps({"locale": "en", "remember": bool(recent), "recent": recent})
    )
    with open(work / "events", "w+b") as log:
        proc = sp.Popen(
            [binary, *([image] if image else [])],
            stderr=log,
            stdout=log,
            env={
                **os.environ,
                "XDG_CONFIG_HOME": str(config.parent),
                "LANG": "C.UTF-8",
            },
        )
        try:
            wid = x(
                "search", "--sync", "--onlyvisible", "--name", "DwarFS Studio"
            ).splitlines()[0]
            x("windowfocus", wid)
            time.sleep(2)
            if b"FRAME " not in os.pread(log.fileno(), log.tell(), 0):
                raise RuntimeError("No instrumented startup frames. Check the gpui-fast patch.")
            yield proc.pid, wid, log
        finally:
            proc.terminate()
            proc.wait(timeout=10)


def memory(pid):
    fields = Path(f"/proc/{pid}/smaps_rollup").read_text().splitlines()
    return {
        f.split(":")[0]: round(int(f.split()[1]) / 1024, 2)
        for f in fields
        if f.startswith(("Rss:", "Pss:"))
    }


def ticks(pid):
    s = Path(f"/proc/{pid}/stat").read_text().split()
    return sum(map(int, s[13:15])) / os.sysconf("SC_CLK_TCK")


def measure(session, name, action):
    pid, wid, log = session
    pos = log.tell()
    start = time.monotonic()
    t = ticks(pid)
    action(wid)
    wall = time.monotonic() - start
    cpu = ticks(pid) - t
    end = log.tell()
    mem = memory(pid)
    text = os.pread(log.fileno(), end - pos, pos).decode(errors="replace")
    frames = [
        list(map(int, l.split()[1:]))
        for l in text.splitlines()
        if l.startswith("FRAME ")
    ]
    calls = collections.Counter(
        l.split()[1] for l in text.splitlines() if l.startswith("CALL ")
    )
    ms = sorted(f[0] / 1e6 for f in frames)
    row = dict(
        scenario=name,
        seconds=round(wall, 3),
        cpu=round(100 * cpu / wall, 2),
        **mem,
        frames=len(ms),
        draw_ms=[round(ms[math.ceil(q * len(ms)) - 1], 4) for q in [0.5, 0.95, 0.99]]
        if ms
        else [],
        layout=[sum(x) for x in list(zip(*frames))[1:]],
        calls=calls,
    )
    print(json.dumps(row), flush=True)


def pack(work, binary):
    (work / "in").mkdir(exist_ok=True)
    for mode in ("hidden", "visible"):
        with app(work, binary) as session:
            if mode == "hidden":
                measure(session, "idle", lambda w: time.sleep(60))
            _, w, log = session
            click(w, 430, 262)
            x("type", "--delay", 4, work / "in")
            click(w, 430, 337)
            x("type", "--delay", 4, work / "fake.dwarfs")
            time.sleep(0.5)
            click(w, 365, 590)
            x("mousemove", 5, 5)
            time.sleep(1)
            if b"CALL PackingProgress" not in os.pread(log.fileno(), log.tell(), 0):
                raise RuntimeError("Packing did not start")
            if mode == "visible":
                click(w, 1068, 728)
                x("mousemove", 5, 5)
            time.sleep(1)
            sp.run(["import", "-window", w, work / f"{mode}.png"], check=True)
            measure(session, mode, lambda w: time.sleep(60))
            if mode == "visible" and b"CALL OutputPanel" not in os.pread(
                log.fileno(), log.tell(), 0
            ):
                raise RuntimeError("Output panel did not open")


def browse(work, binary):
    paths = [str(work / f"{i}.dw") for i in range(10)]
    for p in paths:
        if not Path(p).exists():
            os.link(work / "tree.dwarfs", p)
    folder = work / "tree"
    with app(folder, binary, paths[0], paths) as session:

        def search(w):
            x("key", "ctrl+f")
            for query in (
                "099999",
                "012345",
                "SAMPLE-00",
                "nonsense",
                "008001",
                "042300",
            ):
                x("key", "ctrl+a")
                x("type", "--delay", 20, query)
                time.sleep(0.45)

        def scroll(w):
            x("key", "ctrl+a", "BackSpace")
            x("mousemove", "--window", w, 500, 340)
            time.sleep(0.5)
            x("click", "--repeat", 120, "--delay", 30, 5)
            time.sleep(0.5)

        def resize(w):
            for i in range(60):
                x("windowsize", w, 900 + (i % 15) * 15, 620 + (i % 15) * 8)
                time.sleep(0.05)
            x("windowsize", w, 1120, 744)
            time.sleep(0.6)

        def tabs(w):
            for i in range(1, 10):
                click(w, 68, 378)
                click(w, 956, 293 + 32 * i)
                time.sleep(0.55)
            if (
                json.loads((folder / "config/dwarfs-studio/library.json").read_text())[
                    "recent"
                ]
                != paths[::-1]
            ):
                raise RuntimeError("Unexpected recent tabs, check click coordinates")

        def switch(w):
            for i in range(20):
                click(w, 242 + 72 * (i % 10), 58)

        for action in (search, scroll, resize, tabs, switch):
            measure(session, action.__name__, action)
            sp.run(
                ["import", "-window", session[1], folder / f"{action.__name__}.png"],
                check=True,
            )


def run():
    if len(sys.argv) != 3:
        raise SystemExit("Pass two trusted Git revisions. See module docstring.")
    revs = [
        sp.check_output(
            ["git", "rev-parse", "--verify", "--end-of-options", r + "^{commit}"],
            text=True,
        ).strip()
        for r in sys.argv[1:]
    ]
    with tempfile.TemporaryDirectory(prefix="studio-benchmark-") as tmp:
        work = Path(tmp)
        for index, rev in enumerate(revs):
            source = work / f"source-{index}"
            source.mkdir()
            archive = sp.check_output(
                [
                    "git",
                    "archive",
                    rev,
                    "Cargo.toml",
                    "Cargo.lock",
                    "assets",
                    "src",
                    "locales",
                    "build.rs",
                ]
            )
            sp.run(["tar", "-xmf", "-", "-C", source], input=archive, check=True)
            instrument(source, work)
            build(source, work)
            shutil.copy(work / "target/release/dwarfs-studio", work / f"binary-{index}")
        data = work / "in"
        data.mkdir()
        for i in range(100000):
            (data / f"sample-{i:06}.txt").touch()
        sp.run(
            [
                "/usr/bin/mkdwarfs",
                "-i",
                data,
                "-o",
                work / "tree.dwarfs",
                "-l",
                "0",
                "--no-history",
            ],
            check=True,
            stdout=sys.stderr,
        )
        shutil.rmtree(data)
        for index, rev in enumerate(revs):
            print(json.dumps({"revision": rev}), flush=True)
            sp.run(
                [
                    "xvfb-run",
                    "-a",
                    "-s",
                    "-screen 0 1280x850x24",
                    sys.executable,
                    "-c",
                    (
                        "import runpy,sys; b=runpy.run_path(sys.argv[1]); "
                        "b['drive'](sys.argv[2],sys.argv[3])"
                    ),
                    __file__,
                    work,
                    work / f"binary-{index}",
                ],
                check=True,
            )


def drive(directory, executable):
    work = Path(directory)
    binary = Path(executable)
    pack(work, binary)
    browse(work, binary)


if __name__ == "__main__":
    run()
