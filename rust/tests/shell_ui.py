"""Exercise the launcher and dock together on the private Wayfire output."""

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

DOCK = "plume-dock"
LAUNCHER = "plume-launcher"
MONITOR = "org.ouvert.plume.monitor"
PIN = "plume-monitor.desktop\n"


def view(app, **state):
    return next((item for item in nested.call("window-rules/list-views")
                 if item.get("mapped") and item["app-id"] == app
                 and all(item.get(k) == v for k, v in state.items())), None)


class Shell(nested.NestedSession):
    def setUp(self):
        self.enable_input()
        self.pins = self.home / ".config/plume/pinned"
        self.addCleanup(self.pins.write_text, self.pins.read_text())
        dock = self.window(DOCK)
        self.dock_pid = dock["pid"]
        self.assertEqual(dock["layer"], "top")

    def window(self, app, **state):
        item = nested.wait_for(lambda: view(app, **state), f"{app} {state}")
        if app in (DOCK, LAUNCHER, MONITOR):
            name = "plume-monitor" if app == MONITOR else app
            self.assertEqual(Path(f"/proc/{item['pid']}/exe").resolve(),
                             (nested.ROOT / name).resolve())
        return item

    def click(self, x, y, button="BTN_LEFT"):
        point = {"x": x, "y": y}
        self.assertEqual(nested.call("stipc/move_cursor", point), {"result": "ok"})
        result = nested.call("stipc/feed_button", {"combo": button, "mode": "full"})
        self.assertEqual(result, {"result": "ok"})

    def test_shell_shortcut(self):
        self.key("LEFTMETA", "D")
        popup = self.window(LAUNCHER, layer="overlay")
        self.run_tool(LAUNCHER)
        nested.wait_for(lambda: not view(LAUNCHER), "second activation")
        self.run_tool(LAUNCHER)
        self.window(LAUNCHER, pid=popup["pid"])
        self.key("ESC")
        nested.wait_for(lambda: not view(LAUNCHER), "launcher dismissal")

    def test_shell_search_and_pin(self):
        self.pins.write_text("")
        nested.wait_for(lambda: not view(DOCK), "empty dock")
        # Isolate desktop discovery and activation from the regular launcher.
        # Only our two test entries can be selected with Enter.
        temp = tempfile.TemporaryDirectory(dir=self.home)
        self.addCleanup(temp.cleanup)
        data = Path(temp.name)
        apps = data / "applications"
        apps.mkdir()
        (apps / "aaa.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=AAA\nExec=/usr/bin/true\n")
        address = f"unix:path={data}/bus"
        self.start_child("dbus-daemon", "--session", "--nofork", f"--address={address}")
        nested.wait_for((data / "bus").is_socket, "test launcher bus")
        self.env = dict(self.env, DBUS_SESSION_BUS_ADDRESS=address, GDK_DEBUG="no-portals",
                        XDG_DATA_HOME=str(data), XDG_DATA_DIRS=str(data / "empty"))
        daemon = self.start_child(nested.ROOT / LAUNCHER, "--daemon")
        subprocess.run(["gdbus", "wait", "--session", "org.plume.Launcher"],
                       env=self.env, timeout=4, check=True)
        self.run_tool(LAUNCHER)
        box = self.window(LAUNCHER, pid=daemon.pid)["geometry"]
        for key in "PLUMETEST":
            self.key(key)

        def first_row():
            area = f"{int(box['x']) + 40},{int(box['y']) + 108} 200x26"
            return subprocess.check_output(["grim", "-t", "ppm", "-g", area, "-"],
                                           env=self.env, timeout=3)

        time.sleep(0.3)  # Wait for the opening animation before sampling the empty list.
        empty = first_row()
        (apps / "plume-monitor.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=Zebra\nKeywords=PlumeTest;\n"
            "Icon=utilities-system-monitor\nExec=plume-monitor\n")
        nested.wait_for(lambda: first_row() != empty, "live keyword match")
        self.click(box["x"] + 373, box["y"] + 121)  # First result's star.
        nested.wait_for(lambda: self.pins.read_text() == PIN, "pin written by the launcher")
        self.window(DOCK, pid=self.dock_pid)
        self.key("ESC")
        nested.wait_for(lambda: not view(LAUNCHER), "launcher dismissal")
        self.run_tool(LAUNCHER)
        self.window(LAUNCHER, pid=daemon.pid)
        for key in "PLUMETEST":
            self.key(key)
        self.key("ENTER")
        monitor = self.window(MONITOR)
        nested.call("window-rules/close-view", {"id": monitor["id"]})
        nested.wait_for(lambda: not view(MONITOR), "monitor dismissal")
        self.assertIsNone(view(LAUNCHER))

    def single_pin(self):
        self.pins.write_text(PIN)

        def single_icon():
            dock = view(DOCK, pid=self.dock_pid)
            box = dock and dock["geometry"]
            return box if box and box["width"] == box["height"] else None

        return nested.wait_for(single_icon, "single pinned monitor")

    def test_shell_activate_existing_window(self):
        single = self.single_pin()
        monitor = self.start_child(nested.ROOT / "plume-monitor")
        self.window(MONITOR, pid=monitor.pid, activated=True)
        files = self.start_child(nested.ROOT / "plume-files", str(self.home))
        self.window("org.plume.Files", pid=files.pid, activated=True)
        self.window(MONITOR, pid=monitor.pid, activated=False)

        def two_icons():
            box = view(DOCK, pid=self.dock_pid)["geometry"]
            return box if box["width"] > single["width"] else None

        dock = nested.wait_for(two_icons, "pinned monitor and unpinned file manager")
        self.click(dock["x"] + single["width"] / 2, dock["y"] + dock["height"] / 2)
        self.window(MONITOR, pid=monitor.pid, activated=True)
        self.window("org.plume.Files", pid=files.pid, activated=False)
        for name, proc in (("org.plume.Files", files), (MONITOR, monitor)):
            nested.call("window-rules/close-view", {"id": view(name)["id"]})
            self.assertEqual(proc.wait(timeout=4), 0)

    def test_shell_dock_actions(self):
        box = self.single_pin()
        x, y = box["x"] + box["width"] / 2, box["y"] + box["height"] / 2
        self.click(x, y)
        monitor = self.window(MONITOR, activated=True)
        time.sleep(0.25)  # Let Wayfire report the active toplevel to the dock.
        self.click(x, y)
        self.window(MONITOR, id=monitor["id"], minimized=True)
        time.sleep(0.25)
        self.click(x, y)
        self.window(MONITOR, id=monitor["id"], minimized=False, activated=True)

        def context_action(offset):
            self.click(x, y, "BTN_RIGHT")
            menu = self.window("", pid=self.dock_pid, role="unmanaged")
            rect = menu["geometry"]
            self.click(rect["x"] + rect["width"] / 2, rect["y"] + rect["height"] / 2 + offset)
            nested.wait_for(lambda: not view("", id=menu["id"]), "dock menu dismissal")

        context_action(-20)  # Unpin, keeping the running window in the dock.
        nested.wait_for(lambda: not self.pins.read_text(), "unpin")
        time.sleep(0.25)
        self.window(DOCK, pid=self.dock_pid)
        context_action(60)  # Close the same window.
        nested.wait_for(lambda: not view(MONITOR) and not view(DOCK), "last window closed")
        self.pins.write_text(PIN)
        self.window(DOCK, pid=self.dock_pid)

    def test_shell_panel_edges(self):
        panel = self.home / ".config/plume/panel.ini"
        self.addCleanup(panel.write_text, "position=top\n")
        output = nested.call("window-rules/list-outputs")[0]["geometry"]
        for edge, vertical, far in (("left", True, True), ("bottom", False, False),
                                    ("right", True, False), ("top", False, True)):
            axis, size = ("x", "width") if vertical else ("y", "height")

            def opposite():
                dock = view(DOCK, pid=self.dock_pid)
                if not dock:
                    return False
                box = dock["geometry"]
                return ((box["height"] > box["width"]) == vertical and
                        (box[axis] > output[size] / 2) == far)

            panel.write_text(f"position={edge}\n")
            nested.wait_for(opposite, f"dock opposite {edge} panel")


if __name__ == "__main__":
    if "PLUME_TEST_BIN" in os.environ:
        nested.ROOT = Path(os.environ["PLUME_TEST_BIN"]).resolve(strict=True)
    unittest.main()
