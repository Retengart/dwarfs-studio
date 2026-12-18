### DwarFS

language-name = English

## Form fields

field-source = Source folder
field-archive = New image file
field-level = Compression
field-image = Image file
field-destination = New destination folder
field-pattern = File pattern
field-mountpoint = Mount folder (leave blank to create automatically)
field-local-path = Local file or folder
field-attribute = Attribute name

## Commands

action-pack = Create image
action-info = Details
action-list = Files
action-verify = Verify
action-extract = Extract
action-mount = Mount
action-unmount = Unmount
action-list-attributes = List
action-read-attribute = Read

## Sidebar

nav-create = Create
nav-inspect = Inspect
nav-extract = Extract
nav-mount = Mount
nav-attributes = Attributes

## Page titles

title-create = Create an image
title-inspect = Inspect an image
title-extract = Extract files
title-mount = Mount an image
title-attributes = Extended attributes

## Page instructions

hint-create = Save to a new file outside the source folder.
hint-inspect = Drop an image here, press Ctrl+O or enter a path and press Enter.
hint-extract = Choose a new folder or archive. Tree selections take precedence over the pattern.
hint-mount = Read-only via FUSE. Only the mount point is needed to unmount.
hint-attributes = Read local attributes or edit text values in user.*.

## Results and controls

status-ready = Ready
status-cancelling = Cancelling…
status-cancelled = Cancelled
status-done = Completed
status-failed = Failed
theme-light = Light theme
theme-dark = Dark theme
confirm-write = Write or replace attribute?
confirm-delete = Remove attribute?
confirm = Confirm
cancel = Cancel
value = New value
compression-hint = 0 fast   /   9 smallest
browse = Browse
write = Write
remove = Remove
file-list = File list
save-report = Save full report…
output = Output
back = Back
expand = Expand
filter = Filter output
copy = Copy
clear = Clear
no-matches = No matches

## DwarFS operations

outside-source = Save the image outside the source folder.
saved = Image saved to { $path }
empty-image = The image is empty.
verified = Integrity check passed.
image-read = Image read successfully.
temporary-folder = Temporary folder
extracted = Extracted to { $path }
protected-image = Choose an image other users cannot modify.
busy-mount = Already mounted here.
mount-point = Mount point
empty-mount = Choose an empty mount folder.
missing-mount = DwarFS mount not found.
mounted = Mounted read-only at { $path }
single-mount = Expected exactly one DwarFS mount here.
unmounted = Unmounted from { $path }
user-only = Use a user.* attribute.
own-file = Choose your own file or folder, without symlinks.
updated = Attribute updated.
name-required = Enter an attribute name.
no-output = No output.
destination-required = Enter a new destination.
exists = Path already exists: { $path }
missing-parent = Parent folder missing.
staging = Temporary folder in { $path }
cancelled = Operation cancelled.
publishing = Saving to { $path }
unsafe-directory = Unsafe directory permissions on { $path }.
regular-image = Choose a regular image file: { $path }
exported = Report saved to { $path }
picker-error = Cannot select a local path. Check the XDG file chooser portal.
utf8 = Path must be UTF-8.
truncated-tail = Showing the last 24 KiB.
truncated-head = Showing the first 24 KiB only.
reading = Reading output
choose-folder = Choose a folder: { $path }
choose-file = Choose a regular file: { $path }
images = DwarFS images
all-files = All files
disconnected = Worker disconnected.
panic = Worker failed.
spawn = Cannot start worker
invalid-level = Choose a level from 0 to 9.

## Active operations

running-pack = Creating image…
running-verify = Verifying blocks…
running-inspect = Reading image…
running-extract = Extracting files…
running-mount = Mounting image…
running-unmount = Unmounting image…
running-write = Updating attribute…
running-read = Reading attributes…
running-picker = Choosing path…
running-export = Exporting…

# Number of visible lines after filtering the output.
matching-lines = { $count ->
    [one] { $count } matching line
   *[other] { $count } matching lines
}

