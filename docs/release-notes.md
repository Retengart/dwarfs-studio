## DwarFS Studio 1.0.0-rc.1

This first release candidate for 1.0 changes how Studio handles large images and reports extraction results. Test with copies of your data and verify restored files before deleting originals.

### Changes since 0.1.2

- When the engine reports that no files match an extraction pattern, Studio leaves the destination untouched. The queue counts these jobs separately and continues with the next job.
- Extraction reports show how many device and special file inodes Studio excludes across the entire image, even for a partial restore. If the optional check takes more than two seconds or the counts are unreliable, Studio marks them unavailable. Each queued extraction keeps its own report.
- Image tabs and background operations now share a memory budget of up to 512 MiB for tracked tree allocations. Studio can move an index to disk earlier, which can slow searches and sorting across many large tabs. The limit excludes other application memory and external tools.
- If a search or reload fails, Studio keeps the previous results or tree visible. After replacing an image on disk, reload it and wait for the new tree to appear. A successful reload clears the selection. Select the files again before extracting. With no selection or pattern, the button reads **Extract all**.
- System and Bundled release builds now use separate profile-guided optimizations trained on desktop browsing and search.

### Download or upgrade

Choose **Bundled** for the included DwarFS 0.15.10 engine, or **System** if you have compatible DwarFS tools installed. Both editions require Linux x86-64, glibc 2.35 or newer and the [desktop dependencies](https://github.com/Retengart/dwarfs-studio/blob/v1.0.0-rc.1/README.md#requirements). Both use Bubblewrap to read and extract images. Check **About → Diagnostics** if the sandbox cannot start.

[Verify the download](https://github.com/Retengart/dwarfs-studio/blob/v1.0.0-rc.1/docs/verification.md) before installation. Close Studio and upgrade the same edition with APT, DNF or pacman. The two editions install the same paths and cannot coexist. For a standalone binary or AppImage, make the verified file executable before launching it.

**Before running a saved queue**, review destinations, extraction patterns and image offsets. Jobs saved by an earlier version retain their original settings. Remove and recreate affected jobs before starting the queue.

Only mount trusted images. ACLs, extended attributes and some timestamps may be lost. Test restoration before deleting originals. See the [security model](https://github.com/Retengart/dwarfs-studio/blob/v1.0.0-rc.1/SECURITY.md) and [user guide](https://github.com/Retengart/dwarfs-studio/blob/v1.0.0-rc.1/docs/usage.md).

### Sources and licenses
