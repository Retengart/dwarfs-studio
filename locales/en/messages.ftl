### DwarFS

language-name = English

## Form fields

field-source = Source folder
field-archive = New image file
field-level = Compression
field-image = Image file
field-destination = New destination folder
field-pattern = File pattern
field-mountpoint = Empty mount folder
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
hint-inspect = View metadata, browse file names or verify every block.
hint-extract = A new folder will be created. Leave the pattern empty for all files.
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
