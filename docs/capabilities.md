# Capabilities and compatibility

This matrix covers Linux x86-64 with DwarFS 0.15.10. See the [user guide](usage.md) for instructions. Some options depend on the installed engine build.

## Tested workflows

| Workflow | Coverage and limits |
|---|---|
| Create | Levels 0–9, separate codecs, scanning, segmentation, ordering, categories and hotness lists. Auto trials use levels 1, 4 and 7 |
| Preview filters | Native `mkdwarfs --debug-filter=all` rules, pruned subtrees and similar names. Counts and JSON Lines cover regular files by path |
| Optimize | Recompression modes `none`, `block`, `metadata` and `all`, category selection, rebuilding metadata and resizing blocks. Output always goes to a new file |
| Privacy audit | Reports indicators without displaying recorded arguments. Absolute path detection is heuristic. It does not scan file contents |
| Clean copy | Tested an image with a prefix. Studio preserved the original, removed the prefix, history and creation time, and checked integrity before publication |
| Browse | Search and sort across collapsed folders. Tested both memory and disk indexes, including a synthetic million-file tree |
| Duplicates | SHA-256 for regular files. Hard links are counted separately. Logical duplicate bytes do not predict physical space savings |
| Compare | Regular file contents, symlink targets and available metadata. UID, GID and timestamps are compared only when the engine supplies them |
| Export | CSV and JSON include all statuses. Tests cover special characters, formula prefixes, cancellation and existing files |
| Extract changes | Tested a new hard link and a changed file with a literal asterisk. Selection requires a loaded image tree. The compared local folder remains unchanged |
| Queue | Batch creation and verification, target conflicts, stopping on error, reopening and manual recovery of interrupted jobs |
| Notifications | Off by default. An isolated D-Bus service received counts and elapsed time without names or paths. Desktop presentation varies |
| Mount | Tested read-only FUSE access, case-insensitive lookup, hotness preloading and unmounting. Mounts retain `ro,nosuid,nodev,noexec` |
| Diagnostics | Probes tool versions, engine codecs and sandbox startup. Checks FUSE device access without mounting an image |

## Runtime compatibility

System and Bundled were tested with Cargo. Desktop smoke tests used Xvfb with software rendering. File selection and notification tests used isolated D-Bus services.

The following results apply to the development binary tested, not to all release builds. The embedded engine and the desktop application have different runtime requirements.

| Minimal container | glibc | Universal engine created an image | Desktop binary passed loader checks |
|---|---|---|---|
| Ubuntu 22.04 | 2.35 | Yes | No |
| Ubuntu 24.04 | 2.39 | Yes | No |
| Debian 12 slim | 2.36 | Yes | No |
| Debian 13 slim | 2.41 | Yes | No |

The tested desktop executable required libm symbols up to GLIBC_2.44. The minimal containers also lacked libxkbcommon, libxkbcommon-x11 and libxcb. Verify release archives separately with the graphics dependencies installed. Bundling the engine does not supply desktop libraries.

## Limits

- Studio does not expose arbitrary command arguments, external filter scripts, device extraction or switches that disable mount safeguards.
- Retrying a job starts it from the beginning.
- Test restoration before deleting originals. Preservation of ACLs, extended attributes and all file timestamps is not guaranteed.
- Repeat analysis or comparison after input changes. Studio does not continuously monitor sources.
- Command arguments have size limits. The interface covers selected libarchive options and FUSE controls. It does not expose every CLI debugging option.
