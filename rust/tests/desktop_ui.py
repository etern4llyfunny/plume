"""Exercise the desktop background, icons, and context menu on a private Wayfire output."""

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

APP = "plume-desktop"


def solid_png(rgb):
    def chunk(tag, data):
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0)
    raw = b"\x00" + bytes(rgb)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def view(app=APP, **state):
    return next((item for item in nested.call("window-rules/list-views")
                 if item.get("mapped") and item["app-id"] == app
                 and all(item.get(k) == v for k, v in state.items())), None)


class Desktop(nested.NestedSession):
    def setUp(self):
        self.enable_input()
        desktop = self.window()
        self.assertEqual(desktop["layer"], "background")
        self.desktop_pid = desktop["pid"]
        self.box = desktop["geometry"]
        self.prefs = self.home / ".config/plume"

    def window(self, app=APP, **state):
        item = nested.wait_for(lambda: view(app, **state), f"{app} {state}")
        if app == APP:
            self.assertEqual(Path(f"/proc/{item['pid']}/exe").resolve(),
                             (nested.ROOT / APP).resolve())
        return item

    def center_pixel(self):
        geometry = f"{int(self.box['x'] + self.box['width'] / 2)},{int(self.box['y'] + self.box['height'] / 2)} 1x1"
        return subprocess.check_output(["grim", "-t", "ppm", "-g", geometry, "-"],
                                       env=self.env, timeout=3)

    def test_desktop_wallpaper_updates_live(self):
        red = self.home / "red.png"
        blue = self.home / "blue.png"
        red.write_bytes(solid_png((255, 0, 0)))
        blue.write_bytes(solid_png((0, 0, 255)))
        pref = self.prefs / "wallpaper"
        self.addCleanup(lambda: pref.exists() and pref.unlink())

        pref.write_text(f"{red}\n")
        nested.wait_for(lambda: self.center_pixel().endswith(b"\xff\x00\x00"), "red wallpaper")
        pref.write_text(f"{blue}\n")
        nested.wait_for(lambda: self.center_pixel().endswith(b"\x00\x00\xff"), "blue wallpaper")

    def test_desktop_icons_toggle_and_context_menu(self):
        ini = self.prefs / "desktop.ini"
        self.addCleanup(lambda: ini.exists() and ini.unlink())

        area = f"{int(self.box['x']) + 12},{int(self.box['y']) + 52} 140x160"

        def icons_region():
            return subprocess.check_output(["grim", "-t", "ppm", "-g", area, "-"],
                                           env=self.env, timeout=3)

        time.sleep(0.25)
        without = icons_region()
        ini.write_text("[Desktop]\nshow_icons=true\n")
        nested.wait_for(lambda: icons_region() != without, "desktop icons shown")
        ini.write_text("[Desktop]\nshow_icons=false\n")
        nested.wait_for(lambda: icons_region() == without, "desktop icons hidden")

        point = {"x": self.box["x"] + self.box["width"] / 2,
                 "y": self.box["y"] + self.box["height"] / 2}
        self.assertEqual(nested.call("stipc/move_cursor", point), {"result": "ok"})
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_RIGHT", "mode": "full"}),
                         {"result": "ok"})
        menu = self.window("", pid=self.desktop_pid, role="unmanaged")
        self.assertEqual(nested.call("stipc/move_cursor", {"x": self.box["x"] + 20, "y": self.box["y"] + 20}),
                         {"result": "ok"})
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"}),
                         {"result": "ok"})
        nested.wait_for(lambda: not view("", id=menu["id"]), "desktop menu dismissal")

    def test_desktop_secondary_output(self):
        extra = nested.call("wayfire/create-headless-output", {"width": 640, "height": 480})["output"]
        name = extra["name"]
        try:
            nested.wait_for(
                lambda: len([item for item in nested.call("window-rules/list-views")
                             if item.get("mapped") and item["app-id"] == APP
                             and item["pid"] == self.desktop_pid]) >= 2,
                "background window on secondary output",
            )
        finally:
            nested.call("wayfire/destroy-headless-output", {"output": name})


if __name__ == "__main__":
    if "PLUME_TEST_BIN" in os.environ:
        nested.ROOT = Path(os.environ["PLUME_TEST_BIN"]).resolve(strict=True)
    unittest.main()
