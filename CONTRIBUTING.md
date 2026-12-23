# Development

DwarFS Studio is a Rust library and a Linux desktop executable in one package. The build has no dependencies on adjacent checkouts. Cargo.lock fixes the dependency graph, and mise.lock records Linux x86-64 tool downloads and checksums. The CI compiler version comes from `package.rust-version`.

## Local setup

Install a Rust toolchain compatible with [Cargo.toml](Cargo.toml), mise 2026.12.16, a C compiler and the system packages in the [CI setup](.github/actions/setup/action.yml). Review mise.toml, mise.lock and the scripts before trusting a checkout.

```sh
rustup component add clippy rustfmt llvm-tools-preview
mise trust mise.toml
mise install --locked
mise run test:unit
mise run check
```

The package task fetches the locked dependencies for all targets because cargo-about resolves the full Cargo graph. It then generates the Linux runtime notices offline. The system integration suite also needs the static Linux tools from [DwarFS 0.15.10](https://github.com/mhx/dwarfs/releases/tag/v0.15.10) in /usr/bin, Bubblewrap, working unprivileged user namespaces and a temp directory with user xattrs. The `.github/scripts/install-dwarfs.sh` bootstrap script is for disposable GitHub runners. Use your distribution's package manager locally. Never run the test suite as root.

| Command | Purpose |
| --- | --- |
| `mise run dev` | Start the debug build |
| `mise run build` | Build and test the UPX-compressed system executable |
| `mise run build:bundled` | Verify Universal and build the compressed bundled executable |
| `mise run test:bundled` | Run Clippy and Nextest with the embedded payload |
| `mise run fmt` | Format the Rust sources |
| `mise run secrets` | Check the Betterleaks policy and scan tracked and non-ignored files with redaction and no provider validation |
| `mise run secrets:history` | Scan history reachable from HEAD, including merge patches and commit messages, in a full checkout |
| `mise run lint` | Check formatting, compilation, Clippy, dependency usage, desktop entry, shell scripts and workflows |
| `mise run test` | Run every test with Nextest |
| `mise run test:unit` | Run without the DwarFS integration group |
| `mise run test:integration` | Run the installed-tool tests only |
| `mise run test:i18n` | Check the Fluent catalogs and formatting |
| `mise run audit` | Check advisories, dependency bans, licenses and allowed sources |
| `mise run check` | Scan for secrets, lint, run all tests and audit dependencies |
| `mise run coverage` | Write coverage.lcov using llvm-tools, excluding generated keys and test-only modules |
| `mise run package` | Build Linux packages and archives under dist/release/COMMIT_SHA |

Standard `cargo test --locked --release` also works. Packaging requires a Git checkout with committed changes and the [release tools](docs/releasing.md#build-and-verify). Both binaries and the documentation come from the same temporary export of HEAD. Packaging ignores existing dist/bin files and untracked locales. The source and binary archives record the full commit in REVISION. Use `mise run build` for work in progress or an unpacked source archive. The default mise Rust flags remap Cargo and rustup locations to avoid embedding home paths. If you override RUSTFLAGS or use nonstandard tool directories, provide equivalent path remapping. The ci and bundled Nextest profiles save JUnit in separate directories under target/nextest/. The bundled feature takes an extracted ELF via DWARFS_UNIVERSAL. Use the mise tasks to obtain the pinned bytes. See [release inputs](docs/releasing.md) before updating them. Timeouts stop hung jobs and automatic test retries are disabled. The audit needs network access to refresh RustSec. Investigate duplicate versions with `cargo tree -d` before changing the lockfile. Review any new Git origin or license explicitly. Keep upstream license clarifications scoped to a package version and its actual license-file hash.

The default `desktop` feature enables GPUI Kit with GPUI Fast. Run `cargo test --locked --release --no-default-features` to exercise the application logic without the desktop dependencies.

## Code map

- `src/lib.rs` exposes the application state, browser model, options and command runner independently of GPUI.
- `src/main.rs` starts the app. `src/ui.rs` maps GPUI Kit events to state changes. Navigation, the image explorer and paged output live in `src/ui/navigation.rs`, `explorer.rs` and `log.rs`.
- `src/state.rs` owns the form and one background job. Keep blocking I/O off the UI thread. Worker lifecycle belongs in `src/state/jobs.rs`, queue persistence in `src/state/queue.rs` and image switching in `src/state/images.rs`. Use the state editing methods to preserve tree and selection invariants.
- `src/operations.rs` dispatches typed commands to the pack, inspect, extract, mount and attributes modules. `operations/process.rs` manages child processes and bounded output. `operations/paths.rs` checks destinations and publishes results atomically.
- `build.rs` generates keys from English Fluent messages. `src/locale.rs` formats messages. See [translation guidance](docs/translations.md).

## UI performance

Use `uv run --no-project python scripts/benchmark-ui.py 043620c HEAD` on Linux to compare two trusted, committed revisions. The script documents dependencies and prints JSON Lines. Its temporary builds instrument GPUI Fast and replace the packer with a timed trace. Only the benchmark uses these binaries. Validate image creation separately with real DwarFS tools.

Packing progress, file browsing and output have separate GPUI entities. The workspace holds the model and notifies the relevant view for local changes. Keep cached panel bounds explicit. Recheck the counts for the sidebar, tabs and status bar when changing the layout. The CPU draw timer does not measure GPU presentation.

## Secret scanning

The [project policy](.betterleaks.toml) extends the rules bundled with the pinned Betterleaks version. It checks home directories, literal credentials in settings and private filenames. Use `scripts/scan-secrets.sh fs PATH` to check a specific file, including an ignored file. The wrapper selects the config explicitly, disables inline allow markers and clears provider validation, analysis and ignore-file overrides. Keep real credentials out of fixtures and reports. The tests in the TOML file use synthetic values.

CI checks the working tree, Git history, diagnostic reports and Studio downloads. Upstream source archives use a separate scan with built-in rules, pinned input digests and an exact list of expected finding locations. Never exempt the entire archive or a test directory to silence a finding.

## Before submitting

Keep only original, unedited screenshots of the English UI in the repository. Check translated screens without committing additional images.

Include a test that would fail without the change. After packaging, run `mise exec -- .github/scripts/test-package.sh` to check the archives. With Xvfb, xauth, xdotool, system fonts, mkdwarfs, jq and Mesa lavapipe installed, run `.github/scripts/test-smoke.sh "dist/release/$(git rev-parse HEAD)"` to open an image in both editions. Run `mise run check` and `mise run test:bundled` and report any unavailable tools or skipped tests. For UI changes, verify both themes and the [supported languages](docs/translations.md#available-languages) at 780 × 520 and 1120 × 744. Exercise scrolling, keyboard search, cancellation, error recovery and long filenames. Use disposable files for attribute writes and a trusted test image for manual mount tests. Confirm that the mount disappears after unmounting.

The required `check` job verifies the results of every planned job. For pull requests, [the base branch policy](.github/scripts/pr-impact.py) compares the actual merge tree with its first parent. Edits to existing guides on the allowlist run documentation checks, lint and audit. New files, deletions, mode changes, notices and unknown paths require the full plan. A missing policy or unexpected parent selects the full plan. JUnit excludes captured output and diagnostic files pass a secret scan before upload. CI runs on pull requests, pushes to main with changes beyond Markdown and screenshots, manual runs and a weekly schedule. Manual and scheduled runs also collect coverage. Release preparation is described in the [release guide](docs/releasing.md).

The audit job lists unmaintained crates in the GitHub Actions summary, including transitive dependencies. Review their dependency paths with `cargo tree -i <crate>`. The existing cargo-deny policy still rejects unmaintained direct dependencies and known vulnerabilities.

## Release checks in pull requests

CI selects the highest published stable version below the candidate in Cargo.toml. The [baseline script](.github/scripts/fetch-baseline.sh) verifies the signed checksums before sharing packages with the installation and performance jobs. When preparing a stable release, CI also verifies the highest published RC for that version if one exists. Installation tests upgrade each edition independently from both starting points and verify saved settings and pending jobs. Performance comparisons keep the stable baseline.

The [saved settings](tests/fixtures/upgrade) exercise the on-disk format independently of the release selected by CI. They were saved by 0.1.1 in an isolated profile with synthetic paths, a German interface and two queued jobs with integrity checks enabled. Preserve these files when changing the writer. The normal Rust test suite checks that the reader preserves the profile and that the jobs run only after an explicit start.

System and Bundled PGO training run in parallel with a separate source rebuild. Each job exports a checksum for the same source archive. Assembly checks these inputs before publishing the artifacts used by X11, Wayland, installation and performance tests. Rerunning a failed GUI job uses the packaged files from that run.

For a follow-up commit in the same repository and PR, [the reuse check](.github/scripts/reusable-build.sh) looks for a matching seven-day artifact from successful Rust, build and package jobs. The key ignores only the contents of the listed guides and downstream test drivers. Paths and file modes still count. CI verifies both binary hashes, repackages the current tree and runs all downstream checks. If the planning job cannot retrieve and verify those binaries, it selects fresh builds. Forks cannot import another run's binaries.

**Retrying a failed job.** While its inputs are available, rerun the failed job and its dependents. The intermediate builds, copied binaries and upgrade baseline expire after one day. The packaged test downloads last seven days. If an input has expired or was deleted, choose **Re-run all jobs** to repeat planning and regenerate the inputs. Retrying only the consumer will keep failing. This also applies to the unsigned release files needed for signing.

The test job uses Mr. Boxington on PRs and main. PRs only restore the GitHub cache. Only successful pushes to main can populate it. Tagged releases build all editions and the source archive from scratch without importing PR binaries or restoring the shared compiler cache.

CI runs the recovery tests on a disposable 8 MiB tmpfs. They cancel creation at the verification boundary, exhaust the restore filesystem, check the original and retry after freeing space. Do not fill the host filesystem to reproduce this test. The tests do not simulate power loss.

See [performance checks](docs/performance.md) for the measurement protocol and thresholds.

## GUI workflow checks

The X11 job runs both packaged executables in separate Xvfb sessions. To repeat a flow on a trusted Linux build, install the desktop test prerequisites plus `python3-xlib` and `xclip`. Run from the checkout with a private X server and clipboard.

```sh
.github/scripts/run-xvfb.sh 1280x900 timeout -k 10 180 /usr/bin/python3 -B .github/scripts/gui-flows.py /path/to/studio.bin
```

The driver uses the English 1120×744 layout. It creates an image through Studio, verifies it with dwarfsck, selects one file, checks the exact extracted paths and bytes and compares two images using the copied SHA-256 report. A separate run pauses the test process's own packer via a Linux pidfd so the user can click Cancel before publication. The driver checks staging cleanup and retries from the same form without re-entering either path. The restored file must match the generated input. Keep the runner isolated from real user sessions and use only synthetic data.
