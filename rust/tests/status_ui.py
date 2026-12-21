"""Exercise plume-audio, plume-net, plume-control, and plume-osd in a private Wayfire session."""

import os
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests"))
import nested


def view(app_id, **state):
    return next((item for item in nested.call("window-rules/list-views")
                 if item.get("mapped") and item["app-id"] == app_id
                 and all(item.get(k) == v for k, v in state.items())), None)


class StatusPopups(nested.NestedSession):
    def setUp(self):
        self.enable_input()
        temp = tempfile.TemporaryDirectory(dir=self.home)
        self.addCleanup(temp.cleanup)
        self.stubs = Path(temp.name)
        self.env = dict(self.env, PATH=f"{self.stubs}:{self.env['PATH']}")
        self.stub("nmcli", 'printf "enabled:enabled\\n"')
        self.stub("bluetoothctl", 'printf "Controller AA:BB:CC:DD:EE:FF\\n\\tPowered: yes\\n"')
        self.stub("makoctl", 'printf "default\\n"')
        self.stub("brightnessctl", 'printf "stub_backlight,backlight,40,40%%,100\\n"')

    def stub(self, name, body):
        path = self.stubs / name
        path.write_text(f"#!/bin/sh\n{body}\n")
        path.chmod(0o700)

    def popup(self, name):
        item = nested.wait_for(lambda: view(name), name)
        self.assertEqual(item["layer"], "overlay")
        self.assertEqual(Path(f"/proc/{item['pid']}/exe").resolve(),
                         (nested.ROOT / name).resolve())
        time.sleep(0.25)
        return item

    def check_toggle_and_dismiss(self, name):
        proc = self.start_child(nested.ROOT / name)
        self.popup(name)
        self.run_tool(name)
        self.assertEqual(proc.wait(timeout=4), 0)
        nested.wait_for(lambda: not view(name), f"{name} toggle close")

        proc = self.start_child(nested.ROOT / name)
        item = self.popup(name)
        box = item["geometry"]
        self.assertEqual(nested.call("stipc/move_cursor", {"x": box["x"] + 20, "y": box["y"] + 20}),
                         {"result": "ok"})
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"}),
                         {"result": "ok"})
        self.assertEqual(proc.wait(timeout=4), 0)
        nested.wait_for(lambda: not view(name), f"{name} backdrop dismissal")

    def test_status_audio_net_and_control(self):
        for name in ("plume-audio", "plume-net", "plume-control"):
            with self.subTest(app=name):
                self.check_toggle_and_dismiss(name)

    def test_status_control_shortcut(self):
        self.key("LEFTMETA", "A")
        self.popup("plume-control")
        self.key("ESC")
        nested.wait_for(lambda: not view("plume-control"), "control escape dismissal")

    def test_status_osd_caps_brightness_and_invalid(self):
        invalid = subprocess.run([nested.ROOT / "plume-osd", "volume", "max"],
                                 env=self.env, capture_output=True, text=True, timeout=4)
        self.assertEqual(invalid.returncode, 2)
        self.assertIn("plume-osd", invalid.stderr)

        proc = self.start_child(nested.ROOT / "plume-osd", "caps", "on")
        item = self.popup("plume-osd")
        self.assertEqual(item["pid"], proc.pid)
        nested.wait_for(lambda: not view("plume-osd"), "caps osd auto-hide", timeout=4)

        self.start_child(nested.ROOT / "plume-osd", "brightness")
        self.popup("plume-osd")
        nested.wait_for(lambda: not view("plume-osd"), "brightness osd auto-hide", timeout=4)


if __name__ == "__main__":
    if "PLUME_TEST_BIN" in os.environ:
        nested.ROOT = Path(os.environ["PLUME_TEST_BIN"]).resolve(strict=True)
    unittest.main()
