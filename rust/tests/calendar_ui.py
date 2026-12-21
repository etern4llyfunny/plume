"""Exercise the calendar with the private Wayfire output and Mako session."""

import os
import subprocess
import sys
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests"))
import nested

APP = "plume-calendar"


class Calendar(nested.NestedSession):
    def setUp(self):
        self.enable_input()

    def window(self, app=APP):
        def find():
            return next((view for view in nested.call("window-rules/list-views")
                         if view.get("mapped") and view["app-id"] == app), None)

        return nested.wait_for(find, app)

    def popup(self):
        view = self.window()
        self.assertEqual(view["layer"], "overlay")
        self.assertEqual(Path(f"/proc/{view['pid']}/exe").resolve(),
                         (nested.ROOT / APP).resolve())
        # Coordinates below are relative to the clock at the top of the work area.
        box = view["geometry"]
        self.center = int(box["x"] + box["width"] / 2)
        self.top = int(box["y"])
        time.sleep(0.25)  # Let GTK map the controls and read Mako's initial mode.

    def click(self, x, y):
        point = {"x": self.center + x, "y": self.top + y}
        self.assertEqual(nested.call("stipc/move_cursor", point), {"result": "ok"})
        click = nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"})
        self.assertEqual(click, {"result": "ok"})

    def tool(self, *args):
        return subprocess.check_output(args, cwd=self.home, env=self.env, timeout=4)

    def region(self, x, y, width, height):
        geometry = f"{self.center + x},{self.top + y} {width}x{height}"
        return self.tool("grim", "-t", "ppm", "-g", geometry, "-")

    def test_calendar_shortcut_and_panel(self):
        self.key("LEFTMETA", "N")
        self.popup()
        self.run_tool(APP)
        nested.wait_for(lambda: APP not in nested.views(), "second activation")
        self.click(0, -20)  # Waybar clock
        self.popup()
        self.click(-500, 100)
        nested.wait_for(lambda: APP not in nested.views(), "backdrop dismissal")

    def test_calendar_today(self):
        proc = self.start_child(APP)
        self.popup()

        def grid():
            return self.region(-314, 156, 290, 175)

        today = grid()
        self.click(-182, 115)  # Next month
        nested.wait_for(lambda: grid() != today, "next month")
        self.click(-62, 53)  # Сегодня
        nested.wait_for(lambda: grid() == today, "return to today")
        self.key("ESC")
        self.assertEqual(proc.wait(timeout=4), 0)

    def test_calendar_notifications(self):
        proc = self.start_child(APP)
        self.popup()

        def quiet():
            return b"do-not-disturb" in self.tool("makoctl", "mode").splitlines()

        self.assertFalse(quiet())
        self.click(-98, 379)
        nested.wait_for(quiet, "silent mode")

        def message():
            return self.region(18, 75, 210, 78)

        empty = message()
        self.tool("notify-send", "-a", "Plume", "-t", "0", "Calendar test", "A reminder")
        nested.wait_for(lambda: message() != empty, "live notification")
        active = message()
        self.click(292, 94)  # Dismiss the notification.
        nested.wait_for(lambda: b"Calendar test" in self.tool("makoctl", "history"),
                        "notification history")
        nested.wait_for(lambda: message() != active, "history section")
        self.click(265, 45)  # Restore it.
        nested.wait_for(lambda: b"Calendar test" in self.tool("makoctl", "list"),
                        "restored notification")
        nested.wait_for(lambda: message() == active, "restored card")
        self.click(301, 45)  # Clear all.
        nested.wait_for(lambda: b"Calendar test" not in self.tool("makoctl", "list"),
                        "cleared notifications")
        self.click(-98, 379)
        nested.wait_for(lambda: not quiet(), "normal mode")
        self.key("ESC")
        self.assertEqual(proc.wait(timeout=4), 0)

    def test_calendar_settings(self):
        proc = self.start_child(APP)
        self.popup()
        self.click(-48, 379)
        self.assertEqual(proc.wait(timeout=4), 0)
        settings = self.window("org.ouvert.plume.settings")
        try:
            args = Path(f"/proc/{settings['pid']}/cmdline").read_bytes().split(b"\0")
            self.assertIn(b"--page=notifications", args)
        finally:
            nested.call("window-rules/close-view", {"id": settings["id"]})
            nested.wait_for(lambda: settings["app-id"] not in nested.views(), "settings dismissal")

    def test_calendar_compact_tabs(self):
        output = nested.call("window-rules/list-outputs")[0]["name"]
        self.run_tool("plume-displays", "try", output, "transform", "90", answer="1")
        self.addCleanup(self.run_tool, "plume-displays", "try", output, "transform",
                        "normal", answer="1")
        proc = self.start_child(APP)
        self.popup()

        def content():
            return self.region(-145, 155, 290, 210)

        date = content()
        self.click(64, 45)
        nested.wait_for(lambda: content() != date, "notifications tab")
        self.click(-64, 45)
        nested.wait_for(lambda: content() == date, "calendar tab")
        self.key("ESC")
        self.assertEqual(proc.wait(timeout=4), 0)


if __name__ == "__main__":
    if "PLUME_TEST_BIN" in os.environ:
        nested.ROOT = Path(os.environ["PLUME_TEST_BIN"]).resolve(strict=True)
    unittest.main()
