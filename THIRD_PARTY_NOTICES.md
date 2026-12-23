# Third-party notices

The [MIT license](LICENSE) applies to DwarFS Studio's own code. Other components retain their licenses and copyrights.

## Where to find the notices

The binary tarballs include notices under `share/doc/dwarfs-studio/`. Native packages install them under `/usr/share/doc/dwarfs-studio/`. For a standalone `.bin`, obtain and retain the notices from the binary tarball for the same version and edition.

The AppImage contains the same notices under `usr/share/doc/dwarfs-studio/` inside the image. It also includes `appimage-runtime.LICENSE` for the [Type 2 runtime](https://github.com/AppImage/type2-runtime/releases/tag/20251108) and links to the terms for its statically linked dependencies. Run a verified AppImage with `--appimage-extract` to read these files under `squashfs-root/` without mounting the image. See [runtime sources and license texts](docs/appimage-notices.md), including mimalloc.

## Linked software

The Linux binary archive includes `DEPENDENCY_LICENSES.txt` under `share/doc/dwarfs-studio/`. It is generated from the locked Linux dependency graph using cargo-about and [about.toml](https://github.com/Retengart/dwarfs-studio/blob/main/about.toml). The source archive includes Cargo.lock and the configuration used to generate those notices.

[GPUI Kit](https://crates.io/crates/gpui-kit/1.1.0) and [GPUI Fast](https://crates.io/crates/gpui-fast/0.1.24) are distributed under Apache-2.0. See `GPUI-FAST-LICENSE` for the upstream Zed Industries and Longbridge notices. The bundled GPUI Kit icon set includes Lucide and Feather icons. See `LICENSE-LUCIDE` for the ISC and MIT notices.

To obtain the corresponding source of the Rust dependencies, extract the matching source archive and run `cargo vendor --locked vendor` from its root. This downloads dependency sources at the revisions specified by Cargo.lock. The packaged license notices and upstream license terms remain applicable.

## UPX

Both executables are packed with the official unmodified [UPX 5.3.1](https://github.com/upx/upx/releases/tag/v5.3.1) using its [special exception for compressed executables](https://github.com/upx/upx/blob/v5.3.1/LICENSE). See UPX-LICENSE and UPX-COPYING next to the installed notices. The decompressor stub is unmodified.

## DwarFS Universal

The system edition runs separately installed DwarFS programs. The bundled edition contains the extracted, unmodified Linux x86-64 executable payload of [DwarFS Universal 0.15.10](https://github.com/mhx/dwarfs/releases/tag/v0.15.10) by Marcus Holland-Moritz and contributors. It runs as a separate process. Its [license notice](https://github.com/mhx/dwarfs/blob/v0.15.10/LICENSE) identifies MIT and GPL components. Studio's MIT license does not replace those terms.

See DWARFS-LICENSE, DWARFS-DEPENDENCY-LICENSES.txt, GPL-3.0.txt and SOURCE_CODE.txt in the bundled archive. The matching `dwarfs-studio-VERSION-dwarfs-sources.tar.gz` download contains the DwarFS release source, upstream build tree, pinned dependency sources and patches. Retain the accompanying copyright and license notices when redistributing. The Studio source archive contains both editions' build and packaging scripts.

DwarFS Universal links libfuse 3.18.2 under LGPL 2.1. The library license and notices accompany the bundled binary in `DWARFS-DEPENDENCY-LICENSES.txt`. You may modify the library and relink Universal. See [the build instructions](docs/releasing.md#rebuilding-universal) and the matching DwarFS source archive.

## External programs

Bubblewrap, findmnt and fusermount3 are separate system programs. File selection uses XDG Desktop Portal over the session bus. Those components are not shipped in the application archives.
