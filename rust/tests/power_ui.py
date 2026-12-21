"""Exercise the power menu on a private output with stubbed session commands."""

import os
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests"))
import nested

APP = "plume-power"


class PowerMenu(nested.NestedSession):
    def setUp(self):
        self.enable_input()
        temp = tempfile.TemporaryDirectory(dir=self.home)
        self.addCleanup(temp.cleanup)
        directory = Path(temp.name)

        # Never activate the real daemon that the nested supervisor starts.
        address = f"unix:path={directory}/bus"
        self.start_child("dbus-daemon", "--session", "--nofork", f"--address={address}")
        nested.wait_for((directory / "bus").is_socket, "private power menu bus")
        self.env = dict(self.env, DBUS_SESSION_BUS_ADDRESS=address, PATH=str(directory),
                        GDK_DEBUG="no-portals")
        self.actions = directory / "actions"
        self.actions.touch()
        for name in ("plume-lock", "plume-services", "systemctl", "notify-send"):
            helper = directory / name
            helper.write_text(
                '#!/bin/sh\n'
                'printf "%s%s\\n" "${0##*/}" "${*:+ $*}" >> "$PATH/actions"\n'
                'if [ -n "$STUB_DELAY" ]; then /usr/bin/sleep "$STUB_DELAY"; fi\n'
                'if [ "${0##*/}" = "$STUB_FAIL" ]; then exit 1; fi\n'
            )
            helper.chmod(0o700)

    def popup(self, proc):
        def find():
            self.assertIsNone(proc.poll(), "power menu exited before mapping its window")
            return next((view for view in nested.call("window-rules/list-views")
                         if view.get("mapped") and view["app-id"] == APP), None)

        view = nested.wait_for(find, APP)
        self.assertEqual(view["pid"], proc.pid)
        self.assertEqual(view["layer"], "overlay")
        return view["geometry"]

    def arm(self):
        self.key("ENTER")
        time.sleep(0.4)  # GTK activates a keyboard-pressed button after its animation.
        self.assertIn(APP, nested.views())
        self.assertEqual(self.actions.read_text(), "")

    def test_power_actions(self):
        self.env["PLUME_NESTED"] = "0"
        for index, command in enumerate(("plume-lock", "systemctl suspend", "plume-services logout",
                                         "systemctl reboot", "systemctl poweroff")):
            with self.subTest(command=command):
                self.actions.write_text("")
                proc = self.start_child(nested.ROOT / APP)
                self.popup(proc)
                for _ in range(index):
                    self.key("TAB")
                if index >= 2:
                    self.arm()
                self.key("ENTER")
                self.assertEqual(proc.wait(timeout=4), 0)
                self.assertEqual(self.actions.read_text().splitlines(), [command])

    def test_power_nested(self):
        proc = self.start_child(nested.ROOT / APP)
        self.popup(proc)
        # Only lock and logout are available in a nested session.
        for _ in range(3):
            self.key("TAB")
        self.arm()
        self.key("ESC")
        self.arm()
        self.key("ENTER")
        self.assertEqual(proc.wait(timeout=4), 0)
        self.assertEqual(self.actions.read_text().splitlines(), ["plume-services logout"])

    def test_power_timeout(self):
        proc = self.start_child(nested.ROOT / APP)
        self.popup(proc)
        self.key("TAB")
        self.arm()
        time.sleep(7)  # GLib can coalesce the six-second timer with other timers.
        self.arm()
        self.key("ESC")
        self.key("ESC")
        self.assertEqual(proc.wait(timeout=4), 0)
        self.assertEqual(self.actions.read_text(), "")

    def test_power_switch_confirmation(self):
        self.env["PLUME_NESTED"] = "0"
        proc = self.start_child(nested.ROOT / APP)
        self.popup(proc)
        self.key("TAB")
        self.key("TAB")
        self.arm()  # Logout
        self.key("TAB")
        self.arm()  # Reboot must require a separate confirmation.
        self.key("ESC")
        self.key("ESC")
        self.assertEqual(proc.wait(timeout=4), 0)
        self.assertEqual(self.actions.read_text(), "")

    def test_power_daemon(self):
        daemon = self.start_child(nested.ROOT / APP, "--daemon")
        subprocess.run([shutil.which("gdbus"), "wait", "--session", "org.plume.Power"],
                       env=self.env, timeout=4, check=True)
        self.assertNotIn(APP, nested.views())
        self.run_tool(APP)
        self.popup(daemon)
        self.run_tool(APP)
        nested.wait_for(lambda: APP not in nested.views(), "second activation")
        self.run_tool(APP)
        box = self.popup(daemon)
        point = {"x": box["x"] + 20, "y": box["y"] + 20}
        self.assertEqual(nested.call("stipc/move_cursor", point), {"result": "ok"})
        click = nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"})
        self.assertEqual(click, {"result": "ok"})
        nested.wait_for(lambda: APP not in nested.views(), "backdrop dismissal")
        self.assertIsNone(daemon.poll())
        self.assertEqual(self.actions.read_text(), "")

    def test_power_pending(self):
        self.env["STUB_DELAY"] = "1"
        proc = self.start_child(nested.ROOT / APP)
        self.popup(proc)
        self.key("ENTER")
        nested.wait_for(self.actions.read_text, "pending lock command")
        nested.wait_for(lambda: APP not in nested.views(), "hidden menu")
        self.assertIsNone(proc.poll())
        self.run_tool(APP)
        self.assertNotIn(APP, nested.views())
        self.assertEqual(proc.wait(timeout=4), 0)
        self.assertEqual(self.actions.read_text().splitlines(), ["plume-lock"])

    def test_power_failed_command(self):
        self.env["STUB_FAIL"] = "plume-lock"
        proc = self.start_child(nested.ROOT / APP)
        self.popup(proc)
        self.key("ENTER")
        self.assertEqual(proc.wait(timeout=4), 0)
        nested.wait_for(lambda: "notify-send" in self.actions.read_text(), "error notification")
        self.assertEqual(self.actions.read_text().splitlines(), [
            "plume-lock", "notify-send Не удалось выполнить действие «Заблокировать»"])


if __name__ == "__main__":
    if "PLUME_TEST_BIN" in os.environ:
        nested.ROOT = Path(os.environ["PLUME_TEST_BIN"]).resolve(strict=True)
    unittest.main()
