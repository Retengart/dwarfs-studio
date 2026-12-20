## DwarFS Studio 0.1.2

This release fixes selective extraction and queue handling and expands the desktop interface from 3 to [15 languages](https://github.com/Retengart/dwarfs-studio/blob/v0.1.2/docs/translations.md#available-languages).

- Unchecking a file or subfolder inside a selected folder now excludes it from extraction. With no selection or pattern, the button reads **Extract all**.
- In comparison reports, the selection buttons include all changes on the chosen side, regardless of search or filters. If the selection exceeds the command limit, Studio now suggests choosing smaller groups in the image tree.
- **Create** updates the suggested image name when you type, choose or drop a different source folder. Studio keeps any output path you enter or choose yourself.
- **Queue** rejects new jobs that would write to the same destination as a waiting or running job. A conflict rejects the entire batch.
- Batch verification now uses automatic offset detection for each image and ignores the active tab's offset. If an image requires a specific byte offset, set it in its own tab and add **Verify** to the queue from there.
- Search the language selector by native name or code. Arabic places the sidebar on the right and the options panel on the left. Command validation messages follow the selected language. External tools may still print diagnostics in English.

### Download or upgrade

Choose **Bundled** for the included DwarFS 0.15.10 engine, or **System** if you have compatible DwarFS tools installed. Both editions require Linux x86-64, glibc 2.35 or newer and the [desktop dependencies](https://github.com/Retengart/dwarfs-studio/blob/v0.1.2/README.md#requirements). Both use Bubblewrap to read and extract images. Check **About → Diagnostics** if the sandbox cannot start.

[Verify the download](https://github.com/Retengart/dwarfs-studio/blob/v0.1.2/docs/verification.md) before installation. Close Studio and upgrade the same edition with APT, DNF or pacman. The two editions install the same paths and cannot coexist. For a standalone binary or AppImage, make the verified file executable before launching it.

**Before running a saved queue**, review destinations, extraction patterns and image offsets. Jobs saved by an earlier version retain their original settings. Remove and recreate affected jobs before starting the queue.

Only mount trusted images. ACLs, extended attributes and some timestamps may be lost. Test restoration before deleting originals. See the [security model](https://github.com/Retengart/dwarfs-studio/blob/v0.1.2/SECURITY.md) and [user guide](https://github.com/Retengart/dwarfs-studio/blob/v0.1.2/docs/usage.md).

### Sources and licenses
