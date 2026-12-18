import os
import shlex
import subprocess
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


class FileTransfers(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        build = tempfile.TemporaryDirectory()
        cls.addClassCleanup(build.cleanup)
        cls.tool = Path(build.name) / "transfer"
        flags = subprocess.check_output(["pkg-config", "--cflags", "--libs", "gio-2.0"], text=True)
        subprocess.run([*shlex.split(os.environ.get("CC", "cc")), "-Wall", "-Wextra", "-I.",
                        "tests/transfer.c", "plume-transfer.c", "-o", cls.tool,
                        *shlex.split(flags)], cwd=ROOT, check=True)

    def setUp(self):
        temp = tempfile.TemporaryDirectory(dir="/tmp")
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name)
        self.source = self.home / "папка 1"
        self.source.mkdir(mode=0o700)
        self.file = self.source / "file"
        self.file.write_bytes(b"data" * 8192)
        self.target = self.home / "папка 2"

    def transfer(self, source, target, operation="copy", action="", expected=0):
        result = subprocess.run([self.tool, source, target, operation, action],
                                capture_output=True, text=True, timeout=6,
                                env=dict(os.environ, GIO_USE_VFS="local", G_DEBUG="fatal-warnings"))
        self.assertEqual(result.returncode, expected, result.stderr)

    def second_volume(self):
        base = Path("/dev/shm")
        if not os.access(base, os.W_OK) or base.stat().st_dev == self.home.stat().st_dev:
            self.skipTest("Two writable filesystems required")
        temp = tempfile.TemporaryDirectory(dir=base)
        self.addCleanup(temp.cleanup)
        return Path(temp.name) / "target"

    def test_preserves_files_links_and_permissions(self):
        (self.source / "link").symlink_to("file")
        (self.source / "broken").symlink_to("missing")
        (self.source / "sub").mkdir()
        (self.source / "sub/.hidden").write_text("secret")
        self.transfer(self.source, self.target)
        self.assertEqual((self.target / "file").read_bytes(), self.file.read_bytes())
        self.assertEqual((self.target / "link").readlink(), Path("file"))
        self.assertEqual((self.target / "broken").readlink(), Path("missing"))
        self.assertEqual((self.target / "sub/.hidden").read_text(), "secret")
        self.assertEqual(self.target.stat().st_mode & 0o777, 0o700)

    def test_no_overwrite_or_recursive_copy(self):
        self.target.write_text("keep")
        for operation in ("copy", "move"):
            self.transfer(self.file, self.target, operation, expected=1)
            self.assertEqual(self.target.read_text(), "keep")
            self.assertTrue(self.file.is_file())
        alias = self.home / "alias"
        alias.symlink_to(self.source)
        self.transfer(self.source, alias / "loop", expected=1)
        self.assertFalse((self.source / "loop").exists())

    def test_cancellation_keeps_source_and_removes_partial_file(self):
        self.transfer(self.file, self.target, action="cancel", expected=2)
        self.assertEqual(list(self.home.iterdir()), [self.source])
        self.assertEqual(self.file.read_bytes(), b"data" * 8192)

    def test_move_between_volumes(self):
        target = self.second_volume()
        (self.source / "link").symlink_to("file")
        self.transfer(self.source, target, "move")
        self.assertFalse(self.source.exists())
        self.assertEqual((target / "file").read_bytes(), b"data" * 8192)
        self.assertEqual((target / "link").readlink(), Path("file"))

    def test_new_files_are_not_deleted_after_copy(self):
        target = self.second_volume()
        self.transfer(self.source, target, "move", "add", expected=1)
        self.assertEqual((self.source / "new").read_text(), "changed")
        self.assertEqual((target / "file").read_bytes(), b"data" * 8192)

    def test_changed_files_are_not_deleted_after_copy(self):
        self.transfer(self.source, self.second_volume(), "move", "change", expected=1)
        self.assertEqual(self.file.read_text(), "changed")
