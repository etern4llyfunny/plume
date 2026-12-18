"""The terminal should validate its arguments before connecting to a display."""

import os
import subprocess
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


class TerminalOptions(unittest.TestCase):
    def invoke(self, *args, expected=2):
        with tempfile.TemporaryDirectory() as home:
            env = dict(HOME=home, PATH="/usr/bin", LC_ALL="C.UTF-8",
                       LD_LIBRARY_PATH=os.environ.get("LD_LIBRARY_PATH", ""))
            result = subprocess.run([ROOT / "plume-terminal", *args], cwd=home, env=env,
                                    capture_output=True, text=True, timeout=5)
        self.assertEqual(result.returncode, expected, result.stderr)
        return result

    def test_unicode_title_and_help(self):
        result = self.invoke("--title", "Обновление системы — Plume", "--help", expected=0)
        self.assertIn("--preferences", result.stdout)
        self.assertIn("--execute", result.stdout)

    def test_missing_command(self):
        for option in ("-e", "--execute", "--"):
            with self.subTest(option=option):
                self.assertIn("команду", self.invoke(option).stderr)
                self.invoke(option, "")

    def test_invalid_options(self):
        for args in (("--hold",), ("--preferences", "-e", "true"), ("--unknown",),
                     ("--title",), ("--directory", ""), ("unexpected",)):
            with self.subTest(args=args):
                self.invoke(*args)
        self.assertIn("Папка", self.invoke("-d", "Нет такой папки", "-e", "true").stderr)
