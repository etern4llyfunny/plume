"""Exercise plume-image and plume-text on a private headless Wayfire output."""

import os
import struct
import subprocess
import sys
import time
import unittest
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests"))
import nested

IMAGE_ID = "org.ouvert.plume.image"
TEXT_ID = "org.ouvert.plume.text"


def make_png(width, height, rgb):
    def chunk(tag, data):
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    raw = (b"\x00" + bytes(rgb) * width) * height
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(raw))
        + chunk(b"IEND", b"")
    )


def view(app_id, **state):
    return next((item for item in nested.call("window-rules/list-views")
                 if item.get("mapped") and item["app-id"] == app_id
                 and all(item.get(k) == v for k, v in state.items())), None)


class Apps(nested.NestedSession):
    def setUp(self):
        self.enable_input()

    def window(self, app_id, exe_name, **state):
        item = nested.wait_for(lambda: view(app_id, **state), f"{app_id} {state}")
        self.assertEqual(Path(f"/proc/{item['pid']}/exe").resolve(),
                         (nested.ROOT / exe_name).resolve())
        return item

    def region(self, box, x, y, w, h):
        area = f"{int(box['x']) + int(x)},{int(box['y']) + int(y)} {int(w)}x{int(h)}"
        return subprocess.check_output(["grim", "-t", "ppm", "-g", area, "-"],
                                       env=self.env, timeout=3)

    def test_apps_image_browse_rotate_zoom_fullscreen(self):
        folder = self.home / "pics"
        folder.mkdir()
        first = folder / "a_red.png"
        second = folder / "b_blue.png"
        first.write_bytes(make_png(200, 100, (255, 0, 0)))
        second.write_bytes(make_png(100, 200, (0, 0, 255)))

        proc = self.start_child(nested.ROOT / "plume-image", str(first))
        win = self.window(IMAGE_ID, "plume-image", title="a_red.png")
        time.sleep(0.25)

        self.key("RIGHT")
        self.window(IMAGE_ID, "plume-image", title="b_blue.png")
        self.key("LEFT")
        win = self.window(IMAGE_ID, "plume-image", title="a_red.png")
        time.sleep(0.25)

        box = win["geometry"]
        before = self.region(box, 120, 80, box["width"] - 240, box["height"] - 160)
        self.key("R")
        nested.wait_for(
            lambda: self.region(box, 120, 80, box["width"] - 240, box["height"] - 160) != before,
            "rotated image",
        )
        for key in ("1", "EQUAL", "MINUS", "0"):
            self.key(key)
        self.key("F11")
        self.window(IMAGE_ID, "plume-image", fullscreen=True)
        time.sleep(0.25)
        self.key("ESC")
        self.window(IMAGE_ID, "plume-image", fullscreen=False)

        nested.call("window-rules/close-view", {"id": win["id"]})
        self.assertEqual(proc.wait(timeout=4), 0)

    def test_apps_image_corrupt_file(self):
        bad = self.home / "bad.png"
        bad.write_bytes(b"not a valid png")
        proc = self.start_child(nested.ROOT / "plume-image", str(bad))
        win = self.window(IMAGE_ID, "plume-image")
        dialog = self.window("plume-image", "plume-image", pid=win["pid"])
        self.key("ESC")
        nested.wait_for(lambda: not view("plume-image", id=dialog["id"]), "error dialog dismissal")
        nested.call("window-rules/close-view", {"id": win["id"]})
        self.assertEqual(proc.wait(timeout=4), 0)

    def test_apps_text_find_edit_confirm_and_save(self):
        doc = self.home / "note.txt"
        doc.write_text("alpha beta alpha\n")
        proc = self.start_child(nested.ROOT / "plume-text", str(doc))
        win = self.window(TEXT_ID, "plume-text")
        time.sleep(0.25)

        self.key("LEFTCTRL", "F")
        for key in ("B", "E", "T", "A"):
            self.key(key)
        self.key("ENTER")
        self.key("ESC")
        time.sleep(0.15)
        self.key("X")
        time.sleep(0.15)

        # Closing a modified tab asks for confirmation instead of losing edits.
        nested.call("window-rules/close-view", {"id": win["id"]})
        dialog = self.window("plume-text", "plume-text", pid=win["pid"])
        self.assertEqual(doc.read_text(), "alpha beta alpha\n")
        self.key("ESC")
        nested.wait_for(lambda: not view("plume-text", id=dialog["id"]), "close cancel")

        self.key("LEFTCTRL", "S")
        nested.wait_for(lambda: doc.read_text() == "alpha x alpha\n", "saved file")
        nested.call("window-rules/close-view", {"id": win["id"]})
        self.assertEqual(proc.wait(timeout=4), 0)


if __name__ == "__main__":
    if "PLUME_TEST_BIN" in os.environ:
        nested.ROOT = Path(os.environ["PLUME_TEST_BIN"]).resolve(strict=True)
    unittest.main()
