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
        if app in (APP, "org.plume.Desktop"):
            self.assertEqual(Path(f"/proc/{item['pid']}/exe").resolve(),
                             (nested.ROOT / APP).resolve())
        return item

    def center_pixel(self):
        geometry = f"{int(self.box['x'] + self.box['width'] / 2)},{int(self.box['y'] + self.box['height'] / 2)} 1x1"
        return subprocess.check_output(["grim", "-t", "ppm", "-g", geometry, "-"],
                                       env=self.env, timeout=3)

    def test_desktop_wallpaper_updates_live(self):
        self.assertEqual(nested.call("stipc/move_cursor", {"x": 10, "y": 10}), {"result": "ok"})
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

    def test_desktop_drag_double_click_and_create_file(self):
        ini = self.prefs / "desktop.ini"
        pos_file = self.prefs / "desktop-positions.ini"
        desktop_dir = self.home / "Desktop"
        desktop_dir.mkdir(exist_ok=True)
        self.addCleanup(lambda: ini.exists() and ini.unlink())
        self.addCleanup(lambda: pos_file.exists() and pos_file.unlink())
        self.addCleanup(lambda: (desktop_dir / "note.txt").exists() and (desktop_dir / "note.txt").unlink())
        ini.write_text("[Desktop]\nshow_icons=true\n")
        time.sleep(0.3)

        # Single-click selects the Home icon without launching plume-files.
        home_x = self.box["x"] + 12 + 52
        home_y = self.box["y"] + 52 + 48
        self.assertEqual(nested.call("stipc/move_cursor", {"x": home_x, "y": home_y}), {"result": "ok"})
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"}), {"result": "ok"})
        time.sleep(0.55)
        self.assertIsNone(view("org.plume.Files"))

        # Drag Home icon to column 2, row 1 in steps and verify saved position.
        target_x = self.box["x"] + 12 + 2 * 112 + 52
        target_y = self.box["y"] + 52 + 1 * 104 + 48
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "press"}), {"result": "ok"})
        for step in range(1, 6):
            self.assertEqual(
                nested.call("stipc/move_cursor", {
                    "x": home_x + (target_x - home_x) * step / 5,
                    "y": home_y + (target_y - home_y) * step / 5,
                }),
                {"result": "ok"},
            )
            time.sleep(0.05)
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "release"}), {"result": "ok"})
        nested.wait_for(
            lambda: pos_file.exists() and "builtin:home=2,1" in pos_file.read_text(),
            "saved dragged desktop icon position",
        )

        # Ctrl+Z undoes the icon move back to (0, 0).
        self.key("LEFTCTRL", "Z")
        nested.wait_for(
            lambda: pos_file.exists() and "builtin:home=0,0" in pos_file.read_text(),
            "Ctrl+Z reverted dragged icon position",
        )
        time.sleep(0.15)
        # Re-drag to (2, 1) so the remaining double-click check exercises the moved position.
        self.assertEqual(nested.call("stipc/move_cursor", {"x": home_x, "y": home_y}), {"result": "ok"})
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "press"}), {"result": "ok"})
        for step in range(1, 6):
            self.assertEqual(
                nested.call("stipc/move_cursor", {
                    "x": home_x + (target_x - home_x) * step / 5,
                    "y": home_y + (target_y - home_y) * step / 5,
                }),
                {"result": "ok"},
            )
            time.sleep(0.05)
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "release"}), {"result": "ok"})
        nested.wait_for(
            lambda: pos_file.exists() and "builtin:home=2,1" in pos_file.read_text(),
            "re-saved dragged desktop icon position",
        )

        # Double-click on the moved icon opens plume-files.
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"}), {"result": "ok"})
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"}), {"result": "ok"})
        files_win = self.window("org.plume.Files")
        nested.call("window-rules/close-view", {"id": files_win["id"]})
        nested.wait_for(lambda: not view("org.plume.Files"), "files window closed")

        # Right-click desktop, pick first item ("Новый файл…"), create a file.
        rx = self.box["x"] + 360
        ry = self.box["y"] + 260
        self.assertEqual(nested.call("stipc/move_cursor", {"x": rx, "y": ry}), {"result": "ok"})
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_RIGHT", "mode": "full"}), {"result": "ok"})
        menu = self.window("", pid=self.desktop_pid, role="unmanaged")
        time.sleep(0.15)
        # Background-layer popover uses pointer click (KEYBOARD_MODE_NONE).
        m_box = menu["geometry"]
        self.assertEqual(
            nested.call("stipc/move_cursor", {"x": m_box["x"] + 60, "y": m_box["y"] + 22}),
            {"result": "ok"},
        )
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"}), {"result": "ok"})
        dialog = self.window("org.plume.Desktop", pid=self.desktop_pid, role="toplevel")
        self.addCleanup(lambda: view("org.plume.Desktop", id=dialog["id"]) and nested.call("window-rules/close-view", {"id": dialog["id"]}))
        time.sleep(0.15)
        self.key("LEFTCTRL", "A")
        for key in ("N", "O", "T", "E", "DOT", "T", "X", "T"):
            self.key(key)
        self.key("ENTER")
        nested.wait_for(lambda: (desktop_dir / "note.txt").is_file(), "created file on desktop")
        nested.wait_for(lambda: not view("org.plume.Desktop", id=dialog["id"]), "create dialog closed")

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


