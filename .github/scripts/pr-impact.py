"""Recognize documentation-only PR merges and check the published guides."""

import hashlib
import re
import subprocess
import sys
import tomllib
from pathlib import Path
from urllib.parse import unquote, urlsplit

# Notices and licenses are verified against packaged artifacts by full CI.
DOCS = {
    "CONTRIBUTING.md",
    "README.md",
    "SECURITY.md",
    "docs/capabilities.md",
    "docs/performance.md",
    "docs/release-notes.md",
    "docs/releasing.md",
    "docs/translations.md",
    "docs/usage.md",
    "docs/verification.md",
}


def classify(merge, base, head):
    if not all(re.fullmatch(r"[a-f0-9]{40}", sha) for sha in (merge, base, head)):
        return "full"
    try:
        parents = subprocess.check_output(
            ["git", "show", "-s", "--format=%P", merge]
        ).split()
        if parents != [base.encode(), head.encode()]:
            return "full"
        # Compare the effective merge tree. Preserve arbitrary path bytes and
        # inspect both sides of renames without GitHub's changed-file limit.
        diff = subprocess.check_output(
            ["git", "diff", "--raw", "--no-abbrev", "--no-renames", "-z", base, merge]
        )
    except (OSError, subprocess.CalledProcessError):
        return "full"
    fields = diff.split(b"\0")
    if len(fields) < 3 or len(fields) % 2 != 1 or fields[-1]:
        return "full"
    for metadata, path in zip(fields[0:-1:2], fields[1:-1:2], strict=True):
        if not re.fullmatch(rb":100644 100644 [a-f0-9]{40} [a-f0-9]{40} M", metadata):
            return "full"
        if path.decode("utf-8", "surrogateescape") not in DOCS:
            return "full"
    return "docs"


def build_key():
    # Ignore only file contents, preserving path, mode, additions and deletions.
    # These drivers run against the rebuilt packages even when Rust is unchanged.
    drivers = {
        ".github/scripts/test-install.sh",
        ".github/scripts/test-wayland.sh",
        ".github/scripts/studio-window.awk",
        ".github/scripts/test-performance.sh",
        ".github/scripts/test-desktop.sh",
        ".github/scripts/test-smoke.sh",
        ".github/scripts/gui-flows.py",
    }
    digest = hashlib.sha256()
    for entry in subprocess.check_output(["git", "ls-files", "--stage", "-z"]).split(b"\0"):
        if not entry:
            continue
        metadata, path = entry.split(b"\t", 1)
        mode, _, stage = metadata.split()
        name = path.decode("utf-8", "surrogateescape")
        if stage == b"0" and (
            (mode == b"100644" and name in DOCS)
            or (mode in (b"100644", b"100755") and name in drivers)
        ):
            entry = mode + b" - 0\t" + path
        digest.update(entry + b"\0")
    return digest.hexdigest()


def check_docs():
    version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]
    root = Path.cwd()
    for name in sorted(DOCS):
        doc = Path(name)
        text = doc.read_text(encoding="utf-8")
        if not text.strip():
            sys.exit(f"{name} is empty")
        if name == "docs/release-notes.md" and not text.startswith(
            f"## DwarFS Studio {version}\n"
        ):
            sys.exit(f"{name} must start with the release heading for {version}")
        # The guides use inline Markdown links and simple heading anchors.
        for link in re.findall(r"\]\(([^)\n]+)\)", text):
            url = urlsplit(link)
            if url.scheme or url.netloc:
                continue
            target = (doc.parent / unquote(url.path) if url.path else doc).resolve()
            if not target.is_relative_to(root) or not target.exists():
                sys.exit(f"{name}: broken local link {link}")
            if url.fragment and target.suffix == ".md":
                headings = re.findall(r"^#+ (.+)$", target.read_text(), re.MULTILINE)
                anchors = {
                    re.sub(r"[^\w -]", "", h.lower()).replace(" ", "-")
                    for h in headings
                }
                if unquote(url.fragment) not in anchors:
                    sys.exit(f"{name}: broken heading link {link}")


if __name__ == "__main__":
    if sys.argv[1:] == ["--check-docs"]:
        check_docs()
    elif sys.argv[1:] == ["--build-key"]:
        print(build_key())
    else:
        print(classify(*sys.argv[1:]) if len(sys.argv) == 4 else "full")
