# Choosing compression and checking a build

## Test a sample

Choose a source folder on **Create**. **Auto** retains its original rule. Among levels 1, 4 and 7 it applies the fastest level within 3% of the smallest sample image. For more control, open **Compression trials**.

The switches select candidates for **Benchmark selected**. Pressing a goal name applies its settings to the form. You can adjust them in **Advanced** and save a named profile. Starting a benchmark leaves the form unchanged.

With two or more profiles, Studio recommends the fastest build whose sample image is at most 3% larger than the smallest measured image. A tie in build time favors the smaller image. The report shows the extra bytes and build times for the recommended and smallest profiles. For example, among images of 100,000, 103,000 and 104,000 bytes, only the first two qualify. Read speed and sampled memory are shown separately and do not influence this rule.

Choose **Apply profile** to copy the recommendation into the form. Changing the source folder clears the sample report. Run the test again if the contents change. A single selected profile produces measurements only. Studio warns if all measured images are larger than the sample.

| Goal | Level | Block size | Block codec |
| --- | ---: | ---: | --- |
| Smallest size | 9 | 16 MiB | Engine default |
| Balanced | 7 | 4 MiB | Engine default |
| Fast access | 3 | 256 KiB | LZ4 |
| Fast build | 1 | 1 MiB | Engine default |
| Low memory | 1 | 256 KiB | Engine default |

Small blocks reduce how much data a random read has to decompress. Large blocks can improve compression at the cost of more work per read. Low memory also sets each worker count to one and caps the engine memory setting at 128 MiB, retaining a lower positive limit. This setting does not cap total process RSS. Switching to another goal preserves worker counts and memory settings. Check the advanced settings before a large build.

All candidates use the same private sample in `/dev/shm`, up to 8 MiB from at most 32 regular files. Keep filters, lists, categories and the header empty. Each benchmark uses one worker per stage and privacy mode. Each candidate gets its own fresh image. The report shows the measured size, percentage of input bytes, build speed and time, sampled peak RSS of the builder and reported deduplication savings. An em dash marks unavailable counters.

The read tests stream the whole sample image, then retrieve up to three randomly chosen nonempty members individually. The same members are used for each candidate. Single-file time is the mean across those reads. Timings include sandbox startup, extraction and tar transfer. Cached data, short runs, compression of partial files and the sampled memory peak all limit extrapolation to a real archive. These are end-to-end measurements on the sample. They do not predict mounted FUSE latency or guarantee the best settings for the full input.

## Measure the full image

Set the final destination before choosing **Measure image**. This performs a complete build in a private directory beside the destination. Allow the same time and disk space as for a normal build. The regular integrity switch applies. Recompression supports this mode too.

Review the measured size, counters and elapsed time. **Save image** publishes the measured file without recompressing or replacing an existing destination. The source can change after measurement without affecting the measured bytes. **Discard and edit**, leaving the result view or closing Studio normally discards the temporary image. A forced shutdown can leave a private `.dwarfs-gui-*` directory. Trial actions are interactive and are excluded from queued builds.

## Check the source before saving

For a folder, **Measure image + SHA-256** also verifies image integrity and compares regular files by relative path and SHA-256 before offering to save. Keep the source stable throughout. Studio records file identities before packing, honors native filters including pruned directories, and refuses mismatched contents, missing or unexpected regular files, detected changes and read failures. This mode requires Linux `openat2`, sandboxed image access and temporary SQLite storage. It does not support input lists or recompression.

Review differences in permission bits, UID, GID and modification time at second precision. The counts compare regular files with their extracted tar headers and include intentional overrides. Unavailable fields count as differences. Metadata differences alone do not block saving. No check is made for directories, symlink targets, special files, extended attributes, ACLs, sparse layout or hard-link relationships. This is a consistency check during a scan. It cannot provide an atomic source snapshot.

After saving, **Save JSON with SHA-256** records the image digest, integrity result, regular-file check and metadata difference counts without recording source paths.
