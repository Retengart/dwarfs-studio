# Working with DwarFS images

Use **Ctrl+O** to open an image, drop it on the window, or enter its path in **Inspect** and press **Enter**. The first tab row switches operations. The second switches images. Hover over a name to check the full path. Opening the same path again selects its tab. Refresh the tree after an image changes on disk.

Each image tab keeps its tree, query, selection, pattern, extraction destination, mount point and offset. In **Extract** and **Mount**, press **Enter** after editing an image path to enable actions for that image. Drag the sidebar edge to resize it or double-click to reset its width.

See [capabilities and limitations](capabilities.md) for the scope of each check.

## Dolphin actions

Native packages install KDE service menus. Right-click a local folder to create an image, reuse the last saved or applied creation profile, or analyze the folder. If no compatible profile is available, Studio opens Profiles. Review any saved filters before you start.

Select one image to prepare extraction, mounting or optimization, show properties or start verification. **Extract to a named folder** fills in a sibling destination for review. Select two images to compare regular files by SHA-256. The file manager supplies their order. Confirm the first and second sources in the report.

The equivalent launch arguments take absolute local paths. Folder actions use `--create`, `--profile` or `--analyze`. Image actions use `--extract`, `--extract-folder`, `--mount`, `--optimize`, `--summary` or `--verify`. Use `--compare FIRST SECOND` for two images. Write operations and mounting require starting the job in Studio.

## Create and verify an image

1. In **Create**, choose a source folder. Typing, selecting or dropping a source folder suggests an image beside it, such as `Photos.dwarfs` for `Photos`. Changing the source path updates the suggestion. Studio keeps a name you type or choose yourself. Clear the output field to enable suggestions again. Check the proposed name or enter another unused path outside the source. **Check free space** measures the folder containing the new image. It cannot predict the final compressed size. Studio adds `.dwarfs` if you omit the extension. It preserves an explicit extension. Avoid symlinks and directories another user could replace in the source path.
2. Select **Analyze folder** to check the entire source before filters or input lists. Search by label or value. Copy transfers the filtered rows as tab-separated text. Look for read errors, links, special files, extended attributes and POSIX ACLs. Files using fewer disk blocks than their logical size suggests may be sparse or compressed. Test restoration before deleting originals.
3. Choose a compression level. The default is 7. Lower levels favor speed. Levels 8 and 9 may use LZMA and slow down reads.
4. Enable **Verify integrity before saving** to check blocks before publishing a new or recompressed image. This option starts off. A failed check or cancellation before publication leaves the requested destination unused.
5. Start creation. The progress panel reports elapsed time, scanned data, blocks, memory and available tool counters. Whole-file duplicates and savings from segmentation are separate measurements. The final ratio, savings or growth and average packing speed use rounded input counters. Speed excludes verification.
6. **Save JSON with SHA-256** reads the published image again and computes its digest in Studio. If the file changes or is replaced, export fails without publishing the report. The report contains the whole-image digest and counters. It omits paths and command logs.

![A completed image with a successful integrity check and compression statistics](screenshots/verify-en.png)

[Compression trials and full-image measurement](compression.md) covers the five goals, sample benchmarks, saving a measured image and checking SHA-256 against a filtered source.

![Compression trials with Balanced, Fast access and Fast build selected for benchmarking](screenshots/compression-en.png)

### Choose a level automatically

**Auto** runs levels 1, 4 and 7 with one worker on the same sample. Studio applies the fastest level within 3% of the smallest result. The table shows sample size, elapsed time and image size per trial. Failure or cancellation preserves the previous level. Levels 8 and 9 remain available manually.

The trial uses up to 8 MiB from up to 32 readable nonempty regular files among the first 4,096 entries. It needs private scratch space in `/dev/shm`. Use a folder, the automatic codec and no filters, input list, hotness list, categories or header. File mix, deduplication and worker count can change the full result.

### Configure input and compression

