# Security

## Reporting

Send a minimal reproducer, version, operating system and impact to the maintainer privately. If the hosting repository offers private vulnerability reporting, use its Security tab. Avoid posting private images, file lists, secrets or exploit samples in public issues. Redact personal paths and attribute values from logs.

## Trust boundaries

- Run as a regular Linux user. The file chooser uses the desktop portal. System tools use absolute paths under /usr/bin and argument arrays. The bundled build executes only its embedded DwarFS payload for image operations. The build verifies both the download and extracted ELF. The runtime writes it once per session into a private directory (0700), sets executable permissions (0500) and removes the directory after the last worker exits normally. Use a trusted executable TMPDIR. Abnormal termination can leave temporary files. Trust the installed DwarFS tools, Bubblewrap, FUSE, desktop session and operating system.
- Inspection and extraction run in Bubblewrap with isolated namespaces and a read-only image descriptor. Extraction also binds the staging directory and skips special files and devices. A missing sandbox or incompatible executable stops the operation.
- Mounting uses FUSE outside this sandbox with read-only, nosuid, nodev and noexec options. Only mount trusted images. Integrity checks detect corruption but do not identify the image publisher. Do not execute files or follow untrusted links in extracted data.
- Archive creation, extraction and report export publish via a no-replace rename on the destination filesystem. Packing rejects symbolic links and untrusted directories in the source path. Use a stable source tree. Concurrent changes to its contents are not prevented. Cancellation cannot undo an operation that has already committed. Closing the window allows one second for worker shutdown. A blocked kernel call can prevent cleanup of temporary files. Do not rely on these checks to protect against malicious processes running as your own user.
- The UI limits log previews to 24 KiB. CPU time, memory, full report size and extracted data are not globally limited. Check available disk space. Use an isolated environment for hostile inputs.
- Attribute edits affect local files and require confirmation. Only text values in the user namespace are editable. Edits use a checked file descriptor, so the value stays out of command arguments. Attribute contents can still be readable by others. Never store secrets in them.

## Supply chain

Use the [verification guide](docs/verification.md) before installing release files. Review changes to CI, build.rs, mise tasks, lockfiles, scripts and dependency policy. The release signing job has OIDC access and no repository write permission. Only the draft job can write releases. GitHub build provenance covers all four archives. A signature identifies the producing workflow and artifact bytes. It does not establish that the code is safe.
