# Release performance checks

CI compares System and Bundled with the same editions from the highest stable release below the version in Cargo.toml. The [baseline script](../.github/scripts/fetch-baseline.sh) skips drafts, prereleases and the candidate itself. It verifies the signature on SHA256SUMS against the release workflow and tag, then checks each download. Each edition uses the same machine, Xvfb display, Mesa lavapipe driver and DwarFS image with 4,096 small files across 64 folders.

Each run starts a new process with a private configuration. After one warmup per binary, the test alternates launch order for five rounds and compares the medians. A candidate fails a metric only if the median increases by **both** limits below.

| Metric | Measurement | Relative increase | Absolute increase |
| --- | --- | ---: | ---: |
| `open_ms` | Launch to a visible process window and successful tree load recorded in the recent image list | 50% | 250 ms |
| `rss_mib` | Studio's resident memory 750 ms after opening the image | 25% | 32 MiB |
| `peak_rss_mib` | Studio's Linux resident memory high-water mark through the same point | 25% | 32 MiB |

The initial limits allow for runner noise. A crash or failure to open the image within 25 seconds fails the check. Review the raw runs in `performance.json` before adjusting a threshold. The report includes the reference tag, binary hashes, warmups, measured runs, medians and failed metrics. Check the reference tag before comparing results from different CI runs.

Measurements include UPX startup and software rendering. The memory figures cover the Studio process, including shared pages, and exclude child processes, Xvfb and dedicated GPU memory. File and shader caches can remain warm across launches. This workload does not measure compression throughput, frame latency or system-wide peak memory. See [the instrumented UI benchmark](../scripts/benchmark-ui.py) for separate rendering experiments.

## Repeat a comparison

Use an isolated Linux x86-64 runner with the [desktop test environment](../.github/actions/setup/action.yml), Python 3, curl, coreutils, jq, Cosign and an authenticated GitHub CLI. From the candidate checkout, fetch the reference into a new directory. Pass both trusted candidate `.bin` downloads in a separate directory. The benchmark writes its report in the working directory.

```sh
.github/scripts/fetch-baseline.sh previous
bash .github/scripts/test-performance.sh /path/to/candidate-downloads previous
```

## UPX cost, scrolling and memory over time

Outside tagged releases, the CI performance job also publishes `desktop-measurements` after a successful scan. Tagged releases retain the mandatory stable comparison and skip these exploratory runs. Use the same desktop environment as above with system Python, `python3-xlib` and the pinned UPX. Run from the checkout with verified System and Bundled downloads.

```sh
mise exec -- .github/scripts/test-desktop-bench.sh /path/to/candidate-downloads quick
```

- `upx.json` compares the packed download with a copy unpacked by `upx -d`. Both variants have the same compiler options and PGO training. The test records file sizes, hashes, five alternating launches per variant after warmup and the same startup and RSS metrics as the release comparison. The unpacked copy is a benchmark input only.
- `viewport-system.json` and `viewport-bundled.json` record the time from a synthetic wheel event until two strips of filename pixels change. Every pass scrolls down and back to the original rows. A missing update or an incorrect return position fails the run. The median and p95 include X11 communication and polling at roughly 2 ms intervals. They do not measure physical display latency or frame rate.
- Each pass samples Studio RSS and proportional set size (PSS) after settling. Growth is the last sample minus a warmup pass. Shared memory, caches and allocator behavior can affect these values. Inspect the series before attributing growth to a leak.

Quick runs use 10,000 files and three passes of 24 events. Scheduled and manual CI use `full` with 100,000 files and twenty passes of 120 events per edition. These comparisons report observations without applying the stable-release thresholds to UPX or scrolling.

## Creation, restoration and content checks

[Studio operations](../.github/workflows/operations.yml) runs a private benchmark module against the committed Rust library and system DwarFS. It uses a temporary export of HEAD and the release profile without GPUI, UPX or desktop PGO. The runner needs the pinned Rust toolchain, system DwarFS and working Bubblewrap. Run `python3 .github/scripts/operations-bench.py --full` for five rounds on 8,192 files or omit `--full` for two rounds on 512 files.

The generated tree mixes random data, independent duplicate copies and repetitive text. Each round creates a level 1 image with integrity verification, extracts it, verifies the restored paths and bytes, then checks an equal-size edit, a removal and an addition by SHA-256. The duplicate scan verifies group, copy and byte totals. A wrong result fails the benchmark even if the command succeeded.

The `operations-bench` artifact contains a summary and raw samples. Logical MiB/s divides the size of the original tree by elapsed operation time, even for comparisons that read two sources. It is not disk bandwidth. The sampler adds RSS across the Rust test process and its descendants using Linux `/proc` about every 5 ms plus sampling overhead. Shared pages may count twice and short peaks can be missed. Check the number of runs with observed child processes.

## Desktop profile-guided optimization

Release packaging enables PGO on top of ThinLTO for System and Bundled. Run [Desktop PGO](../.github/workflows/pgo.yml) on a branch to compare portable binaries with and without PGO from the same commit. The workflow also runs on pull requests that change the PGO build or training scripts.

To build the two PGO executables individually, use the same Jammy builder as packaging. With the [desktop prerequisites](../.github/actions/setup/action.yml), Python Xlib for the system interpreter and the matching Rust llvm-tools-preview installed, run the following in a fresh checkout on a Linux x86-64 runner.

```sh
export CARGO_TARGET_DIR="$PWD/target" STUDIO_PORTABLE=1
cargo fetch --locked --target x86_64-unknown-linux-gnu
docker build -t dwarfs-studio:jammy - <packaging/linux-x86_64.Dockerfile
mise exec -- scripts/build.sh system --pgo
mise exec -- scripts/build.sh bundled --pgo
```

Each edition trains its own instrumented executable on 8,192 generated files under Xvfb. Use a trusted checkout on an isolated runner because training executes the program on the host. PGO builds sharing a Cargo target directory use `flock` to serialize training and publication. The driver opens the tree, scrolls, sends a search and closes the window normally so LLVM can write the profile. The second build uses that profile before the usual ABI and UPX checks. Profiles stay on the build runner.

The comparison uses the 4,096-file fixture and a separate image with 65,536 paths longer than 2 KiB to exercise the SQLite index. The `pgo-measurements` artifact contains timings, memory, byte counts and hashes for each pair. The existing regression limits apply to these comparisons. Passing them alone does not establish a speedup.

## Tree name sorting

[Browser tree memory](../.github/workflows/tree-memory.yml) compares with the pre-optimization commit `b4d35f4`. Run `python3 .github/scripts/tree-memory.py --full` in a checkout with that ancestor, or omit `--full` for a 1,024-file smoke test. Both revisions use the same test driver and alternate execution order. Each full scenario uses one million files per tree, three runs and a fresh process for each sample.

The name query includes filtering by extension, visiting disk paths and sorting by basename across all tabs. The shuffled scenario uses 16 directories with repeated names in different orders. Every result ID is checked, including ties. An ordered input alone would miss the cost of sorting unordered paths.

The driver resets its own Linux RSS high-water mark immediately before the name query. The summary distinguishes the peak during the query, the increase over the preceding size query and the maximum over all stages. A full run fails if the median peak during name sorting grows by more than both 16 MiB and 10% relative to the baseline. This is a regression check on the process, separate from the shared tree budget. The driver writes raw samples and the comparison table before reporting a memory regression.