write-report = Writing report failed
status-partial = Partial preview

adv-workers = Worker threads per pool
adv-memory = Block memory limit (MiB)
adv-cache = Block cache (MiB)
adv-readahead = Read ahead (MiB)
adv-bits = Block size exponent (24 = 16 MiB)
adv-filters = Ordered rules, e.g. + *.txt; - *
adv-owner = Owner (UID)
adv-group = Group (GID)
adv-time = Modification time (Unix seconds)
adv-keep = Store access and change times
adv-recompress = Recompress a trusted image
adv-codec = Block compression
adv-checksum = File checksum
adv-format = Output (— = directory, pax and gnutar = TAR)

browser-search = Search all paths
browser-selected = Selected files and links
browser-clear = Clear selection
browser-invalid = Invalid or unsupported file tree
tree-limit = Tree exceeds memory or nesting limits. Export the file list instead.
invalid-output = Unexpected output type
raw-metadata = Raw metadata (JSON)
privacy = Privacy
privacy-help = Omit history and image creation time. Studio always omits the command line.
settings-more = Advanced settings
queue = Queue
queue-add = Add to queue
queue-run = Run queue
preview-command = Preview command
tree-load = Browse files
tree-extract = Extract selection
tree-priority = Selection overrides the pattern
profile = Profile name
profile-save = Save profile
remember = Remember last 10 images on this computer
mounted-list = Mounted images
refresh-list = Refresh
space-check = Check free space
space-free = Available
space-original = Uncompressed image contents
archive-target = New archive file
profile-reset = Reset options
about-studio = About Studio
profile-manager = Profiles and recent images
preview-note = Logical command. Sandbox and temporary paths may differ.

