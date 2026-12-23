## DwarFS Studio 1.0.0

DwarFS Studio 1.0 brings faster name sorting for large images, clearer extraction results and a shared memory budget for image tabs. Both Linux editions use the same interface in 15 languages.

### Changes since RC1

- Sorting by name now skips building a second index when matches are already in order. For unordered disk-backed trees, Studio sorts small batches and merges them using a private temporary file. Equal names keep their original tree order.
- In the [one-million-file benchmark](https://github.com/Retengart/dwarfs-studio/actions/runs/51292089086), sorting shuffled names across 16 folders took 396 ms instead of 2,452 ms. Peak memory during that query fell from 38.8 to 35.2 MiB. These medians cover the tree query on a test runner. Opening four trees was about 5% slower in the same run.
- Both packaged editions now undergo automated desktop tests for image creation, selective extraction, SHA-256 comparison, cancellation and retry.

### Other changes since 0.1.2

- When the engine reports that no files match an extraction pattern, Studio leaves the destination untouched. The queue counts these jobs separately and continues with the next job.
- Extraction reports show how many device and special file inodes Studio excludes across the entire image, even for a partial restore. If the optional check takes more than two seconds or the counts are unreliable, Studio marks them unavailable. Each queued extraction keeps its own report.
- Image tabs and background operations now share a memory budget of up to 512 MiB for tracked tree allocations. Studio can move an index to disk earlier, which can slow searches and sorting across many large tabs. The limit excludes other application memory and external tools.
- If a search or reload fails, Studio keeps the previous results or tree visible. After replacing an image on disk, reload it and wait for the new tree to appear. A successful reload clears the selection. Select the files again before extracting. With no selection or pattern, the button reads **Extract all**.
- System and Bundled release builds now use separate profile-guided optimizations trained on desktop browsing and search.

### Download or upgrade

Choose **Bundled** for the included DwarFS 0.15.10 engine, or **System** if you have compatible DwarFS tools installed. Both editions require Linux x86-64, glibc 2.35 or newer and the [desktop dependencies](https://github.com/Retengart/dwarfs-studio/blob/v1.0.0/README.md#requirements). Both use Bubblewrap to read and extract images. Check **About → Diagnostics** if the sandbox cannot start.

[Verify the download](https://github.com/Retengart/dwarfs-studio/blob/v1.0.0/docs/verification.md) before installation. If you use 0.1.2 or 1.0.0-rc.1, close Studio and upgrade the same edition with APT, DNF or pacman. The two editions install the same paths and cannot coexist. For a standalone binary or AppImage, make the verified file executable before launching it.

**Before running a saved queue**, review destinations, extraction patterns and image offsets. Jobs saved by an earlier version retain their original settings. Remove and recreate affected jobs before starting the queue.

Only mount trusted images. To restore empty subdirectories, clear the selection and pattern and choose **Extract all**. Selecting a parent folder can omit empty subdirectories. ACLs, extended attributes and some timestamps may be lost. Test restoration before deleting originals. See the [security model](https://github.com/Retengart/dwarfs-studio/blob/v1.0.0/SECURITY.md) and [user guide](https://github.com/Retengart/dwarfs-studio/blob/v1.0.0/docs/usage.md).

### Sources and licenses