- For an input list, provide the root folder and an absolute path to a UTF-8 file containing one relative path per line. The limits are 1,000,000 entries and 4,095 bytes per path. Input lists and filters are mutually exclusive.
- Input lists, hotness lists and binary headers must be regular files up to 64 MiB each, owned by you or root without group or other write access. Studio rejects links and unsafe directories and takes private snapshots when the job starts. Profiles omit these paths.
- Enter categories separated by commas without spaces. A hotness list uses image paths such as `/bin/tool`, one per line, and enables the `hotness` category.
- Choose a file hash for deduplication. Use `none` to disable content matching. Set one ordering method, such as `path` or `similarity`. Specify time resolution as an interval such as `1s`.
- Scanner and segmenter worker counts each range from 1 to 256. Increase nice from 0 toward 19 to lower scheduling priority. The hash window and step settings accept 0–24 and 0–8 respectively. Lookback is limited to 10 blocks. Larger settings may require more memory.
- Advanced settings also control data, schema and metadata compression, metadata table packing, empty directories, sparse files and permission normalization.

### Preview filters

Enter ordered rules separated by semicolons, for example `+ *.txt; - *`. Select **Preview filters** to run the engine rules without creating an image. The report counts regular files and logical bytes by path, including descendants of excluded folders. Each hard link path counts separately.

Search or collapse folders in the preview. It shows up to 20 KiB of path rows. Export reruns the scan and writes all regular file results as JSON Lines to a new file outside the source. Keep inputs stable. Paths with line breaks or names the engine output cannot represent unambiguously stop the preview.

## Inspect and export

If Studio cannot open, verify or extract an image, the output panel explains recognized DwarFS errors in the interface language. Open **Technical details** to see the original diagnostic. The name `bwrap` identifies the sandbox launcher. Its exit code alone does not identify the cause. **Copy** copies the visible explanation or the displayed diagnostic. Check technical output for private paths before sharing it.

**Ctrl+F** focuses tree search or filters the open log. Search ignores case. Copy preserves original spelling. **Esc** clears tree search or closes the active confirmation, expanded panel or log. The log preview is limited to 24 KiB.

Open **Details** to inspect sections on demand.

| Section | Contents |
|---|---|
| Overview | Format, original size, inode count, UTC time and image options |
| Compression | Algorithms and compressed sizes relative to original data |
| Metadata | Memory breakdown and internal tables |
| Sections | Section offsets, sizes and compression |
| Privacy audit | Indicators of identifying metadata without displaying recorded arguments |
| History | Creation and rewrite records stored in the image. Opening an image in Studio does not add a record |
| JSON | Level-3 report without the file tree |

Each section accepts up to 8 MiB. Tables show 100 rows per page and JSON up to 32 KiB per page. JSON over 256 KiB keeps the tool formatting. Search and copy span all pages of the loaded section. Clear the filter to copy the whole section. Check history and JSON for private paths before sharing.

**Export** reads the image again and writes a new file independently of the preview filter. Choose the full file list, level-3 JSON, raw metadata or per-file checksums. Use this when a preview is too large.

## Privacy and rewriting

New image files, exported archives and reports use mode 0600. Temporary directories use 0700. Choose another filesystem if it cannot enforce those permissions. When extracting to a directory, consider the permissions stored in the image.

Privacy defaults to on. It omits history, image creation time and metadata version history. With privacy off, new images still omit the command line. Rewriting removes inherited command history. Names, file contents, owners, timestamps and any custom header may identify people. Privacy does not encrypt data.

### Prepare a clean copy

In **Inspect → Details → Privacy audit**, review the counts of recorded arguments and likely absolute paths, indicators for system and build information, prefix size, UID/GID table counts and timestamp mode. To see the recorded values, open **History** or **JSON**. Those sections may contain sensitive data. A count of zero does not establish anonymity.

The rewrite tool detects the image offset automatically. If you specified a manual offset, clear it and repeat the audit with automatic detection before preparing a clean copy. Verify that the detected image is the intended one.

**Prepare clean copy** sets the current image as the source, clears the destination and enables metadata rewriting, privacy, header removal and integrity verification. Choose a new file and select **Save new copy**. Before publishing, Studio checks that history, the prefix and image creation time are absent. File names, contents, link targets, owners and modification times can remain. Separate access and change times may be lost. Keep the original until you verify the result.

### Optimize an image

In **Create**, choose **Optimize image**. Rewriting requires Bubblewrap and a static mkdwarfs. Select a mode in **Options**.

| Mode | Effect |
|---|---|
| All | Recompress blocks and metadata. To resize blocks, enable resizing and specify a power-of-two exponent from 10 to 30 |
| Blocks | Recompress file data without rebuilding metadata |
| Metadata | Rewrite metadata without recompressing file data |
| Copy only | Rewrite the container without recompression. Output bytes may change |

