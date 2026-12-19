"""Exercise packaging in a disposable repository, including CI's tag checks."""

import os
import tempfile
import unittest
import zipfile
from pathlib import Path

from build import git, package, revision


class BuildTests(unittest.TestCase):
    def setUp(self):
        repo = tempfile.TemporaryDirectory()
        self.addCleanup(repo.cleanup)
        self.addCleanup(os.chdir, Path.cwd())
        os.chdir(repo.name)
        git("init", "-q")
        git("config", "user.email", "build@example.invalid")
        git("config", "user.name", "Build test")
        git("config", "commit.gpgsign", "false")
        git("config", "core.autocrlf", "false")
        Path("source").write_bytes(b"one")
        git("add", "source")
        git("commit", "-qm", "initial")
        git("tag", "v1.2.3")

    def test_count_hash_and_release_guards(self):
        head = git("rev-parse", "HEAD").decode().strip()
        self.assertEqual(revision("1.2.3", "v1.2.3"), f"c1-{head[:7]}")
        with self.assertRaisesRegex(ValueError, "Cargo.toml"):
            revision("1.2.4", "v1.2.3")
        git("commit", "--allow-empty", "-qm", "second")
        self.assertRegex(revision("1.2.3"), r"^c2-[0-9a-f]{7}$")
        with self.assertRaisesRegex(ValueError, "different commit"):
            revision("1.2.3", "v1.2.3")

    def test_edits_staged_changes_and_untracked_sources(self):
        Path("source").write_bytes(b"two")
        edited = revision("1.2.3")
        self.assertRegex(edited, r"^c1-[0-9a-f]{7}-d[0-9a-f]{6}$")
        git("add", "source")
        self.assertEqual(revision("1.2.3"), edited)
        Path("new file").write_bytes(b"three")
        added = revision("1.2.3")
        self.assertNotEqual(edited, added)
        Path("new file").write_bytes(b"four")
        self.assertNotEqual(added, revision("1.2.3"))
        with self.assertRaisesRegex(ValueError, "clean"):
            revision("1.2.3", "v1.2.3")

    def test_shallow_history_never_reports_a_false_count(self):
        git("clone", "-q", "--depth=1", "--no-local", ".", "copy")
        os.chdir("copy")
        with self.assertRaisesRegex(ValueError, "full history"):
            revision("1.2.3")

    def test_zip_and_executable_have_the_same_build_name(self):
        build = f"1.2.3-{revision('1.2.3')}"
        exe = Path("str-launcher.exe")
        exe.write_bytes(b"example")
        name, (asset, archive) = package(exe, Path.cwd(), build)
        self.assertEqual(name, f"STR-Launcher-v{build}-Windows")
        self.assertEqual(asset.name, name + ".exe")
        self.assertEqual(archive.name, name + ".zip")
        with zipfile.ZipFile(archive) as out:
            self.assertEqual(out.namelist(), [asset.name])
            self.assertEqual(out.read(asset.name), exe.read_bytes())


if __name__ == "__main__":
    unittest.main()
