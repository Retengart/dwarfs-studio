# Third-party notices

The [MIT license](LICENSE) applies to DwarFS Studio's own code. Other components retain their licenses and copyrights.

## Linked software

The Linux binary archive includes `DEPENDENCY_LICENSES.txt` under `share/doc/dwarfs-studio/`. It is generated from the locked Linux dependency graph using cargo-about and [about.toml](https://github.com/Retengart/dwarfs-studio/blob/main/about.toml). The source archive includes Cargo.lock and the configuration used to generate those notices.

The program links the following upstream components from their original repositories.

- [libcosmic, cosmic-config, cosmic-config-derive and cosmic-theme](https://github.com/pop-os/libcosmic/tree/b3ce212e93c56e12686626cbf28c9b8a845be7e0) are distributed under [MPL 2.0](https://github.com/pop-os/libcosmic/blob/b3ce212e93c56e12686626cbf28c9b8a845be7e0/LICENSE). The linked source tree is the exact unmodified revision used by this release. Follow its iced and cosmic-icons submodule links for those sources.
- [COSMIC icons](https://github.com/pop-os/cosmic-icons/tree/343c007f37cd71716e68f01c43ecf2764b7f7c47) by System76 and contributors are licensed under CC BY-SA 4.0. The upstream [font resources](https://github.com/pop-os/libcosmic/tree/b3ce212e93c56e12686626cbf28c9b8a845be7e0/res) include Open Sans and Noto under the SIL Open Font License.
- The [window_clipboard repository](https://github.com/pop-os/window_clipboard) includes the dnd and mime subcrates under its MIT license.

To obtain the corresponding source of the Rust dependencies, extract the matching source archive and run `cargo vendor --locked vendor` from its root. This downloads dependency sources at the revisions specified by Cargo.lock. The packaged license notices and upstream license terms remain applicable.

## External programs

DwarFS Studio invokes [DwarFS](https://github.com/mhx/dwarfs), Bubblewrap, findmnt and fusermount3 as separate system programs. File selection uses XDG Desktop Portal over the session bus. The external tools are installed independently and are not shipped in the application archives. See the [DwarFS licensing information](https://github.com/mhx/dwarfs/blob/v0.15.10/LICENSE) for the licensing of its readers, writers and tools.
