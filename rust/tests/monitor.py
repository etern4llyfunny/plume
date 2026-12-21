"""Check the monitor in a private Wayfire session, never on the host display."""

import os
import subprocess
import sys
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests"))
import nested

APP_ID = "org.ouvert.plume.monitor"


class Monitor(nested.NestedSession):
    def window(self):
        def find():
            return next((view for view in nested.call("window-rules/list-views")
                         if view.get("mapped") and view["app-id"] == APP_ID), None)

        view = nested.wait_for(find, "monitor window")
        self.box = view["geometry"]
        self.assertEqual(view["title"], "Системный монитор — Plume")
        self.assertEqual(Path(f"/proc/{view['pid']}/exe").resolve(),
                         (nested.ROOT / "plume-monitor").resolve())
        return view["id"]

    def click(self, x, y):
        point = {"x": self.box["x"] + x, "y": self.box["y"] + y}
        self.assertEqual(nested.call("stipc/move_cursor", point), {"result": "ok"})
        click = nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"})
        self.assertEqual(click, {"result": "ok"})

    def region(self, x, y, width, height):
        geometry = f"{int(self.box['x']) + x},{int(self.box['y']) + y} {width}x{height}"
        return subprocess.check_output(["grim", "-t", "ppm", "-g", geometry, "-"],
                                       env=self.env, timeout=3)

    def test_monitor_shortcut_and_memory(self):
        self.enable_input()
        self.key("LEFTCTRL", "LEFTSHIFT", "ESC")
        view = self.window()
        try:
            def header():
                return self.region(540, 305, 250, 30)

            time.sleep(0.3)  # Wait for Wayfire's opening animation.
            by_cpu = header()
            self.run_tool("plume-monitor", "--memory")
            nested.wait_for(lambda: header() != by_cpu, "memory sort indicator")
            self.assertEqual(self.window(), view)
            self.run_tool("plume-monitor", "--memory")
            self.assertEqual(self.window(), view)
        finally:
            nested.call("window-rules/close-view", {"id": view})
            nested.wait_for(lambda: APP_ID not in nested.views(), "monitor dismissal")

    def test_monitor_pause(self):
        self.enable_input()
        proc = self.start_child("plume-monitor")
        view = self.window()

        def graph():
            return self.region(40, 125, 740, 76)

        first = graph()
        nested.wait_for(lambda: graph() != first, "live graph")
        self.click(24, 22)
        time.sleep(0.2)
        paused = graph()
        time.sleep(1.8)
        self.assertTrue(graph() == paused, "graph changed during pause")
        self.click(24, 22)
        nested.wait_for(lambda: graph() != paused, "resumed graph")
        nested.call("window-rules/close-view", {"id": view})
        self.assertEqual(proc.wait(timeout=4), 0)

    def test_monitor_selection_and_cancel(self):
        self.enable_input()
        helper = self.home / "plumecheck"
        helper.symlink_to("/usr/bin/sleep")
        child = self.start_child(helper, "45")
        proc = self.start_child("plume-monitor")
        view = self.window()
        for key in helper.name.upper():
            self.key(key)
        time.sleep(0.3)
        self.click(100, 351)
        # Let a full update reorder/replace the rows before opening the dialog.
        time.sleep(1.7)
        self.click(740, 274)
        nested.wait_for(lambda: "plume-monitor" in nested.views(), "confirmation")

        # The held pidfd must refer to the child we created, even after a refresh.
        def selected_child():
            for fd in Path(f"/proc/{proc.pid}/fdinfo").iterdir():
                try:
                    if f"Pid:\t{child.pid}" in fd.read_text().splitlines():
                        return True
                except FileNotFoundError:
                    continue
            return False

        self.assertTrue(selected_child())
        self.key("ESC")
        nested.wait_for(lambda: "plume-monitor" not in nested.views(), "cancellation")
        nested.wait_for(lambda: not selected_child(), "closed pidfd")
        self.assertIsNone(child.poll())
        nested.call("window-rules/close-view", {"id": view})
        self.assertEqual(proc.wait(timeout=4), 0)


if __name__ == "__main__":
    if "PLUME_TEST_BIN" in os.environ:
        nested.ROOT = Path(os.environ["PLUME_TEST_BIN"]).resolve(strict=True)
    unittest.main()
