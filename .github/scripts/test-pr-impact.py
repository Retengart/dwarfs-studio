"""Check PR routing against real Git trees, including unsafe shortcuts."""

import runpy
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("pr-impact.py").resolve()


class ImpactTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.git("init", "-q")
        self.git("config", "user.name", "test")
        self.git("config", "user.email", "test@localhost")
        self.git("config", "commit.gpgsign", "false")
        (self.root / "docs").mkdir()
        for name in runpy.run_path(str(SCRIPT))["DOCS"]:
            (self.root / name).write_text("## DwarFS Studio 1.0.0-rc.1\n")
        (self.root / "Cargo.toml").write_text('[package]\nversion = "1.0.0-rc.1"\n')
        self.git("add", ".")
        self.base = self.git("commit-tree", self.git("write-tree"), "-m", "base")

    def git(self, *args):
        return subprocess.check_output(
            ["git", "-c", "core.hooksPath=/dev/null", *args], cwd=self.root, text=True
        ).strip()

    def scope(self, *, mismatch=False):
        self.git("add", "-A")
        tree = self.git("write-tree")
        head = self.git("commit-tree", tree, "-p", self.base, "-m", "head")
        merge = self.git(
            "commit-tree", tree, "-p", self.base, "-p", head, "-m", "merge"
        )
        return subprocess.check_output(
            [sys.executable, SCRIPT, merge, self.base, self.base if mismatch else head],
            cwd=self.root,
            text=True,
        ).strip()

    def test_only_confirmed_guide_edits_skip_packaging(self):
        self.assertEqual(self.scope(), "full")
        (self.root / "docs/usage.md").write_text("new guide")
        (self.root / "docs/release-notes.md").write_text("new notes")
        self.assertEqual(self.scope(), "docs")
        self.assertEqual(self.scope(mismatch=True), "full")
        for path in [
            "unknown.md",
            "docs/appimage-notices.md",
            "THIRD_PARTY_NOTICES.md",
            "src.rs",
            "extra\nREADME.md",
        ]:
            with self.subTest(path=path):
                file = self.root / path
                file.write_text("changed")
                self.assertEqual(self.scope(), "full")
                file.unlink()

    def test_mode_changes_deletions_and_symlinks_require_full_ci(self):
        doc = self.root / "README.md"
        doc.chmod(0o755)
        self.assertEqual(self.scope(), "full")
        doc.unlink()
        self.assertEqual(self.scope(), "full")
        doc.symlink_to("Cargo.toml")
        self.assertEqual(self.scope(), "full")

    def test_docs_require_matching_release_and_local_links(self):
        def check():
            return subprocess.run(
                [sys.executable, SCRIPT, "--check-docs"],
                cwd=self.root,
                capture_output=True,
                check=False,
            )

        readme = self.root / "README.md"
        readme.write_text("[guide](docs/usage.md#dwarfs-studio-100-rc1)")
        self.assertEqual(check().returncode, 0)
        for link in ["docs/usage.md#missing", "missing.md", "../Cargo.toml"]:
            readme.write_text(f"[guide]({link})")
            self.assertIn(b"broken", check().stderr)
        readme.write_text("guide")
        (self.root / "docs/release-notes.md").write_text("## DwarFS Studio 1.0.0\n")
        self.assertIn(b"release heading", check().stderr)


if __name__ == "__main__":
    unittest.main()
