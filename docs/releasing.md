# Release procedure

## Build and verify

Protect main and restrict creation of v* tags to the owner. Block updates and deletion of these tags. Require review of workflow changes. Never put signing keys or publishing tokens in this repository.

Install Docker, squashfs-tools, rpm, rpm2cpio, cpio, libarchive-tools and zstd alongside the [build dependencies](../README.md#build-from-source). Cargo uses the host Rust toolchain in a pinned Ubuntu 22.04 container. The release build rejects imports above GLIBC_2.35 before UPX. Local development builds use the host libraries.

`mise run package` trains [separate PGO profiles](performance.md#desktop-profile-guided-optimization) for System and Bundled. Use a trusted checkout on an isolated Linux runner with the [desktop test environment](../.github/actions/setup/action.yml), `python3-xlib` for the system Python, `flock` and the matching Rust `llvm-tools-preview` component. Training runs the instrumented executables on the host under Xvfb. A failed training or profile merge stops packaging. For a local comparison without PGO, use `mise exec -- scripts/package.sh --no-pgo` in a separate checkout to keep its outputs separate. Tagged builds reject that option. The independent source archive rebuild still checks the ordinary portable build.

Update `docs/release-notes.md` and the example tag in `docs/verification.md` for the target version. Check the [upgrade and performance results](../CONTRIBUTING.md#release-checks-in-pull-requests) against the previous stable release selected by CI. Review `docs/appimage-notices.md` against the pinned runtime and its build recipe whenever the runtime changes. The draft job reads the release notes and notices from the tagged commit.

1. Review the dependency graph, [security model](../SECURITY.md) and [distribution notices](../THIRD_PARTY_NOTICES.md). Set the version in `Cargo.toml` to `X.Y.Z` for a stable release or `X.Y.Z-rc.N` for a release candidate (for example, `1.0.0-rc.1`). Update `Cargo.lock` to match.
2. Run `mise run check`, `mise run test:bundled` and `mise run coverage`. Commit reviewed changes before packaging.
3. Run `mise run package` from the checkout. Both editions are rebuilt from an export of the exact commit. Use only `dist/release/$(git rev-parse HEAD)/` and confirm the commit in SHA256SUMS. Both linux-x86_64 builds must go through the official pinned UPX with `-9 --no-lzma` and pass `upx -t`. A missing tool or compression failure stops packaging. Raw Cargo artifacts are intermediate files. Never distribute them or recompress a signed file.
4. Run `mise exec -- .github/scripts/test-package.sh` to validate the archives, rebuild both editions from the source archive and open a test image with each packed executable in Xvfb with Mesa lavapipe. On Linux, install the software Vulkan driver or point `VK_DRIVER_FILES` at its ICD manifest. Run `.github/scripts/test-desktop.sh "dist/release/$(git rev-parse HEAD)"` to test both standalone binaries and AppImages under Xvfb in Ubuntu 22.04, Ubuntu 24.04, Debian 12 and Debian 13. This uses AppImage extraction without FUSE. CI also checks both binaries with headless Weston and exercises native package installation, conflicts, desktop registration and removal on Ubuntu, Debian, Fedora and Arch Linux. Check real KDE and GNOME sessions separately and mount a trusted image. Verify cancellation, read-only mounting and unmounting.
5. After review, push a protected tag matching the version prefixed with `v` for the approved commit on main. The [release workflow](../.github/workflows/release.yml) creates a draft and marks release candidates as prereleases. Check this flag before publishing manually.

Keep the Cargo version in asset filenames. For `1.0.0-rc.1`, check that DEB and RPM packages report `1.0.0~rc.1-1` and the Arch package reports `1.0.0rc1-1`. Verify that each package manager ranks the candidate below `1.0.0-1` so users can upgrade to the stable release.

## Release contents

The release includes two source archives and six downloads per edition (standalone binary, binary tarball, AppImage, DEB, RPM and pacman package). Each of these fourteen files and `SHA256SUMS` has its own Sigstore bundle. The signing job selects only the exact fourteen versioned filenames. It recomputes the checksum list, signs the files with GitHub OIDC, verifies the exact repository, workflow, tag and issuer and attests all fourteen artifact digests. The identity and digests can be public. The separate write-enabled job checks the tag again before creating the 30-asset draft.

Before publishing, [verify the files](verification.md) and put direct download links to **both source archives** next to the bundled downloads at no additional charge. Keep the matching sources available for every distributed version. Do not move a released tag.

## DwarFS inputs

The system edition calls installed tools. The bundled edition embeds the unmodified executable produced by the official Universal wrapper's `--extract-wrapped-binary` option. Only the outer Studio executable is packed by our release task. It invokes the embedded payload as a separate process.

The Studio source archive contains the integration, extraction and packaging scripts. The DwarFS sources archive contains the original release source tarball, a snapshot of the tagged upstream repository with the Linux build instructions, static library sources, patches and [the input manifest](../packaging/dwarfs.lock). For 0.15.10 see [build.yml](https://github.com/mhx/dwarfs/blob/v0.15.10/.github/workflows/build.yml), [the container recipe](https://github.com/mhx/dwarfs/blob/v0.15.10/.docker/Dockerfile.alpine_x86_64) and [the Linux build script](https://github.com/mhx/dwarfs/blob/v0.15.10/.docker/build-linux.sh). Use the matching x86-64 Clang static Universal build with LibreSSL. Review upstream scripts before running them in an isolated builder.

When updating Universal, verify the upstream tag, release asset digest and extracted ELF digest. Update packaging/dwarfs.lock, the independent ELF check in build.rs, the CI system-tool bootstrap and notices together. Check the dependencies reported by all four tools against upstream build recipes, licenses and patches. Retest both editions. A checksum proves identity of a file but does not establish that a source set is complete. Confirm rebuildability and licensing of the combined distribution before publishing. See [GPLv3 sections 1, 5 and 6](https://opensource.org/license/gpl-3.0).

The source mirror is large, primarily because it includes Boost. Downloads are cached under the Cargo target directory and checked again on every use. Delete a corrupt cache entry to fetch it again. The helper is never downloaded when Studio runs.

## Third-party scan baseline

Betterleaks v2 scans the Studio source and both binary archives with the normal rules. No finding is accepted in those artifacts. Separately, CI checks every file in the upstream source mirror against the pinned SHA-256 manifest, rejects extra files and scans the mirror with redaction. Its public upstream test fixtures and examples include private test keys, example tokens and generic credential patterns. Betterleaks 2.0.3 reports 1,824 matches, including 39 high-confidence matches, and warns about intentionally malformed nested libarchive test archives.

Only the fingerprint of sorted rule IDs and finding locations is recorded. No matched values or raw reports belong in Git or release assets. Any change to the mirror hashes or scan baseline requires manual review. Do not regenerate the baseline just to make a failing run pass.

## Rebuilding Universal

Before publishing a new Universal version, extract the Studio and DwarFS source archives. From the extracted Studio tree, run `scripts/check-universal.sh /path/to/dwarfs-studio-VERSION-dwarfs-sources` in a disposable Linux build environment. The check verifies the input hashes against Studio’s manifest and builds a native Universal executable with a static copy of libfuse. It checks the linked library, creates an image, verifies its integrity and compares extracted bytes. The temporary build tree is removed on exit.

Install a recent C++ compiler, CMake, Ninja, Meson, pkg-config, GNU tar, xz and development files for fmt, libcrypto, libarchive, xxHash, Zstandard, LZ4, liblzma, Brotli and FLAC++. Limit concurrency with `CMAKE_BUILD_PARALLEL_LEVEL` (default 2). The native check uses host libraries for these dependencies. It does not reproduce the upstream Alpine toolchain or prove a byte-for-byte match.

To relink with a modified libfuse, unpack the verified inputs in a working directory and follow the build commands in `scripts/check-universal.sh` from the Boost step onwards. Apply your changes to the extracted FUSE tree before running Meson. Retain the output in `build/universal/dwarfs-universal` for standalone testing. The system edition binds just the tool executable into the sandbox for inspection, extraction and recompression. Install the tool names only after producing a fully static build. Check that `readelf -lW` lists no interpreter and `readelf -dW` lists no needed shared libraries. Linking only libfuse statically is insufficient. The bundled build verifies the original executable hash. To distribute a modified bundle, update the payload verification in `build.rs`, the build inputs, notices and corresponding source downloads.