Privacy and explicit metadata overrides require **All** or **Metadata**. During rewriting, owner, group, time and permission changes require **Apply metadata overrides**. These changes can discard information permanently in the copy. To restrict block recompression, specify categories such as `hotness,binary/elf` or `!hotness`. Category selection cannot be combined with block resizing.

## Browse and compare

**Inspect** opens the tree automatically. In **Extract**, select **Browse files**. Queries include collapsed folders. Try `ext:png min:1MiB max:10MiB`, `type:file sort:size`, `type:dir sort:size` or `sort:name`. Folder sizes sum logical file sizes. **Select all** and **Invert** operate on displayed rows. Selecting a folder checks its descendants, including hidden ones. Uncheck a file or subfolder to exclude it. Inverting a collapsed, unchecked folder selects the whole folder and keeps any hidden files you already checked. When the folder is expanded, each visible child is inverted once. If a change would exceed the command budget, Studio keeps the previous selection and blocks extraction. Clear the selection and choose smaller groups. Allow around 1 MiB overall and 128 KiB per escaped pattern.

For example, select the `docs` folder, then uncheck `translations.md`. **Extract selection** restores only the two remaining checked files.

![The expanded docs folder with capabilities.md and usage.md selected and translations.md unchecked](screenshots/selection-en.png)

Right-click a row to inspect properties, copy a path, change selection or preview a file. Preview supports UTF-8 text up to 256 KiB and PNG, JPEG, GIF and WebP up to 8 MiB and 4,096 pixels on either axis. Animated files show the first frame. Press **Esc** to return.

**Gallery** shows up to six thumbnails per page from the expanded tree or current search results, in display order. It finds regular files by extension (`.png`, `.jpg`, `.jpeg`, `.gif`, `.webp`) within the preview size limit. Expand a folder or search before opening the gallery to include files hidden in collapsed folders. Use **←** and **→** to turn pages or browse individual photos. Click a thumbnail to open it. Use **Ctrl+wheel** to zoom, **100%** for native size, **Fit** to show the whole picture, and **F11** for full screen. **Esc** exits full screen first.

![Six landscape thumbnails in Gallery with individual selection checkboxes](screenshots/gallery-en.png)

The checkboxes update the tree selection. **Extract file** saves the original bytes of the current file to a new path, preserving any other selections. If the image on disk has changed, reload it before extracting.

**Duplicates** groups regular files by SHA-256. Additional hard links count separately. The logical size of duplicate files is not a measure of physical savings inside a deduplicated image.

### Space map

**Space map** scans the loaded tree, including collapsed and filtered rows. It ranks up to 12 top-level folders, extensions and individual files in each section. The tiles divide the chart among the displayed folders. Percentages use all known regular-file sizes. Files directly at the root appear under `/`. A dash represents no extension. Click a folder tile or a search icon to populate tree search.

Each hard-link path contributes its logical length. The map cannot assign shared compressed blocks to individual files. **Duplicates** reads file contents and additionally reports logical bytes by the most recent 32 modification years available in the archive stream (UTC).

![Space map showing the relative sizes of five folders and a breakdown by extension](screenshots/space-map-en.png)

### Large trees

Studio streams JSON without a total input size limit. Individual tokens are limited to 1 MiB and nesting to 127 levels. Studio moves paths, inode numbers and permissions to a temporary SQLite index at an estimated 128 MiB per tree or earlier when less memory is available. The **Disk index** indicator appears. The tree structure, sizes, selections and search results still use RAM.

All tabs and background operations in the process share up to 512 MiB for tracked tree allocations. The budget can decrease when Linux or the current cgroup reports less headroom. It does not cover the whole process or child tools. Switching tabs can release excess space in view arrays without changing the selection.

Sorting by name compares basenames and keeps equal names in tree order. When matches in a disk index are already ordered, Studio collects just the row numbers. Otherwise it reserves 4 MiB of working memory in addition to the results and path page. Large sorts merge ordered batches from an anonymous file in the cache directory. This file stays below 320 MiB and closes when the search ends. Names longer than 255 bytes or more than 128 batches use a temporary SQLite index instead.

