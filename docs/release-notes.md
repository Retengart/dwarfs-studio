## DwarFS Studio 1.2.0

Check an image before restoring important files and recover readable data from a damaged image with explicit confirmation.

### Changes since 1.1.0

- Enable **Verify image integrity before extraction** to check every block before restoring a folder, a selection or an archive. This is off by default. A failed check stops extraction.
- **Compare extracted files with the image (SHA-256)** checks restored regular files against the current image. A damaged block can still be readable, so matching files alone do not establish image integrity.
- Studio remembers recent check results for the same file version and offset. If an earlier check found damage, **Extract anyway** allows one manual recovery attempt. Successful recovery ends with **Completed with warnings**. Compare recovered files with an independent, trusted copy before using them.
- Read explanations for common image errors in all 15 interface languages. Open **Technical details** for the original diagnostic. **Copy** follows the displayed view.
- Use `*.txt` for the image root or `**/*.txt` to include subfolders. A tree selection temporarily disables the pattern field and preserves its contents.
- Updated the desktop toolkit and tray integration, including the fixes for [RUSTSEC-2026-0724](https://github.com/RustSec/advisory-db/blob/main/crates/zbus/RUSTSEC-2026-0724.md) in both D-Bus dependency branches.

### Saved jobs and upgrades

Review destinations, patterns and image offsets before starting a saved queue. Existing jobs retain their settings. Studio never starts them automatically. If a job needs recovery confirmation, it stays at the front of the queue. Open **Extract** to recover the files manually.

Jobs with the new full-image check require queue format 3. Finish or remove those jobs before downgrading to 1.1.0. Other queues retain their existing format. Studio stores up to 4,096 check results in a private `integrity.json` file without image names or paths.

### Download or upgrade

Choose **Bundled** for the included DwarFS 0.15.10 engine, or **System** if you have compatible DwarFS tools installed. Both editions require Linux x86-64, glibc 2.35 or newer and the [desktop dependencies](https://github.com/Retengart/dwarfs-studio/blob/v1.2.0/README.md#requirements). Both use Bubblewrap to read and extract images. Check **About → Diagnostics** if the sandbox cannot start.

[Verify the download](https://github.com/Retengart/dwarfs-studio/blob/v1.2.0/docs/verification.md) before installation. Close Studio and upgrade the same edition with APT, DNF or pacman. The two editions install the same paths and cannot coexist. For a standalone binary or AppImage, make the verified file executable before launching it.

Only mount trusted images. Manual patterns and filtered archives may omit empty folders. ACLs, extended attributes and some timestamps may be lost. Test restoration before deleting originals. See the [security model](https://github.com/Retengart/dwarfs-studio/blob/v1.2.0/SECURITY.md) and [user guide](https://github.com/Retengart/dwarfs-studio/blob/v1.2.0/docs/usage.md#image-integrity-and-recovery).

### Sources and licenses
