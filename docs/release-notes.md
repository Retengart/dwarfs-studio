## DwarFS Studio 0.1.1

This patch release improves image creation and explains what to do when Studio cannot check free space or start its sandbox.

- Choosing or dropping a source folder suggests a sibling image when the output field is empty. Studio keeps a path you already entered. Creation requires both paths.
- The free-space check distinguishes a missing destination from an inaccessible parent folder. It no longer reports success with a dash on the Create page. Extraction still shows selection totals without a destination.
- The Create form uses a compact layout when the results panel leaves little room. The free-space button now has a visible outline.
- Missing Bubblewrap produces installation guidance. Check **About → Diagnostics** if the sandbox cannot start.

### Download or upgrade

Choose **Bundled** for the included DwarFS 0.15.10 engine, or **System** if you have compatible DwarFS tools installed. Both editions require Linux x86-64, glibc 2.35 or newer and the [desktop dependencies](https://github.com/Retengart/dwarfs-studio/blob/v0.1.1/README.md#requirements). Both use Bubblewrap to read and extract images.

[Verify the download](https://github.com/Retengart/dwarfs-studio/blob/v0.1.1/docs/verification.md) before installation. Close Studio and upgrade the same edition with APT, DNF or pacman. The two editions install the same paths and cannot coexist. For a standalone binary or AppImage, make the verified file executable before launching it.

Only mount trusted images. Test restoration before deleting originals. See the [security model](https://github.com/Retengart/dwarfs-studio/blob/v0.1.1/SECURITY.md) and [user guide](https://github.com/Retengart/dwarfs-studio/blob/v0.1.1/docs/usage.md).

### Sources and licenses