A failed search leaves the previous results visible. Change or clear the search to retry. A failed reload keeps the previous tree and selection. If you replaced the image on disk, wait for a successful reload. The new tree starts with no selection. Select the files again and check that the button reads **Extract selection** before restoring them.

If a selection cannot fit, extraction stays blocked until you clear it or make a valid selection. Close unused tabs and retry, or export the file list.

Each index uses up to 4 GiB on the filesystem holding `$XDG_CACHE_HOME` or `~/.cache`. The database is unlinked before inserting data. Space is released after the last tab or worker releases its handle. If the tree cannot load, export the full file list and extract by pattern.

Comparison and duplicate detection reduce their SQLite page cache from 4 MiB to as little as 64 KiB when the shared budget is low. If the scan still cannot fit, close unused image tabs and retry.

### Compare sources

The active image is the first source. The other image or local folder is the second source.

- Open two images and wait for both trees. Use **⇄** on the other tab to compare loaded paths, types, sizes, permissions and available link targets, UID, GID and timestamps. Use the link comparison control to restrict the report to symlinks. After replacing an image on disk, refresh its tree and repeat the comparison. Opening the same path again only selects the existing tab.
- Use **SHA-256** on another tab or **Compare with folder** to compare regular files by relative path and content, including each hard link path. This streams file data without unpacking a directory. It excludes directories, symlinks and metadata. Keep both sources stable. A read error stops the operation. Scanning a folder cannot provide an atomic snapshot.

Status filters cover the entire index. The screen shows complete totals and up to 20 KiB of matching path rows with available before and after sizes. Text search and copy operate on the displayed report. CSV, JSON and HTML include all statuses. The `path_hex` field preserves exact path bytes. CSV protects formula prefixes with an apostrophe.

![SHA-256 comparison of two images showing one changed file and two files unique to each image](screenshots/compare-en.png)

**Possible renames** pairs removed and added paths when exactly one path on each side has the same SHA-256 among those changes. The report leaves both original entries intact. Identical contents alone cannot prove a rename.

**Compare text** reads the two versions of a changed file from image tabs. The preview accepts UTF-8 up to 256 KiB and 1,024 lines per file, with up to 20 KiB of escaped changes. Minus and plus show the original and new line numbers. Quoted paths containing control characters are excluded. Use a status filter to return to the list.

The selection buttons replace the selection in the chosen image with changed files and paths unique to that side, regardless of report filters and text search. If there are too many changes for one command, select smaller groups in the image tree. Review the selection before extracting. Local folders cannot be selected as an extraction source. If a changed path cannot be represented in the tree, use the full export to inspect its exact path bytes. A failed export keeps the comparison available for retry. If the image changes after selection, reload its tree and repeat the comparison before extracting. Older queued selections without an image identity cannot detect a replacement. Recreate those selections if the image may have changed.

## Extract and mount

Choose a new folder under an existing directory. While files or folders are selected in the tree, **Extract selection** uses that selection and the pattern field is disabled. Clear the selection in the tree to use the previous pattern again. With no selection or pattern, **Extract all** extracts everything except devices and special files.

| File pattern | Files extracted |
|---|---|
| `*.txt` | Files ending in `.txt` in the image root only |
| `**/*.txt` | Files ending in `.txt` in the root and all subfolders |

Studio passes the pattern to DwarFS as entered. A pattern with no matches never triggers a broader search.

### Image integrity and recovery

**Inspect → Verify** checks every block of the image. To run the same check as part of a restore, enable **Options → Verify image integrity before extraction**. This option is off by default. When enabled, it checks the entire image again, even for one selected file, an archive or folders only. If the check fails, Studio stops before extracting any data.

Studio keeps up to 4,096 recent results in a private `integrity.json` next to `queue.json`. The file contains a metadata fingerprint and a result for each check, without file names or paths. The fingerprint includes the image offset. A different file at the same path does not inherit the previous result. A recorded pass is labelled as an earlier check. It never replaces a requested full check.

If a previous check found damage, Studio asks for confirmation before extracting from that image. To attempt recovery, leave the full check off, choose a new destination and select **Extract anyway**. This applies to one attempt. Normal extraction safeguards remain active. A successful recovery ends with **Completed with warnings**. Compare recovered files with an independent trusted copy or checksum list before using them.

