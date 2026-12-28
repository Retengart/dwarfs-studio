# ![DwarFS Studio](.github/social-preview.png)

[![Linux CI](https://github.com/Retengart/dwarfs-studio/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Retengart/dwarfs-studio/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/Retengart/dwarfs-studio)](https://github.com/Retengart/dwarfs-studio/releases/latest)

Create compressed [DwarFS](https://github.com/mhx/dwarfs) images, compare them with local folders and restore selected files. Browse large directory trees, search for duplicates or mount a trusted image read-only. The Linux desktop interface runs on X11 and Wayland. Studio supports [15 languages](docs/translations.md#available-languages), including a right-to-left layout for Arabic.

**[Stable download for Linux x86-64](https://github.com/Retengart/dwarfs-studio/releases/latest)** | [Verify a download](docs/verification.md) | [User guide](docs/usage.md) | [Security](SECURITY.md) | [Contributing](CONTRIBUTING.md)

![Create an image with a suggested output name and integrity verification enabled](docs/screenshots/create-en.png)

## Getting started

Choose **Bundled** for the included DwarFS Universal 0.15.10 engine. Choose **System** if you already have compatible DwarFS tools in `/usr/bin`. Both editions require glibc 2.35 or newer and the [desktop and sandbox components](#requirements).

[Verify your download](docs/verification.md) before installing. The native packages install the same paths, so install only one edition.

See the [1.2.0 release notes](docs/release-notes.md) for changes since 1.1.0. When upgrading, close Studio, update the same edition and review your [saved jobs](docs/usage.md#profiles-and-queue) before starting the queue.

| System or use case | File | How to start |
| --- | --- | --- |
| Debian or Ubuntu | `.deb` | Install with APT and open DwarFS Studio from the desktop menu |
| Fedora | `.rpm` | Install with DNF and open the desktop entry |
| Arch Linux or CachyOS | `.pkg.tar.zst` | Install with `pacman -U` and the local package path |
| Run without installing | `.AppImage` or `.bin` | Make the verified download executable and launch it as a regular user |
| Keep the manual and licenses alongside the executable | Linux binary `.tar.gz` | Extract to a new directory |

For the binary tarball, extract it into a new directory and run `./bin/dwarfs-studio` from that directory. Use Ctrl+O to open an image or pass its path as the first argument. Open additional images with Ctrl+O. The image tabs below the operation tabs retain independent trees, searches, selections, offsets, extraction paths and mount points. The side panel contains options, profiles and the queue. The bottom panel shows command output.

```sh
./bin/dwarfs-studio "/path/to/archive.dwarfs"
```

To register file associations, install the archive's `bin` and `share` directories under the same prefix on your PATH, such as `~/.local`. Run `update-mime-database ~/.local/share/mime` and `update-desktop-database ~/.local/share/applications` for that prefix. Choose DwarFS Studio from your file manager for `.dwarfs` and `.dwfs` files.

### Build from source

Studio uses Rust, [GPUI Kit](https://github.com/longbridge/gpui-kit) and [GPUI Fast](https://github.com/longbridge/gpui-fast). See the [development guide](CONTRIBUTING.md) and [performance checks](docs/performance.md).

Install Rust 1.101.0 or later, Cargo, mise, a C toolchain, pkg-config and the development packages for Wayland, X11, xkbcommon, Fontconfig and Vulkan. The [CI workflow](https://github.com/Retengart/dwarfs-studio/blob/main/.github/workflows/ci.yml) lists the Ubuntu build packages. Follow the [setup instructions](CONTRIBUTING.md) to review and install the pinned tools.

```sh
mise run build
./dist/bin/dwarfs-studio
```

For the self-contained DwarFS toolchain use `mise run build:bundled` and start `./dist/bin/dwarfs-studio-bundled`. Both release commands require UPX 5.3.1 and compress with `-9 --no-lzma`. Cargo's intermediate files under target/ are for development only.

## Working with images

- **[Gallery and space map](docs/usage.md#browse-and-compare)** let you browse thumbnails, save individual files and find large folders without mounting an image.
- **[Compression trials](docs/compression.md)** compare five goals on a common sample and recommend the fastest build within 3% of the smallest tested image. A full measurement can check the source by SHA-256 before you decide whether to save the image.
- **[Dolphin actions](docs/usage.md#dolphin-actions)** prepare creation, extraction and mounting, check an image or compare two selected images. Native packages install these actions.

![Gallery showing six landscape thumbnails from a DwarFS image](docs/screenshots/gallery-en.png)

Open an image in **Inspect** to browse it without mounting. Expand a folder, check the files you want and click **Extract selection** to open the **Extract** form. Enter a new destination folder and click **Extract selection** again to restore the files with their original relative paths.

![DwarFS Studio with the docs folder expanded, capabilities.md and usage.md selected, and the Extract selection button visible](docs/screenshots/selection-en.png)

See the [guide to selective extraction](docs/usage.md#extract-and-mount) and the [capability and compatibility matrix](docs/capabilities.md) for verified scenarios and limits.

- **Create** writes to a new owner-only file (0600). During packing, the progress view shows elapsed time and live mkdwarfs counters. **Analyze folder** scans the entire source before filters, without following symbolic links. Its searchable table shows logical and allocated sizes, potential metadata loss and read errors. Copy exports the filtered rows as tab-separated text. **Verify integrity before saving** is optional for both creation and recompression. Failure prevents publication. The final screen estimates savings and speed from rounded tool counters. **Save JSON with SHA-256** hashes the published image in Studio and writes a new private report without paths or command logs. Use **Log** for diagnostic messages. Privacy is on by default and omits command history, image creation time and metadata version history. With privacy off, new images still omit the command line. Recompression always removes inherited command history. File names, ownership, file times and contents can still identify people.
- **Auto** tests levels 1, 4 and 7 on the same sample (up to 8 MiB from 32 files, one worker, private staging in `/dev/shm`). It applies the fastest level within 3% of the smallest sample image. Full results may differ. The default stays 7. Levels 8 and 9 remain manual. Use a directory with automatic compression and no filters, input list, hotness list, categories or header.
- **Advanced settings** include worker and memory limits, block size, compression, ordered filters, owner, group, timestamp resolution, input lists, category selection, file hashing, ordering and binary headers. Recompress an existing image into a new one using Bubblewrap and a static mkdwarfs.
- **Optimize image** rewrites into a new file. Choose all, blocks, metadata or no recompression. Privacy and explicit metadata overrides require an enabled metadata rewrite. Block resizing requires full recompression. **Details → Privacy audit** checks history and identifying fields without echoing recorded command lines. **Prepare clean copy** sets up a verified metadata rewrite removing the prefix, history and image creation time. Separate access and change times may be lost. Review the destination before saving.
- **Preview filters** runs the native filter rules against a directory. It counts included and excluded regular files and their logical bytes, including files under pruned directories. Export reruns the scan and saves the full list as JSON Lines. Choose a destination outside the source. Keep inputs stable.
- **Inspect** verifies blocks, displays information and exports a listing, level-3 JSON, raw JSON metadata or file checksums. Ctrl+F focuses tree search or filters the 24 KiB output preview when the log is visible. The file tree opens automatically. Search includes collapsed directories. Use **Export** → **File list** for the complete listing and **Details** → **JSON** for structured information. The tree streams JSON without a total byte limit. Trees share a memory budget. Studio moves paths, inode numbers and modes to an unnamed SQLite index on the XDG cache filesystem at up to 128 MiB per tree, earlier under memory pressure. Each database can use up to 4 GiB. See [large trees](docs/usage.md#large-trees) for limits and recovery. Individual tokens are limited to 1 MiB and nesting to 127 levels. Compare two loaded tabs with **⇄** on the other tab. The comparison table shows path, type, size and permission differences from the active snapshot, without reading file contents. Details accepts up to 8 MiB per section and pages large results. For larger trees export the full file list. Right-click a row to inspect properties, copy a path, change selection or preview text and images.
- **Search** accepts queries such as `ext:png min:1MiB max:10MiB` and `type:dir sort:size`. Select all or invert visible rows. Selecting a directory includes descendants. **Duplicates** compares regular file contents by SHA-256 and reports extra hard links separately.
- **SHA-256** on another tab compares regular file contents against the active image. **Compare with folder** checks a local directory instead (Linux with `openat2`). The comparison streams file data and compares relative paths and SHA-256, including each hard link path. It excludes symlinks, directories and permissions. Keep inputs stable throughout the scan. Use the separate links comparison to check symlink targets when available. Status filters show up to 20 KiB of matching paths alongside complete counts. CSV, JSON and HTML export all rows. Select unique and changed files from either image for extraction. Use **Possible renames** for unique digest pairs and **Compare text** for short text changes. The active image is the first source. Search and copy apply to the displayed report.
- **Extract** accepts a pattern or a selection from the tree. Selection takes precedence. Choose a new directory or an archive (pax, gnutar, zip or 7zip). Directory output supports empty folder restoration from tree selections, a folders-only mode and private permissions. Manual patterns and filtered archives may omit empty folders. Set disk writers for directory output or choose an archive filter and compression level. Check space for selected files or, without a selection, the full image. Directory estimates count hard-linked data once and exclude allocation overhead.
- **[Integrity and recovery](docs/usage.md#image-integrity-and-recovery)** offers two independent checks. Verify all image blocks before extraction, or compare restored regular files with the image by SHA-256, or use both. A known damaged image requires explicit confirmation for manual recovery. Queued jobs cannot grant that permission.
- **Mount** uses an empty directory. Leave the field blank to create one under your home directory. The folder button opens a mounted image via xdg-open. Refresh the list and select a mount point to disconnect it. Closing the window leaves the mount active. Options include user and group overrides, case-insensitive lookup, category preloading and cache cleanup.
- **Profiles and recent images** saves named options and, only if enabled, up to ten recent paths. **Queue** takes a snapshot of each job and runs jobs in order until cancellation or failure. Waiting and running jobs including paths are saved privately in `queue.json`. Use Refresh to read changes from another window. After an interruption check the destination, then discard the record or return it to the front and restart manually. Retrying starts from the beginning. Language and theme persist in `library.json`. Both files live under `$XDG_CONFIG_HOME/dwarfs-studio` or `~/.config/dwarfs-studio`. Preview shows tool arguments with staging paths represented schematically.
- **Queue** accepts multiple source folders or images for verification. A batch never starts automatically. The completion report includes each attempted job. Optional notifications use `/usr/bin/notify-send` and only include totals and elapsed time.
- **About Studio → Diagnostics** probes tool versions, engine codecs, sandbox startup, FUSE device access, scratch storage, disk index availability and graphics information.
- Drop an image or source directory onto the window. To register the file type, install the packaged desktop file, icon and MIME XML under the corresponding XDG data directories and refresh the MIME and desktop databases. This does not change your chosen default application.
- **Attributes** reads local extended attributes and lets you edit text values in the `user.*` namespace.

## Requirements

System tools are resolved in `/usr/bin`. The table lists system-build requirements. The bundled build supplies `mkdwarfs`, `dwarfsck`, `dwarfsextract` and `dwarfs` itself. On first use it writes the helper to a private directory under TMPDIR. Use a trusted temporary directory that permits execution, outside the folder you are packing. No download occurs at runtime.

| Operation | Required components |
| --- | --- |
| Display the application | Wayland or X11, a Vulkan driver, Fontconfig and system fonts |
| Create images | `mkdwarfs` |
| Inspect, verify and export | Statically linked `dwarfsck` and Bubblewrap |
| Extract files | Statically linked `dwarfsextract` and Bubblewrap |
| Mount and unmount | `dwarfs`, `findmnt` and FUSE 3 with `fusermount3` |
| Read and edit attributes | A Linux filesystem supporting extended attributes |
| Open file dialogs and save reports | XDG Desktop Portal and a backend implementing FileChooser |

**Desktop integration.** No specific desktop environment is required. File dialogs use your session's XDG portal backend. You can also type paths directly into the form fields. Saving a full report requires the file chooser.

**Sandboxing.** Both editions require Bubblewrap for image browsing, verification, recompression and extraction. Native packages declare this dependency. For standalone binaries, AppImages and tarballs, install the distribution's `bubblewrap` package if `/usr/bin/bwrap` is missing. In **About → Diagnostics**, check **Sandbox test**. If it fails, check whether unprivileged user namespaces are permitted and whether System uses a static `dwarfsck`. Studio stops the affected operation if isolation fails. Mount only trusted images. See the [security model](SECURITY.md) for limitations.

## Development

Run `mise run check` for secret scanning, linting, tests and dependency checks. Use `mise run package` from a committed checkout to build the source and Linux archives. See the [development guide](CONTRIBUTING.md), [translation workflow](docs/translations.md) and [release procedure](docs/releasing.md).

## License

Copyright 2026 Retengart. DwarFS Studio's own code is distributed under the [MIT license](LICENSE). See [third-party notices](THIRD_PARTY_NOTICES.md) for dependency licenses.

The system edition uses DwarFS installed on your computer. The bundled edition also distributes DwarFS Universal with GPLv3 and MIT components. Its archive includes the applicable notices and a source download link in `share/doc/dwarfs-studio/SOURCE_CODE.txt`. Download both matching source archives from the same release for the Studio integration and DwarFS build materials.
