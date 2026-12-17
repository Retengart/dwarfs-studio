# Third-party notices

The [MIT license](LICENSE) applies to DwarFS Studio's own code. Other components retain their licenses and copyrights.

## Linked software

The Linux binary archive includes `DEPENDENCY_LICENSES.txt` under `share/doc/dwarfs-studio/`. It is generated from the locked Linux dependency graph using cargo-about and [about.toml](https://github.com/Retengart/dwarfs-studio/blob/main/about.toml). The source archive includes Cargo.lock and the configuration used to generate those notices.

The program links the following upstream components from their original repositories.

- [libcosmic, cosmic-config, cosmic-config-derive and cosmic-theme](https://github.com/pop-os/libcosmic/tree/b3ce212e93c56e12686626cbf28c9b8a845be7e0) are distributed under [MPL 2.0](https://github.com/pop-os/libcosmic/blob/b3ce212e93c56e12686626cbf28c9b8a845be7e0/LICENSE). The linked source tree is the exact unmodified revision used by this release. Follow its iced and cosmic-icons submodule links for those sources.
- [COSMIC icons](https://github.com/pop-os/cosmic-icons/tree/343c007f37cd71716e68f01c43ecf2764b7f7c47) by System76 and contributors are licensed under CC BY-SA 4.0. The upstream [font resources](https://github.com/pop-os/libcosmic/tree/b3ce212e93c56e12686626cbf28c9b8a845be7e0/res) include Open Sans and Noto under the SIL Open Font License.
- The [window_clipboard repository](https://github.com/pop-os/window_clipboard) includes the dnd and mime subcrates under its MIT license.

To obtain the corresponding source of the Rust dependencies, extract the matching source archive and run `cargo vendor --locked vendor` from its root. This downloads dependency sources at the revisions specified by Cargo.lock. The packaged license notices and upstream license terms remain applicable.

## UPX

Both executables are packed with the official unmodified [UPX 5.3.0](https://github.com/upx/upx/releases/tag/v5.3.0) using its [special exception for compressed executables](https://github.com/upx/upx/blob/v5.3.0/LICENSE). See UPX-LICENSE and UPX-COPYING next to the installed notices. The decompressor stub is unmodified.

## DwarFS Universal

The system edition runs separately installed DwarFS programs. The bundled edition contains the extracted, unmodified Linux x86-64 executable payload of [DwarFS Universal 0.15.10](https://github.com/mhx/dwarfs/releases/tag/v0.15.10) by Marcus Holland-Moritz and contributors. It runs as a separate process. Its [license notice](https://github.com/mhx/dwarfs/blob/v0.15.10/LICENSE) identifies MIT and GPL components. Studio's MIT license does not replace those terms.

See DWARFS-LICENSE, GPL-3.0.txt and SOURCE_CODE.txt in the bundled archive. The matching `dwarfs-studio-VERSION-dwarfs-sources.tar.gz` download contains the DwarFS release source, upstream build tree, pinned dependency sources and patches. Retain the accompanying copyright and license notices when redistributing. The Studio source archive contains both editions' build and packaging scripts.

## External programs

Bubblewrap, findmnt and fusermount3 are separate system programs. File selection uses XDG Desktop Portal over the session bus. Those components are not shipped in the application archives.
