## DwarFS Studio 1.1.0

Browse photos, measure compression and check restored files without mounting an image.

### Changes since 1.0.0

- Browse thumbnails in tree or search order. Zoom, mark files and save an original from preview.
- See which folders and file types account for the most logical data. Open a chart tile to search its contents.
- Compare images with change counts, possible renames by SHA-256, line differences for small text files and HTML export.
- Select empty folders, restore the folder structure alone, or verify regular files before publishing a restored directory. Check an existing folder against a SHA-256 list.
- Benchmark five compression goals on one sample. Compare the recommended profile with the smallest image and apply it in one click. Measure a full image, optionally compare it against the filtered source, then save it without running the compressor again.
- Use Dolphin actions for folders, single images and image pairs. Inspect visible file descriptors, confirm a group unmount or return to the mount list from a session tray icon.

New extraction options and directory selections can require queue format 2. Finish or remove those jobs in Studio 1.1 before downgrading. Studio does not start restored jobs automatically.

### Download or upgrade

Choose **Bundled** for the included DwarFS 0.15.10 engine, or **System** if you have compatible DwarFS tools installed. Both editions require Linux x86-64, glibc 2.35 or newer and the [desktop dependencies](https://github.com/Retengart/dwarfs-studio/blob/v1.1.0/README.md#requirements). Both use Bubblewrap to read and extract images. Check **About → Diagnostics** if the sandbox cannot start.

[Verify the download](https://github.com/Retengart/dwarfs-studio/blob/v1.1.0/docs/verification.md) before installation. Close Studio and upgrade the same edition with APT, DNF or pacman. The two editions install the same paths and cannot coexist. For a standalone binary or AppImage, make the verified file executable before launching it.

**Before running a saved queue**, review destinations, extraction patterns and image offsets. Jobs saved by an earlier version retain their original settings. Remove and recreate affected jobs before starting the queue.

Only mount trusted images. For selected empty folders, use the tree and directory output. Manual patterns and filtered archives can omit them. ACLs, extended attributes and some timestamps may be lost. Test restoration before deleting originals. See the [security model](https://github.com/Retengart/dwarfs-studio/blob/v1.1.0/SECURITY.md) and [user guide](https://github.com/Retengart/dwarfs-studio/blob/v1.1.0/docs/usage.md).

### Sources and licenses
