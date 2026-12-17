# DwarFS Studio

Create, inspect and extract [DwarFS](https://github.com/mhx/dwarfs) images on Linux. Check an image before opening it, extract a few files by pattern, or mount a trusted image read-only to browse it in your file manager.

[Getting started](#getting-started) | [Requirements](#requirements) | [Verify a release](docs/verification.md) | [Contributing](CONTRIBUTING.md) | [Russian user guide](docs/usage.ru.md)

![DwarFS Studio showing the source folder, output image and compression controls](docs/screenshots/create-en.png)

DwarFS Studio is built with Rust and [libcosmic](https://github.com/pop-os/libcosmic). It runs on Wayland and X11, supports light and dark themes, and includes English, German and Russian translations.

## Getting started

Choose the **system** archive if you already have DwarFS installed. The **bundled** archive embeds DwarFS Universal 0.15.10 and needs no separate DwarFS installation. Both variants run as a regular user and use the same [desktop and sandbox components](#requirements).

[Verify your download](docs/verification.md), extract it into a new directory and run `./bin/dwarfs-studio` from that directory. To inspect an existing image, pass its path as the first argument.

```sh
./bin/dwarfs-studio "/path/to/archive.dwarfs"
```

### Build from source

Install Rust 1.100.1 or later, Cargo, mise, a C toolchain, pkg-config and the development packages for Wayland and xkbcommon. The [CI workflow](https://github.com/Retengart/dwarfs-studio/blob/main/.github/workflows/ci.yml) lists the Ubuntu build packages. Follow the [setup instructions](CONTRIBUTING.md) to review and install the pinned tools.

```sh
mise run build
./dist/bin/dwarfs-studio
```

For the self-contained DwarFS toolchain use `mise run build:bundled` and start `./dist/bin/dwarfs-studio-bundled`. Both release commands require UPX 5.3.0 and compress with `-9 --no-lzma`. Cargo's intermediate files under target/ are for development only.

## Working with images

- **Create** writes a new image outside the source folder. Choose compression level 0 for speed or 9 for a smaller image.
- **Inspect** shows metadata, lists files and verifies blocks. Press Ctrl+F to filter the preview. Use **Save full report** to export the complete file list, JSON metadata or SHA-256 checksums. The 24 KiB preview limit does not apply to exports.
- **Extract** creates a new destination folder. Leave the pattern empty for all files or enter a pattern such as `*.txt`.
- **Mount** requires an empty directory. Closing the window leaves the mount active. Use **Unmount** to disconnect it.
- **Attributes** reads local extended attributes and lets you edit text values in the `user.*` namespace.

## Requirements

System tools are resolved in `/usr/bin`. The table lists system-build requirements. The bundled build supplies `mkdwarfs`, `dwarfsck`, `dwarfsextract` and `dwarfs` itself. On first use it writes the helper to a private directory under TMPDIR. Use a trusted temporary directory that permits execution, outside the folder you are packing. No download occurs at runtime.

| Operation | Required components |
| --- | --- |
| Display the application | Wayland or X11, a wgpu-compatible graphics driver and Adwaita icons |
| Create images | `mkdwarfs` |
| Inspect, verify and export | Statically linked `dwarfsck` and Bubblewrap |
| Extract files | Statically linked `dwarfsextract` and Bubblewrap |
| Mount and unmount | `dwarfs`, `findmnt` and FUSE 3 with `fusermount3` |
| Read and edit attributes | A Linux filesystem supporting extended attributes |
| Open file dialogs and save reports | XDG Desktop Portal and a backend implementing FileChooser |

**Desktop integration.** No specific desktop environment is required. File dialogs use your session's XDG portal backend. You can also type paths directly into the form fields. Saving a full report requires the file chooser.

**Sandboxing.** Inspection and extraction require unprivileged user namespaces. If Bubblewrap cannot start, the operation stops. Mount only trusted images. See the [security model](SECURITY.md) for limitations.

## Development

Run `mise run check` for secret scanning, linting, tests and dependency checks. Use `mise run package` from a committed checkout to build the source and Linux archives. See the [development guide](CONTRIBUTING.md), [translation workflow](docs/translations.md) and [release procedure](docs/releasing.md).

## License

Copyright 2026 Retengart. DwarFS Studio's own code is distributed under the [MIT license](LICENSE). See [third-party notices](THIRD_PARTY_NOTICES.md) for dependency licenses.