class DesktopManagement(nested.NestedSession):
    @classmethod
    def setUpClass(cls):
        import shutil
        import tempfile

        cls.data_home = Path(tempfile.mkdtemp(prefix="plume-data-", dir="/tmp"))
        cls.addClassCleanup(shutil.rmtree, cls.data_home, True)
        orig_popen = nested.subprocess.Popen

        def popen_with_data_home(*args, **kwargs):
            if "env" in kwargs and isinstance(kwargs["env"], dict):
                kwargs["env"] = dict(kwargs["env"], XDG_DATA_HOME=str(cls.data_home))
            return orig_popen(*args, **kwargs)

        nested.subprocess.Popen = popen_with_data_home
        try:
            super().setUpClass()
        finally:
            nested.subprocess.Popen = orig_popen

    def setUp(self):
        self.enable_input()
        desktop = self.window(APP)
        self.desktop_pid = desktop["pid"]
        self.box = desktop["geometry"]
        self.prefs = self.home / ".config/plume"

    def window(self, app=APP, **state):
        item = nested.wait_for(lambda: view(app, **state), f"{app} {state}")
        if app in (APP, "org.plume.Desktop"):
            self.assertEqual(Path(f"/proc/{item['pid']}/exe").resolve(),
                             (nested.ROOT / APP).resolve())
        return item

    def right_click_menu_item(self, x, y, item_y=None, from_bottom=None):
        self.assertEqual(nested.call("stipc/move_cursor", {"x": x, "y": y}), {"result": "ok"})
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_RIGHT", "mode": "full"}), {"result": "ok"})
        menu = self.window("", pid=self.desktop_pid, role="unmanaged")
        time.sleep(0.15)
        mb = menu["geometry"]
        target_y = mb["y"] + mb["height"] - from_bottom if from_bottom is not None else mb["y"] + item_y
        self.assertEqual(
            nested.call("stipc/move_cursor", {"x": mb["x"] + 60, "y": target_y}),
            {"result": "ok"},
        )
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"}), {"result": "ok"})
        nested.wait_for(lambda: not view("", id=menu["id"]), "item menu closed")

    def test_desktop_shortcut_rename_copy_paste_and_delete(self):
        ini = self.prefs / "desktop.ini"
        desktop_dir = self.home / "Desktop"
        desktop_dir.mkdir(exist_ok=True)
        real_dir = self.home / "RealFolder"
        real_dir.mkdir(exist_ok=True)
        shortcut = desktop_dir / "docs.desktop"
        copied = desktop_dir / "docs (1).desktop"
        shortcut.write_text(
            f"[Desktop Entry]\nType=Link\nName=Docs\nURL={real_dir.as_uri()}\nIcon=folder\n"
        )
        self.addCleanup(lambda: ini.exists() and ini.unlink())
        self.addCleanup(lambda: copied.exists() and copied.unlink())
        ini.write_text("[Desktop]\nshow_icons=true\n")
        time.sleep(0.35)

        # Fresh session places builtin:home at (0,0), builtin:trash at (0,1), docs.desktop at (0,2).
        sx = self.box["x"] + 12 + 52
        sy = self.box["y"] + 52 + 2 * 104 + 48

        # Rename shortcut only; target directory must stay untouched.
        self.right_click_menu_item(sx, sy, item_y=73)
        dialog = self.window("org.plume.Desktop", pid=self.desktop_pid, role="toplevel")
        self.addCleanup(lambda: view("org.plume.Desktop", id=dialog["id"]) and nested.call("window-rules/close-view", {"id": dialog["id"]}))
        time.sleep(0.15)
        self.key("LEFTCTRL", "A")
        for key in ("M", "Y", "D", "O", "C", "S"):
            self.key(key)
        self.key("ENTER")
        nested.wait_for(lambda: "Name=mydocs\n" in shortcut.read_text(), "renamed desktop shortcut")
        self.assertTrue(real_dir.is_dir())
        nested.wait_for(lambda: not view("org.plume.Desktop", id=dialog["id"]), "rename dialog closed")
        time.sleep(0.25)

        # Ctrl+Z reverts the shortcut rename back to Docs.
        self.assertEqual(nested.call("stipc/move_cursor", {"x": sx, "y": sy}), {"result": "ok"})
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"}), {"result": "ok"})
        time.sleep(0.15)
        self.key("LEFTCTRL", "Z")
        nested.wait_for(lambda: "Name=Docs\n" in shortcut.read_text(), "Ctrl+Z reverted shortcut rename")
        time.sleep(0.2)

        # Rename again to mydocs before copy/paste checks.
        self.right_click_menu_item(sx, sy, item_y=73)
        dialog = self.window("org.plume.Desktop", pid=self.desktop_pid, role="toplevel")
        self.addCleanup(lambda: view("org.plume.Desktop", id=dialog["id"]) and nested.call("window-rules/close-view", {"id": dialog["id"]}))
        time.sleep(0.15)
        self.key("LEFTCTRL", "A")
        for key in ("M", "Y", "D", "O", "C", "S"):
            self.key(key)
        self.key("ENTER")
        nested.wait_for(lambda: "Name=mydocs\n" in shortcut.read_text(), "re-renamed desktop shortcut")
        nested.wait_for(lambda: not view("org.plume.Desktop", id=dialog["id"]), "rename dialog closed")
        time.sleep(0.25)

        # Copy shortcut and paste onto empty desktop space -> docs (1).desktop.
        self.right_click_menu_item(sx, sy, item_y=112)
        time.sleep(0.15)
        self.right_click_menu_item(self.box["x"] + 420, self.box["y"] + 280, item_y=100)
        nested.wait_for(copied.is_file, "pasted desktop shortcut copy")
        self.assertIn("Name=mydocs\n", copied.read_text())
        time.sleep(0.25)

        # Permanently delete original shortcut via Ctrl+Delete; target directory must remain intact.
        self.assertEqual(nested.call("stipc/move_cursor", {"x": sx, "y": sy}), {"result": "ok"})
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"}), {"result": "ok"})
        time.sleep(0.15)
        self.key("LEFTCTRL", "DELETE")
        del_dialog = self.window("org.plume.Desktop", pid=self.desktop_pid, role="toplevel")
        self.addCleanup(lambda: view("org.plume.Desktop", id=del_dialog["id"]) and nested.call("window-rules/close-view", {"id": del_dialog["id"]}))
        time.sleep(0.15)
        db = del_dialog["geometry"]
        self.assertEqual(
            nested.call("stipc/move_cursor", {"x": db["x"] + db["width"] - 55, "y": db["y"] + db["height"] - 36}),
            {"result": "ok"},
        )
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"}), {"result": "ok"})
        nested.wait_for(lambda: not shortcut.exists(), "deleted desktop shortcut via Ctrl+Delete")
        nested.wait_for(lambda: not view("org.plume.Desktop", id=del_dialog["id"]), "delete dialog closed")
        self.assertTrue(real_dir.is_dir())

        # Marquee-select remaining copied shortcut at (4, 2) -> (460, 260) and verify visible highlight.
        icon_geom = f"{int(self.box['x']) + 460},{int(self.box['y']) + 260} 104x96"
        before_select = subprocess.check_output(["grim", "-t", "ppm", "-g", icon_geom, "-"], env=self.env, timeout=3)
        bx0 = self.box["x"] + 340
        by0 = self.box["y"] + 210
        bx1 = self.box["x"] + 580
        by1 = self.box["y"] + 420
        self.assertEqual(nested.call("stipc/move_cursor", {"x": bx0, "y": by0}), {"result": "ok"})
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "press"}), {"result": "ok"})
        for step in range(1, 6):
            self.assertEqual(
                nested.call("stipc/move_cursor", {
                    "x": bx0 + (bx1 - bx0) * step / 5,
                    "y": by0 + (by1 - by0) * step / 5,
                }),
                {"result": "ok"},
            )
            time.sleep(0.04)
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "release"}), {"result": "ok"})
        self.assertEqual(nested.call("stipc/move_cursor", {"x": self.box["x"] + 800, "y": self.box["y"] + 500}), {"result": "ok"})
        time.sleep(0.15)
        after_select = subprocess.check_output(["grim", "-t", "ppm", "-g", icon_geom, "-"], env=self.env, timeout=3)
        self.assertNotEqual(after_select, before_select, "marquee-selected icon must be visually highlighted")
        self.key("DELETE")
        nested.wait_for(lambda: not copied.exists(), "marquee-selected shortcut trashed via Delete")
        self.assertTrue((self.data_home / "Trash" / "files" / "docs (1).desktop").is_file())
        self.assertTrue(real_dir.is_dir())

        # Ctrl+Z restores the trashed shortcut; a second Ctrl+Z undoes the copy/paste itself.
        self.key("LEFTCTRL", "Z")
        nested.wait_for(copied.is_file, "Ctrl+Z restored trashed shortcut from Trash")
        self.assertFalse((self.data_home / "Trash" / "files" / "docs (1).desktop").exists())
        time.sleep(0.2)
        self.key("LEFTCTRL", "Z")
        nested.wait_for(lambda: not copied.exists(), "Ctrl+Z undid pasted shortcut copy")

    def test_desktop_launcher_send_to_desktop_and_popup_styles(self):
        import tempfile

        desktop_dir = self.home / "Desktop"
        desktop_dir.mkdir(exist_ok=True)
        temp = tempfile.TemporaryDirectory(dir=self.home)
        self.addCleanup(temp.cleanup)
        data = Path(temp.name)
        apps = data / "applications"
        apps.mkdir()
        (apps / "sample.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=SampleApp\nExec=/usr/bin/true\n"
        )
        address = f"unix:path={data}/bus"
        bus = self.start_child("dbus-daemon", "--session", "--nofork", f"--address={address}")
        self.addCleanup(lambda: (bus.poll() is None and (bus.terminate(), bus.wait(timeout=4))))
        nested.wait_for((data / "bus").is_socket, "test launcher bus")
        launcher_env = dict(
            self.env,
            DBUS_SESSION_BUS_ADDRESS=address,
            GDK_DEBUG="no-portals",
            XDG_DATA_HOME=str(data),
            XDG_DATA_DIRS=str(data / "empty"),
        )
        daemon = subprocess.Popen([nested.ROOT / "plume-launcher", "--daemon"], env=launcher_env, cwd=self.home)
        self.addCleanup(lambda: (daemon.poll() is None and (daemon.terminate(), daemon.wait(timeout=4))))
        subprocess.run(["gdbus", "wait", "--session", "org.plume.Launcher"], env=launcher_env, timeout=4, check=True)
        subprocess.run([nested.ROOT / "plume-launcher"], env=launcher_env, timeout=4, check=True)
        launcher = nested.wait_for(lambda: view("plume-launcher", pid=daemon.pid), "launcher window")
        time.sleep(0.3)
        lb = launcher["geometry"]
        # 1. Literally drag the app row out of the launcher onto the desktop area.
        start_x = lb["x"] + 120
        start_y = lb["y"] + 121
        drop_x = self.box["x"] + 720
        drop_y = self.box["y"] + 300
        self.assertEqual(nested.call("stipc/move_cursor", {"x": start_x, "y": start_y}), {"result": "ok"})
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "press"}), {"result": "ok"})
        for step in range(1, 9):
            self.assertEqual(
                nested.call("stipc/move_cursor", {
                    "x": start_x + (drop_x - start_x) * step / 8,
                    "y": start_y + (drop_y - start_y) * step / 8,
                }),
                {"result": "ok"},
            )
            time.sleep(0.05)
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "release"}), {"result": "ok"})
        copied = desktop_dir / "sample.desktop"
        self.addCleanup(lambda: copied.exists() and copied.unlink())
        pos_file = self.prefs / "desktop-positions.ini"
        self.addCleanup(lambda: pos_file.exists() and pos_file.unlink())
        nested.wait_for(copied.is_file, "launcher shortcut dragged onto desktop")
        self.assertTrue(os.access(copied, os.X_OK))
        nested.wait_for(lambda: not view("plume-launcher"), "launcher closed after drop")
        nested.wait_for(
            lambda: pos_file.exists() and copied.as_uri() in pos_file.read_text(),
            "dropped shortcut position saved on desktop",
        )

        # 2. Reopen launcher and verify the compact right-click menu button also works.
        subprocess.run([nested.ROOT / "plume-launcher"], env=launcher_env, timeout=4, check=True)
        launcher = nested.wait_for(lambda: view("plume-launcher", pid=daemon.pid), "reopened launcher")
        time.sleep(0.3)
        lb = launcher["geometry"]
        self.assertEqual(nested.call("stipc/move_cursor", {"x": lb["x"] + 120, "y": lb["y"] + 121}), {"result": "ok"})
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_RIGHT", "mode": "full"}), {"result": "ok"})
        pop = nested.wait_for(lambda: view("", pid=daemon.pid, role="unmanaged"), "launcher context menu")
        time.sleep(0.15)
        pb = pop["geometry"]
        self.assertLess(pb["width"], 220)
        self.assertEqual(
            nested.call("stipc/move_cursor", {"x": pb["x"] + pb["width"] / 2, "y": pb["y"] + pb["height"] / 2}),
            {"result": "ok"},
        )
        self.assertEqual(nested.call("stipc/feed_button", {"combo": "BTN_LEFT", "mode": "full"}), {"result": "ok"})
        copied2 = desktop_dir / "sample-1.desktop"
        self.addCleanup(lambda: copied2.exists() and copied2.unlink())
        nested.wait_for(copied2.is_file, "launcher shortcut copied via compact context menu")
        self.assertTrue(os.access(copied2, os.X_OK))
        self.key("ESC")
        nested.wait_for(lambda: not view("plume-launcher"), "launcher closed")

        # Verify all 5 styled popups open cleanly with custom panel.ini under G_DEBUG=fatal-warnings.
        panel_ini = self.prefs / "panel.ini"
        self.addCleanup(lambda: panel_ini.exists() and panel_ini.unlink())
        panel_ini.write_text(
            "position=top\nscale=100\nopacity=80\ndock_opacity=70\n"
            "launcher_scale=115\nlauncher_opacity=75\n"
            "popup_scale=110\npopup_opacity=65\naudio_scale=90\npower_opacity=55\n"
        )
        subprocess.run([nested.ROOT / "plume-launcher"], env=launcher_env, timeout=4, check=True)
        nested.wait_for(lambda: view("plume-launcher", pid=daemon.pid), "styled launcher")
        time.sleep(0.15)
        self.key("ESC")
        nested.wait_for(lambda: not view("plume-launcher"), "styled launcher closed")
        for app_name in ("plume-net", "plume-audio", "plume-control", "plume-power"):
            proc = self.start_child(nested.ROOT / app_name)
            nested.wait_for(lambda n=app_name: view(n), f"styled {app_name}")
            time.sleep(0.15)
            self.key("ESC")
            nested.wait_for(lambda n=app_name: not view(n), f"styled {app_name} closed")
            if proc.poll() is None:
                proc.wait(timeout=4)


if __name__ == "__main__":
    if "PLUME_TEST_BIN" in os.environ:
        nested.ROOT = Path(os.environ["PLUME_TEST_BIN"]).resolve(strict=True)
    unittest.main()