Saving a file from preview cannot bypass the warning. Use **Extract** for manual recovery.

If the integrity check detects damage or a queued extraction needs confirmation, the job stays at the front of the queue. Manual recovery leaves that job in place. After recovering the files, remove the waiting job before restarting the queue. To retry with an intact image, move the damaged copy aside and put the intact image at the original path. If the job used a tree selection, recreate it for the new image before restarting the queue.

### Directory options

**Empty folders** can be selected in the tree. For directory output, Studio rereads the image tree to restore selected folders and all their empty descendants before saving. It also creates missing ancestors. Newly reconstructed folders receive private permissions (0700) and current timestamps. Use **Extract all** for the engine’s original directory metadata. Manual patterns and filtered archive output still use the engine’s matching rules and can omit empty folders.

The following **Advanced** options apply to directory output.

- **Folders only** rebuilds the directory structure without reading file contents. Select folders in the tree or clear both the selection and the pattern for the whole image. File selections and manual patterns are rejected. No output is saved if the image contains no subfolders.
- **Compare extracted files with the image (SHA-256)** reads the same selection again and compares regular file paths and hashes with the staged result. Missing, additional or changed files prevent publication. A damaged block can still be readable on both passes, so matching hashes alone cannot establish image integrity. This check excludes symlinks, directory metadata and paths omitted by the engine on both passes.
- **Private permissions (600/700)** sets regular files to 0600 and directories to 0700. This also removes executable bits from files. **Use current file and folder times** resets access and modification times. Both options leave symlinks untouched. With both off, the engine handles permissions and times for entries it restores. ACLs and extended attributes are unavailable.

To check a local folder independently, open **Inspect**, open the export panel and choose **Verify SHA-256 list against a folder**. Pick a plain SHA-256 list first, then the folder. Each line must contain a 64-digit hexadecimal SHA-256 digest, two spaces (or a space and `*`) and a relative path. Studio reads only listed regular files, ignores unrelated files and never follows links. Empty lists, duplicate paths, absolute paths and parent traversal fail. Use direct comparison for names containing line breaks or escaped checksum records.

If the engine reports no matches for a pattern, Studio leaves the destination untouched. No folder or archive is created. The queue counts these jobs separately and continues. Check the pattern against the image tree before trying again.

The extraction report counts device nodes and other special files (FIFOs and sockets) excluded for safety. These counts cover unique inodes across the entire image before any selection or pattern is applied. They do not measure how many selected paths were missing. Studio gives the optional metadata check two seconds. If it times out or the counts are unreliable, Studio marks them unavailable and proceeds with the usual checks before publishing the extracted output. Cancelling the extraction still prevents publication.

Check free space first. Choose an output path in an existing, accessible folder. If Studio cannot measure free space, it explains why and still shows the selection totals. The table counts overlapping selections once and shows both logical size by path and bytes counting hard links once. Directory estimates exclude sparse allocation, filesystem overhead and archive compression. Without a selection the estimate covers the entire image even if a pattern is present.

Choose directory output or pax, gnutar, zip or 7zip. For pax and gnutar, specify a new TAR file. Choose disk writers for directory output or an archive filter and compression level where supported. Reading, extraction and mounting support an explicit byte offset. Leave it empty for automatic detection.

### Mounting

Mount only trusted images. Choose an empty directory or a new path in a protected parent. Leave the field blank for `~/DwarFS-<image-stem>`. Use the folder icon to open it. Refresh the list and choose the mount point to disconnect. Closing Studio leaves the mount active. Close open files and leave the directory in terminals if unmounting fails. The directory remains after unmounting.

Select mount points using the switches. **Visible open descriptors** counts matching Linux mount IDs from readable process descriptor records. It can miss inaccessible processes, working directories and concurrent changes. A zero count cannot guarantee successful unmounting. **Unmount selected** asks for confirmation, checks the mount IDs again and attempts nested paths first. Review each result. Avoid changing mounts concurrently. The final unmount helper takes a path, so replacement after the last ID check cannot be ruled out.

Enable **Tray icon** on the Mount page to return to that page from a StatusNotifier-compatible desktop. Minimize the window to keep the tray icon. Closing Studio removes it and leaves mounted images available. The switch is off on the next launch.

