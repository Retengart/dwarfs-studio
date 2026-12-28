# Capabilities and compatibility

This matrix covers Linux x86-64 with DwarFS 0.15.10. See the [user guide](usage.md) for instructions. Some options depend on the installed engine build.

## Tested workflows

| Workflow | Coverage and limits |
|---|---|
| Create | Levels 0–9, separate codecs, scanning, segmentation, ordering, categories and hotness lists. Auto trials use levels 1, 4 and 7 |
| Compression trials | Five goals on one sample. A full trial can compare filtered regular files with the source and save the measured image without rebuilding |
| Gallery | Six thumbnails per page, search order, zoom and exact original bytes on single-file export |
| Space map | Logical bytes by extension, top-level folder and file, including hard-link paths |
| Preview filters | Native `mkdwarfs --debug-filter=all` rules, pruned subtrees and similar names. Counts and JSON Lines cover regular files by path |
| Optimize | Recompression modes `none`, `block`, `metadata` and `all`, category selection, rebuilding metadata and resizing blocks. Output always goes to a new file |
| Privacy audit | Reports indicators without displaying recorded arguments. Absolute path detection is heuristic. It does not scan file contents |
| Clean copy | Tested an image with a prefix. Studio preserved the original, removed the prefix, history and creation time, and checked integrity before publication |
| Browse | Search and sort across collapsed folders. Tested both memory and disk indexes, including a synthetic million-file tree |
| Duplicates | SHA-256 for regular files. Hard links are counted separately. Logical duplicate bytes do not predict physical space savings |
| Compare | Image tree comparison covers symlink targets and available metadata. SHA-256 comparison with a folder or another image checks regular file contents by path, including hard link paths. It excludes directories, symlinks and metadata |
| Restore | Full directory extraction after removing the source checks bytes, empty subdirectories, hard links, symlinks, mode and modification time. Tree selections to a directory rebuild missing empty folders privately. Manual patterns and filtered archives can omit them. Unmatched patterns leave the destination free in directory, pax, gnutar, zip and 7zip modes |
| Integrity and recovery | An optional full-block check runs before extraction. A separate SHA-256 comparison checks staged regular files against the image. Tests use a damaged but readable block, an explicit recovery, a replacement image and a reopened queue |
| Attributes | Read and edit local user attributes. Tests reject symlink targets and writes outside the user namespace. Image restoration can lose extended attributes and ACLs |
| Export | CSV, JSON and HTML include all statuses. Tests cover special characters, formula prefixes, cancellation and existing files |
| Extract changes | Tested a new hard link and a changed file with a literal asterisk. SHA-256 comparison loads a missing tree on selection and checks the image identity. The compared local folder remains unchanged |
| Queue | Batch creation and verification, target conflicts, stopping on error, reopening and manual recovery of interrupted jobs |
| Notifications | Off by default. An isolated D-Bus service received counts and elapsed time without names or paths. Desktop presentation varies |
| Mount | Tested read-only FUSE access, case-insensitive lookup, hotness preloading and unmounting. Mounts retain `ro,nosuid,nodev,noexec` |
| Diagnostics | Probes tool versions, engine codecs and sandbox startup. Checks FUSE device access without mounting an image |

## Runtime compatibility
Release packaging links Studio in Ubuntu 22.04. Before compression, the ABI check rejects GLIBC versions newer than 2.35. CI checks the packaged standalone executables and AppImages in four X11 containers. A separate job opens both standalone editions on a headless Wayland compositor.

Native package checks cover clean installation, upgrades, desktop registration and removal on Ubuntu 22.04 and 24.04, Debian 12 and 13, Fedora and Arch Linux. Each upgrade starts from a verified older package and checks that settings and the queue retain their contents and private permissions. A separate Rust test loads a profile and two creation jobs saved by 0.1.1, starts them explicitly and checks that completed jobs stay out of the queue after reopening.

System and Bundled were tested with Cargo. Desktop smoke tests used Xvfb with software rendering. File selection and notification tests used isolated D-Bus services.

Both editions opened visible windows under Xvfb on all four systems using the same packaged files. The AppImage runtime extracted the application without a FUSE mount. These checks cover startup only.

| Container with desktop libraries | glibc | Standalone System and Bundled | AppImage System and Bundled |
|---|---|---|---|
| Ubuntu 22.04 | 2.35 | Passed | Passed |
| Debian 12 slim | 2.36 | Passed | Passed |
| Ubuntu 24.04 | 2.39 | Passed | Passed |
| Debian 13 slim | 2.41 | Passed | Passed |

A previous host-built executable required GLIBC_2.44. The ABI ceiling applies to release packaging. Local development builds can require newer libraries. Bundling the engine does not supply desktop libraries.

## Limits

- Studio does not expose arbitrary command arguments, external filter scripts, device extraction or switches that disable mount safeguards.
- Retrying a job starts it from the beginning.
- Test restoration before deleting originals. Preservation of ACLs, extended attributes and all file timestamps is not guaranteed.
- Repeat analysis or comparison after input changes. Studio does not continuously monitor sources.
- Command arguments have size limits. The interface covers selected libarchive options and FUSE controls. It does not expose every CLI debugging option.
