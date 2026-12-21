"""Exercise the picker on the private Wayfire output from tests/nested.py."""

import os
import subprocess
import sys
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests"))
import nested


class ScreenshotPicker(nested.NestedSession):
    def test_picker_shortcut(self):
        self.enable_input()
        self.key("SYSRQ")
        nested.wait_for(lambda: "plume-screenshot-ui" in nested.views(), "Print shortcut")
        self.key("ENTER")
        nested.wait_for(lambda: "plume-screenshot-ui" not in nested.views(), "picker dismissal")
        shot = nested.wait_for(lambda: next(self.home.glob("**/Screenshots/plume-*.png"), None),
                               "screenshot file")

        def copied_image():
            return subprocess.run(["wl-paste", "-n", "--type", "image/png"], env=self.env,
                                  capture_output=True, timeout=3).stdout

        image = nested.wait_for(copied_image, "screenshot in the private clipboard")
        self.assertTrue(image.startswith(b"\x89PNG\r\n\x1a\n"))
        self.assertEqual(shot.read_bytes(), image)

    def stub_screenshot(self):
        self.enable_input()
        helper = self.home / "plume-screenshot"
        helper.write_text('#!/bin/sh\nprintf "%s\\n" "$*" >> "$HOME/actions"\n')
        helper.chmod(0o700)
        self.env = dict(self.env, PATH=f"{self.home}:{self.env['PATH']}")
        self.actions = self.home / "actions"

    def open_picker(self):
        self.actions.write_text("")
        proc = self.start_child(nested.ROOT / "plume-screenshot-ui")
        nested.wait_for(lambda: "plume-screenshot-ui" in nested.views(), "screenshot picker")
        return proc

    def select(self, index):
        for _ in range(index):
            self.key("TAB")
        self.key("ENTER")
        nested.wait_for(lambda: "plume-screenshot-ui" not in nested.views(), "picker dismissal")

    def test_picker_actions(self):
        self.stub_screenshot()
        for index, (mode, delay) in enumerate([
                ("full", 0.18), ("area", 0.18), ("full", 3), ("full", 5), ("open", 0)]):
            with self.subTest(index=index):
                proc = self.open_picker()
                start = time.monotonic()
                self.select(index)
                nested.wait_for(lambda: self.actions.read_text(), mode, timeout=delay + 2)
                self.assertGreaterEqual(time.monotonic() - start, delay)
                self.assertEqual(proc.wait(timeout=3), 0)
                self.assertEqual(self.actions.read_text().splitlines(), [mode])

    def test_picker_cancel(self):
        self.stub_screenshot()
        proc = self.open_picker()
        self.select(2)
        self.run_tool("plume-screenshot-ui")
        nested.wait_for(lambda: "plume-screenshot-ui" in nested.views(), "reopened picker")
        # Keep the window open past the original deadline to catch stale timers.
        time.sleep(3.1)
        self.assertIsNone(proc.poll())
        self.assertEqual(self.actions.read_text(), "")
        self.key("ESC")
        self.assertEqual(proc.wait(timeout=3), 0)
        self.assertEqual(self.actions.read_text(), "")

    def test_picker_backdrop(self):
        self.stub_screenshot()
        proc = self.open_picker()
        # Waybar and the dock reserve different edges after a panel move.
        box = next(view["geometry"] for view in nested.call("window-rules/list-views")
                   if view["mapped"] and view["app-id"] == "plume-screenshot-ui")
        point = {"x": box["x"] + 20, "y": box["y"] + 20}
        self.assertEqual(nested.call("stipc/move_cursor", point), {"result": "ok"})
        click = nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"})
        self.assertEqual(click, {"result": "ok"})
        self.assertEqual(proc.wait(timeout=3), 0)
        self.assertEqual(self.actions.read_text(), "")


if __name__ == "__main__":
    if "PLUME_TEST_BIN" in os.environ:
        nested.ROOT = Path(os.environ["PLUME_TEST_BIN"]).resolve(strict=True)
    unittest.main()