Mount options include UID/GID overrides, I/O block size in KiB, embedded image size in bytes, case-insensitive lookup, category preloading, kernel caching and metadata locking. Cache cleanup supports `none`, `time` and `swap` with intervals in seconds. Requiring locked memory can prevent mounting.

## Profiles and queue

**Queue compatibility.** Waiting or running jobs with **Verify image integrity before extraction** require queue format 3. Finish or remove these jobs before downgrading to Studio 1.1.0 or earlier. Other jobs keep their existing format. Recovery consent is never stored in a queue or profile.

**After an upgrade**, open **Queue** before starting any jobs. Saved jobs retain their original options. Check the destination, file selection and byte offset for each job. If these need to change, remove the job and add it again. Opening Studio does not start the queue.

Save a named profile to reuse settings, including filters. Saving under an existing name replaces it. Recent images are opt-in and limited to ten paths. Disabling recent images clears that list. Language, theme and profiles persist in `library.json` under `$XDG_CONFIG_HOME/dwarfs-studio` or `~/.config/dwarfs-studio`.

Preview arguments in **Command**. Add the current operation to the queue, then change fields for the next job. For a batch, select several folders and one destination, or several images to verify. Each folder name receives a `.dwarfs` suffix. Studio rejects a destination already reserved by a waiting or running job. A conflict rejects the entire batch. Batch verification detects each image offset automatically. To use a manual offset, add the verification job from its image tab instead. Start the queue explicitly.

The progress display shows the job number, total and elapsed time. Packing estimates appear after 15 seconds at 10–95% progress. The final table reports each attempted job. Each successful extraction keeps its exclusion counts or an unavailable notice under its job number even when later diagnostics fill the 24 KiB log. Optional notifications use `/usr/bin/notify-send` and send only counts and elapsed time for the current session.

Pending and running jobs, including required paths and selections, persist privately in `queue.json` in the same directory. Disabling recent images does not clear the queue. Studio upgrades legacy queues on load. A queue containing selected folder restoration, folders-only extraction, extraction verification or file metadata overrides requires Studio 1.1.0 or later. Compatible 1.0 queues retain their existing format. Older releases that expect a list of jobs cannot read the versioned format. They cannot silently remove verification settings from pending jobs. Do not edit the file to downgrade it. If the first running job would exceed the size limit, Studio leaves the original queue on disk and disables Start. Record the settings of some waiting jobs, remove them, then add them later. The reduced queue is migrated on save. Until then, an older version could still read the legacy queue and drop verification settings. The 1 MiB limit includes the running job record. A job stays pending if its claim cannot be saved. Cancellation or failure stops the queue. If saving completion fails after publication, check the operation result and destination before retrying. The completion warning concerns the queue record and the output may already exist. Use **Refresh** to load changes from another window. After an interruption check other windows and the destination, then discard the record or return it to the front. Each attempt has its own identifier. Refresh the queue before recovery if another window has changed it. Retrying starts from the beginning.

If Studio is forcibly closed during creation, a private `.dwarfs-gui-*` directory can remain beside the destination. It may contain an incomplete image, or it may be empty because Studio already moved the image into place. Check the final image with **Verify** before discarding the interrupted job. If the destination is missing, return the job to the queue and start it manually. Remove leftover files only after confirming that no job or tool still uses them. These recovery steps cover a stopped process. A power failure can also affect data the filesystem has yet to write.

## Local attributes and diagnostics

Use **Attributes** to list or read local extended attributes. Only text values in the `user.*` namespace, such as `user.comment`, can be edited. Check the path and name before confirming a write or deletion. Avoid entering secrets.

Use **About Studio → Diagnostics** to check tools, codecs, sandbox startup, FUSE device access, scratch space, index storage and rendering information. Device access alone does not guarantee a successful mount.

| Symptom | Action |
|---|---|
| Destination already exists | Choose another name. Studio preserves existing files |
| Directory access denied | Check the directory and its parents. Try a private directory under your home folder |
| Sandbox launch fails | Check user namespace availability and static DwarFS executables |
| No file chooser | Check the XDG Desktop Portal FileChooser service or enter the path manually |

Use the language selector and theme control at the bottom of the sidebar. On first launch Studio checks LC_ALL, LC_MESSAGES and LANG in order and falls back to English. Changing language does not translate existing logs, external tool output or system dialogs.