tree-name = Name
tree-size = Size
tree-mode = Permissions
workspace = Workspace
tools = Tools
open-image = Open image
advanced = Options
profiles = Profiles
command = Command
report = Export
drop-image = Open a DwarFS image or drop it here
read-only = Read only
new-image = New image
level-fast = Faster
level-small = Smaller
hide-sidebar = Toggle sidebar
close-panel = Close panel
edition-system = System tools
edition-bundled = Bundled tools
empty-queue = Add an operation from the current tab
no-mounts = No mounted images
inspect-tab = Files
log-tab = Log
confirm-path = Target
results-tab = Results
language = Language
file-preview = Preview file
file-properties = Properties
file-copy-path = Copy path
file-unsupported = Preview unavailable. Use UTF-8 text up to 256 KiB or PNG, JPEG, GIF or WebP up to 8 MiB and 4096 pixels per side.
adv-input-list = File list (absolute path)
adv-header = Header file (absolute path)
adv-categories = Categorizers, in order
adv-file-hash = Deduplication hash (none = off)
adv-order = Data order
adv-resolution = Timestamp resolution
adv-offset = Image offset (bytes)
adv-disk-writers = Extra disk writers
adv-archive-filter = Archive filter
adv-archive-level = Archive compression level
adv-remove-header = Remove header
adv-list-error = Use relative paths within the source directory, one per line
adv-path-error = Specify an absolute path to a regular file
open-mount = Open in file manager
file-toggle-selection = Toggle selection
detail-version = Format
detail-original = Original file system
detail-compressed = Compressed data
detail-data = Uncompressed data
detail-block-size = Block size
detail-blocks = Blocks
detail-inodes = Inodes
detail-packed-metadata = Compressed metadata
detail-metadata = Uncompressed metadata
detail-header = Header version
detail-time = Timestamp resolution (s)
detail-creator = Created with
detail-date = Created on (UTC)
detail-features = Features
detail-options = Options
detail-separator = Path separator
detail-empty = No matching properties
detail-overview = Overview
detail-compression = Compression
detail-memory = Metadata
detail-sections = Sections
detail-history = History
detail-algorithms = Compression (blocks)
detail-no-history = No recorded history
detail-sensitive = May contain command lines and private paths
detail-previous = Previous page
detail-next = Next page
detail-limit = This report exceeds 8 MiB. Use Export to save the JSON report.
checksums = Checksums
pack-elapsed = Elapsed
pack-written = Written
pack-source = Source size
pack-size = Image size
pack-memory = Memory usage
pack-speed = Compression speed
pack-blocks = Blocks written
pack-files = Files
pack-ready = Image created
pack-again = Back to settings
pack-finalizing = Finishing write…
pack-duplicates = Duplicate files
pack-dedup-saved = Saved by deduplication
pack-segment-saved = Saved by segmentation
pack-scanned = Scanned
config-regular = Expected a regular configuration file
queue-changed = The queue changed in another window. Click Refresh in Queue.
adv-list-filter = An input list and filters cannot be used together.
image-draft = Press Enter to open this path
aux-unsafe = Choose a regular header or list file owned by you or root without symlinks or group/other write access.
aux-limit = Each header and input list is limited to 64 MiB. A list can contain up to 1,000,000 paths.
private-mode = This filesystem cannot enforce owner-only permissions. Choose another destination.
verify-pack = Verify integrity before saving
pack-check-failed = Image verification failed. The image was not saved.
pack-savings = Space saved
pack-ratio = Compression ratio
pack-average = Average speed
space-logical = File data by path
space-unique = File data counting hard links once
space-surplus = Estimated space remaining
space-deficit = Estimated shortfall
space-estimate = Estimate excludes filesystem overhead, sparse allocation and archive encoding.
queue-active = Another window is using the queue. Refresh when it finishes.
queue-unfinished = Job status unknown. Check other windows and the output before retrying.
queue-retry = Return to front of queue
pack-export = Save JSON with SHA-256
pack-changed = The image changed after packing.
scan-source = Analyze folder
scan-running = Analyzing folder…
scan-scope = Entire source folder, before filters and input lists
scan-folders = Subfolders
scan-links = Symbolic links
scan-hardlinks = Additional hard links
scan-special = Special entries
scan-sparse = Possibly sparse or compressed files
scan-attributes = Files and folders with extended attributes
scan-acl = Of those, with POSIX ACLs
scan-errors = Read or metadata errors
scan-allocated = Allocated file data, counting hard links once
scan-warning = Check restoration before deleting originals. Extended attributes, ACLs, special files and sparse layout may be lost.
compare-images = Compare active image with this tab
comparison-scope = Paths, types, sizes and permissions. File contents were not checked.
pack-growth = Size increase
comparison-changed = The folder or file changed during comparison, or its size is unreliable.
auto-level = Auto
auto-running = Testing compression levels
auto-hint = Test 1, 4 and 7 on up to 8 MiB from 32 files. Apply the fastest within 3% of the smallest sample image. Full results may differ.
auto-sample = Sample, one worker
auto-empty = No readable nonempty regular files among the first 4096 entries.
auto-unsupported = Choose a folder with automatic compression and no filters, input list, categories or header.
auto-selected = Applied level
content-folder = Compare with folder
content-images = Compare regular files by path and SHA-256 with this image
content-running = Comparing file contents (SHA-256)…
content-invalid = Invalid or incomplete file stream. Comparison aborted.
content-scope = Regular files by relative path and SHA-256. Excludes metadata, directories and symbolic links.
tree-disk = Disk index
scan-coverage = Scope
scan-caution = Warning
diff-title = Comparison
diff-result = Result
diff-equal = No differences found
diff-empty = No entries to compare
diff-found = Differences found
diff-first = First source
diff-second = Second source
diff-left = Only in first
diff-right = Only in second
diff-modified = Changed
diff-same = Matching
diff-truncated = Only the first differences are shown. Counts cover all entries.
auto-title = Compression trials
auto-preset = Level
auto-rule = Selection rule
space-title = Disk space
diff-status = Status
diff-path = Relative path
history-tool = Tool
history-argument = Argument
history-libraries = Libraries
history-system = System
history-compiler = Compiler
history-time = Timestamp (UTC)
