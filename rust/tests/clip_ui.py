"""Exercise the clipboard history popup on a private Wayfire output."""

import base64
import os
import subprocess
import sys
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests"))
import nested

APP = "plume-clip"
PNG = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk"
                       "+A8AAQUBAScY42YAAAAASUVORK5CYII=")


def view(app=APP):
    return next((item for item in nested.call("window-rules/list-views")
                 if item.get("mapped") and item["app-id"] == app), None)


class Clipboard(nested.NestedSession):
    def setUp(self):
        self.enable_input()
        self.history = self.rt / "clipboard" / "clipboard.ini"
        self.addCleanup(lambda: self.history.exists() and self.history.unlink())

    def store(self, data, image=False):
        env = dict(self.env, CLIPBOARD_STATE="data")
        subprocess.run([nested.ROOT / APP, "--store-image" if image else "--store"],
                       input=data, env=env, timeout=6, check=True)

    def popup(self):
        item = nested.wait_for(view, APP)
        self.assertEqual(item["layer"], "overlay")
        self.assertEqual(Path(f"/proc/{item['pid']}/exe").resolve(),
                         (nested.ROOT / APP).resolve())
        time.sleep(0.25)
        return item["geometry"]

    def paste(self, mime=None):
        argv = ["wl-paste", "-n"]
        if mime:
            argv.extend(["--type", mime])
        return subprocess.run(argv, env=self.env, capture_output=True, timeout=3).stdout

    def click(self, x, y):
        self.assertEqual(nested.call("stipc/move_cursor", {"x": x, "y": y}), {"result": "ok"})
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"}),
                         {"result": "ok"})

    def test_clip_shortcut_search_and_copy(self):
        self.store("первая запись\nвторая строка".encode())
        self.store(b"plume-rust-clip")
        self.key("LEFTMETA", "V")
        self.popup()
        self.run_tool(APP)
        nested.wait_for(lambda: not view(), "second activation")

        proc = self.start_child(nested.ROOT / APP)
        self.popup()
        self.key("ESC")
        self.assertEqual(proc.wait(timeout=4), 0)
        nested.wait_for(lambda: not view(), "escape dismissal")

        proc = self.start_child(nested.ROOT / APP)
        self.popup()
        for key in ("R", "U", "S", "T"):
            self.key(key)
        self.key("ENTER")
        self.assertEqual(proc.wait(timeout=4), 0)
        nested.wait_for(lambda: not view(), "copy closes popup")
        nested.wait_for(lambda: self.paste() == b"plume-rust-clip", "copied text")

    def test_clip_image_and_clear(self):
        self.store(PNG, image=True)
        self.store(b"second-entry")
        proc = self.start_child(nested.ROOT / APP)
        box = self.popup()
        for key in ("P", "N", "G"):
            self.key(key)
        self.key("ENTER")
        self.assertEqual(proc.wait(timeout=4), 0)
        nested.wait_for(lambda: not view(), "image copy closes popup")
        nested.wait_for(lambda: self.paste("image/png") == PNG, "copied PNG image")

        # Click backdrop to dismiss.
        proc = self.start_child(nested.ROOT / APP)
        box = self.popup()
        self.click(box["x"] + 20, box["y"] + 20)
        self.assertEqual(proc.wait(timeout=4), 0)
        nested.wait_for(lambda: not view(), "backdrop dismissal")

        # Two-click clear confirmation via keyboard (Shift+Tab moves from search to Clear).
        proc = self.start_child(nested.ROOT / APP)
        self.popup()
        self.key("LEFTSHIFT", "TAB")
        self.key("ENTER")
        time.sleep(0.4)
        self.assertTrue(self.history.read_text().strip().startswith("[History]"))
        self.assertIn("count=2", self.history.read_text())
        self.key("ENTER")
        nested.wait_for(lambda: "count=0" in self.history.read_text(), "cleared history")
        self.key("ESC")
        self.assertEqual(proc.wait(timeout=4), 0)
        nested.wait_for(lambda: not view(), "dismiss after clear")


if __name__ == "__main__":
    if "PLUME_TEST_BIN" in os.environ:
        nested.ROOT = Path(os.environ["PLUME_TEST_BIN"]).resolve(strict=True)
    unittest.main()
