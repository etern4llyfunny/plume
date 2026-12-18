import base64
import concurrent.futures
import configparser
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PNG = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk"
                       "+A8AAQUBAScY42YAAAAASUVORK5CYII=")


class HistoryTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.config = self.home / "config" / "plume"
        self.config.mkdir(parents=True)
        self.cache = self.home / "cache" / "plume"
        self.file = self.cache / "clipboard.ini"

    def store(self, data, image=False, **extra):
        env = dict(HOME=str(self.home), PATH="/usr/bin", XDG_CONFIG_HOME=str(self.config.parent),
                   XDG_CACHE_HOME=str(self.cache.parent), CLIPBOARD_STATE="data")
        env.update(extra)
        subprocess.run([ROOT / "plume-clip", "--store-image" if image else "--store"],
                       input=data, timeout=6, check=True, env=env)

    def items(self):
        file = configparser.ConfigParser(interpolation=None)
        file.read(self.file, encoding="utf-8")
        return [file[f"Item{i}"]["data"] for i in range(file.getint("History", "count"))]

    def test_binary_text_privacy_and_limits(self):
        for state in ("sensitive", "clear", "nil"):
            self.store(b"never save", CLIPBOARD_STATE=state)
        for data in (b"\xff\xff", b"nul\0test", b"t" * 65537, b""):
            self.store(data)
        self.store(b"not an image", image=True)
        self.assertFalse(self.file.exists())
        self.store("Пример".encode())
        self.store(b"second")
        self.store("Пример".encode())
        self.assertEqual(self.items(), ["Пример", "second"])
        self.assertEqual(self.file.stat().st_mode & 0o777, 0o600)
        (self.config / "privacy.ini").write_text("[Privacy]\nclipboard_history=false\n")
        self.store(b"disabled")
        self.assertEqual(self.items(), ["Пример", "second"])

    def test_image_deduplication_and_eviction(self):
        self.store(PNG, image=True)
        self.store(PNG, image=True)
        image, = self.items()
        self.assertEqual(Path(image).read_bytes(), PNG)
        self.assertEqual(Path(image).stat().st_mode & 0o777, 0o600)
        for i in range(30):
            self.store(str(i).encode())
        self.assertFalse(Path(image).exists())
        self.assertEqual(self.items(), [str(i) for i in reversed(range(30))])

    def test_unrelated_files_are_never_purged(self):
        self.cache.mkdir(parents=True)
        other = self.home / ("clip-" + "0" * 64 + ".png")
        other.write_bytes(PNG)
        link = self.cache / other.name
        link.symlink_to(other)
        self.file.write_text(f"[History]\ncount=2\n[Item0]\nimage=true\ndata={other}\n"
                             f"[Item1]\nimage=true\ndata={link}\n")
        self.store(b"test")
        self.assertEqual(self.items(), ["test"])
        self.assertEqual(other.read_bytes(), PNG)
        self.assertTrue(link.is_symlink())

    def test_concurrent_updates(self):
        messages = {f"item-{i}" for i in range(20)}
        with concurrent.futures.ThreadPoolExecutor(max_workers=5) as pool:
            list(pool.map(self.store, (value.encode() for value in messages)))
        self.assertEqual(set(self.items()), messages)

    def test_private_nested_history(self):
        self.store(b"private", PLUME_NESTED="1", PLUME_RUNTIME=str(self.home))
        self.assertFalse(self.file.exists())
        self.assertTrue((self.home / "clipboard/clipboard.ini").exists())
