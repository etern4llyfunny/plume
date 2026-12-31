"""Exercise the actual session helpers with no host bus, devices or home directory."""

import configparser
import contextlib
import io
import json
import os
import runpy
import socket
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import plume_runtime

ROOT = Path(__file__).resolve().parents[1]


class Sandbox(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="plume-test-")
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name)
        self.config = self.home / "config"
        self.prefs = self.config / "plume"
        self.prefs.mkdir(parents=True)
        self.runtime = self.home / "runtime"
        self.runtime.mkdir()
        self.bin = self.home / "bin"
        self.bin.mkdir()
        self.env = dict(HOME=str(self.home), XDG_CONFIG_HOME=str(self.config),
                        XDG_CONFIG_DIRS=f"{self.home}/vendor:{self.home}/system",
                        PLUME_RUNTIME=str(self.runtime), PLUME_ROOT=str(ROOT),
                        XDG_CURRENT_DESKTOP="Plume:wayfire:wlroots", LANG="C.UTF-8",
                        GSETTINGS_BACKEND="memory", GIO_USE_VFS="local",
                        PYTHONDONTWRITEBYTECODE="1", PATH=f"{self.bin}:/usr/bin")

    def invoke(self, executable, *args, expected=0):
        process = subprocess.run([ROOT / executable, *args], env=self.env, cwd=self.home,
                                 capture_output=True, text=True, timeout=10)
        self.assertEqual(process.returncode, expected, process.stderr)
        return process.stdout

    def command(self, name, script):
        path = self.bin / name
        path.write_text("#!/bin/sh\nset -eu\n" + script + "\n")
        path.chmod(0o700)


class SessionTests(Sandbox):
    def setUp(self):
        super().setUp()
        self.services = runpy.run_path(str(ROOT / "plume-services"))

    def test_automatic_locking(self):
        idle = self.services["idle_command"]
        privacy = self.prefs / "privacy.ini"
        lock = ["swayidle", "-w", "lock", "plume-lock"]
        suspend = ["before-sleep", "plume-lock"]
        with patch.dict(os.environ, self.env, clear=True), patch.object(plume_runtime, "CONFIG", self.prefs):
            self.assertEqual(idle(), lock + suspend)
            privacy.write_text("auto_lock=false\nlock_on_suspend=false\n")
            self.assertEqual(idle(), lock)
            privacy.write_text("auto_lock=true\nlock_on_suspend=false\nlock_delay=900\n")
            self.assertEqual(idle(), lock + ["timeout", "900", "plume-lock"])
            for delay, expected in (("abc", "300"), ("0", "30"), ("999999", "86400")):
                privacy.write_text(f"auto_lock=true\nlock_delay={delay}\n")
                self.assertEqual(idle(), lock + suspend + ["timeout", expected, "plume-lock"])
            os.environ["PLUME_NESTED"] = "1"
            self.assertIsNone(idle())

    def test_lock_wallpaper_fallback(self):
        self.command("swaylock", 'echo "$@" >> "$HOME/calls"\n'
                     'for arg in "$@"; do if [ "$arg" = "-i" ]; then exit 1; fi; done')
        (self.prefs / "theme.ini").write_text("accent=#zz9999\n")
        self.invoke("plume-lock")
        image, solid = (self.home / "calls").read_text().splitlines()
        self.assertIn(" -i ", image)
        self.assertNotIn(" -i ", solid)
        self.assertIn("--ring-color 2f7fe6", solid)

    def test_malformed_control_message_does_not_stop_session(self):
        session = self.services["Session"]()
        self.addCleanup(session.selector.close)
        connection = Mock()
        for env in (None, [], {"WAYLAND_DISPLAY": 1}, {"WAYLAND_DISPLAY": "bad\0path"},
                    {"WAYLAND_DISPLAY": "bad\ud800"}, {"WAYLAND_DISPLAY": "test", "DISPLAY": {}}):
            connection.recv.return_value = json.dumps({"action": "ready", "environment": env}).encode()
            session.command(connection)
            self.assertFalse(session.started)
        for wire in (b"{", b"[" * 2000, b"null", b"{}"):
            connection.recv.return_value = wire
            session.command(connection)
        self.assertFalse(session.stopping)
        connection.recv.return_value = b'{"action":"logout"}'
        session.command(connection)
        self.assertTrue(session.stopping)

    def test_incomplete_session_fails_before_starting_services(self):
        session = self.bin / "plume-session"
        session.write_bytes((ROOT / "plume-session").read_bytes())
        session.chmod(0o700)
        self.command("plume-services", 'touch "$HOME/started"')
        result = subprocess.run([session], env=self.env, capture_output=True, text=True, timeout=3)
        self.assertEqual(result.returncode, 1)
        self.assertIn("plume-apply-theme", result.stderr)
        self.assertFalse((self.home / "started").exists())


class AutostartTests(Sandbox):
    def entry(self, base, filename, extra="", command="/usr/bin/true"):
        path = self.home / base / "autostart" / f"{filename}.desktop"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(f"[Desktop Entry]\nType=Application\nName={filename}\nExec={command}\n{extra}\n")
        return str(path)

    def test_precedence_and_visibility(self):
        self.entry("system", "hidden")
        self.entry("config", "hidden", "Hidden=true")
        self.entry("system", "broken")
        self.entry("config", "broken", command="/no/such/program")
        self.entry("system", "disabled", "X-GNOME-Autostart-enabled=false")
        self.entry("system", "desktop", "OnlyShowIn=GNOME;KDE;")
        self.entry("system", "no-plume", "NotShowIn=Plume;")
        self.entry("system", "missing", "TryExec=/no/such/program")
        self.entry("system", "override")
        self.entry("system", "preferred")
        expected = {self.entry("config", "override", "OnlyShowIn=Plume;"),
                    self.entry("vendor", "preferred", "OnlyShowIn=wayfire;"),
                    self.entry("system", "background", "NoDisplay=true")}
        actual = self.invoke("plume-autostart", "--dry-run").splitlines()
        self.assertCountEqual(actual, expected)

    def test_nested_skips_autostart(self):
        self.command("marker", 'touch "$HOME/started"')
        self.entry("config", "sample", command=str(self.bin / "marker"))
        self.env["PLUME_NESTED"] = "1"
        self.assertTrue(self.invoke("plume-autostart", "--dry-run").strip())
        self.invoke("plume-autostart")
        self.assertFalse((self.home / "started").exists())


class ConfigTests(Sandbox):
    def setUp(self):
        super().setUp()
        self.wf = self.runtime / "wayfire/wayfire.ini"
        panel = self.runtime / "waybar/config.jsonc"
        panel.parent.mkdir()
        panel.write_bytes((ROOT / "config/waybar/config.jsonc").read_bytes())
        self.panel = panel
        self.command("gsettings", 'printf "%s\\n" "$*" >> "$HOME/settings"')

    def read_config(self):
        config = configparser.ConfigParser(interpolation=None)
        config.read(self.wf)
        return config

    def test_input_validation_and_restore(self):
        (self.prefs / "keyboard.env").write_text(
            'XKB_DEFAULT_LAYOUT="us,ru,de"\nXKB_DEFAULT_OPTIONS=grp:win_space_toggle\n')
        (self.prefs / "mouse.ini").write_text(
            "[Input]\nmouse_cursor_speed=nan\ntouchpad_scroll_speed=14\n"
            "mouse_scroll_speed=0.75\ntap_to_click=bad|s\nnatural_scroll=true\n")
        access = self.prefs / "accessibility.ini"
        access.write_text("[Accessibility]\nreduce_motion=true\ncursor_size=240\n")
        self.invoke("plume-apply-theme", "--no-reload")
        cfg = self.read_config()
        self.assertEqual(cfg["input"]["xkb_layout"], "us,ru,de")
        self.assertEqual(cfg["input"]["cursor_size"], "24")
        self.assertEqual(cfg["input"]["mouse_cursor_speed"], "0.0")
        self.assertEqual(cfg["input"]["touchpad_scroll_speed"], "3.0")
        self.assertEqual(cfg["input"]["mouse_scroll_speed"], "0.75")
        self.assertEqual(cfg["input"]["tap_to_click"], "true")
        for section in ("animate", "scale", "grid", "expo", "vswitch"):
            self.assertEqual(cfg[section]["duration"], "0ms linear")
        access.write_text("[Accessibility]\nreduce_motion=false\ncursor_size=36\n")
        self.invoke("plume-apply-theme", "--input")
        updated = self.read_config()
        self.assertEqual(updated["animate"]["zoom_duration"], "180ms circle")
        self.assertEqual(updated["animate"]["minimize_animation"], "zoom")
        self.assertEqual(updated["input"]["cursor_size"], "36")
        self.assertEqual(updated["plumedecor"]["font_color"], cfg["plumedecor"]["font_color"])
        modified = self.wf.stat().st_mtime_ns
        self.invoke("plume-apply-theme", "--no-reload")
        self.assertEqual(self.wf.stat().st_mtime_ns, modified)

    def test_theme_panel_and_repeated_apply(self):
        for position, input_scale, scale in (("right", 200, 150), ("bottom", 0, 75),
                                             ("left", 100, 100), ("top", 110, 110)):
            (self.prefs / "panel.ini").write_text(f"position={position}\nscale={input_scale}\n")
            (self.prefs / "theme.ini").write_text("mode=light\naccent=#ab18f0\n")
            self.invoke("plume-apply-theme", "--no-reload")
            data = json.loads(self.panel.read_text())
            vertical = position in ("left", "right")
            self.assertEqual(data["position"], position)
            self.assertEqual(data["width" if vertical else "height"],
                             round((48 if vertical else 40) * scale / 100))
            self.assertEqual((data["modules-left"] + data["modules-right"]).count("tray"), 1)
            self.assertEqual("tray" in data["modules-left"], vertical)
            self.assertEqual(data["modules-right"].count("memory"), 1)
            self.assertEqual("\n" in data["memory"]["format"], vertical)
            self.assertIn("{percentage}", data["memory"]["format"])
            self.assertIn("{used:", data["memory"]["tooltip-format"])
            self.assertIn("{total:", data["memory"]["tooltip-format"])
            self.assertEqual(data["memory"]["on-click"], "plume-monitor --memory")
            self.assertIn("#ab18f0", (self.runtime / "waybar/style.css").read_text())
            self.assertIn("prefer-light", (self.home / "settings").read_text())
            self.assertTrue(Path(data["image#plume"]["path"]).exists())
        (self.prefs / "theme.ini").write_text("mode=bad\naccent=not-a-colour\n")
        self.invoke("plume-apply-theme", "--no-reload")
        self.assertIn("#2f7fe6", (self.runtime / "waybar/style.css").read_text())
        self.assertIn("prefer-dark", (self.home / "settings").read_text())

    def test_memory_toggle_and_compact_panel(self):
        path = self.prefs / "panel.ini"
        for enabled in (False, True, True, False):
            path.write_text(f"show_memory={str(enabled).lower()}\n")
            self.invoke("plume-apply-theme", "--no-reload")
            data = json.loads(self.panel.read_text())
            self.assertEqual(data["modules-right"].count("memory"), int(enabled))
            self.assertEqual(data["modules-right"][0], "tray")
        path.write_text("position=bottom\n")
        with patch.dict("os.environ", {**self.env, "WAYFIRE_SOCKET": "test"}, clear=True), \
                patch.object(plume_runtime, "ROOT", ROOT), patch.object(plume_runtime, "CONFIG", self.prefs), \
                patch.object(plume_runtime, "call", return_value=[{"geometry": {"width": 640}}]), \
                patch.object(sys, "argv", ["plume-apply-theme", "--panel", "--no-reload"]):
            runpy.run_path(str(ROOT / "plume-apply-theme"), run_name="__main__")
        data = json.loads(self.panel.read_text())
        self.assertIn("memory", data["modules-right"])
        self.assertIn("{percentage}", data["memory"]["format"])
        self.assertNotIn("ОЗУ", data["memory"]["format"])
        self.invoke("plume-apply-theme", "--no-reload")
        self.assertIn("ОЗУ", json.loads(self.panel.read_text())["memory"]["format"])

    def test_interface_font_and_large_text(self):
        self.command("fc-list", 'printf "%s\\n" "Noto Sans" "Adwaita Sans"')
        self.command("swaylock", 'printf "%s\\n" "$@"')
        (self.prefs / "typography.ini").write_text("family=Noto Sans\n")
        access = self.prefs / "accessibility.ini"
        access.write_text("[Accessibility]\nlarge_text=true\ncursor_size=36\n")
        (self.prefs / "panel.ini").write_text("scale=150\n")
        self.invoke("plume-apply-theme", "--typography")
        cfg = self.read_config()
        self.assertEqual(cfg["plumedecor"]["font"], "Noto Sans")
        self.assertEqual(cfg["plumedecor"]["font_size"], "18")
        self.assertEqual(cfg["scale"]["title_font_size"], "18")
        self.assertEqual(cfg["input"]["cursor_size"], "36")
        bar = self.runtime / "waybar/style.css"
        self.assertIn('font-family: "Noto Sans",', bar.read_text())
        self.assertIn("font-size: 27px;", bar.read_text())
        mako = self.runtime / "mako/config"
        self.assertIn("font=Noto Sans 13\n", mako.read_text())
        for version in ("gtk-3.0", "gtk-4.0"):
            css = (self.runtime / "share/themes/Plume" / version / "gtk.css").read_text()
            self.assertIn('font-family: "Noto Sans", sans-serif;', css)
            self.assertNotRegex(css, r"\*\s*\{[^}]*font-family:")
        self.assertIn("--font\nNoto Sans\n", self.invoke("plume-lock"))
        modified = bar.stat().st_mtime_ns
        self.invoke("plume-apply-theme", "--typography")
        self.assertEqual(bar.stat().st_mtime_ns, modified)
        access.write_text("[Accessibility]\nlarge_text=false\n")
        self.invoke("plume-apply-theme", "--typography")
        self.assertIn("font-size: 21px;", bar.read_text())
        self.assertIn("font=Noto Sans 10.5\n", mako.read_text())
        self.assertEqual(self.read_config()["plumedecor"]["font_size"], "14")

    def test_font_fallback_and_untrusted_family(self):
        self.command("fc-list", 'printf "%s\\n" "Noto Sans" "Unlisted"')
        for family in ("Inter", "Unlisted", 'X"; } window { color: red; /*'):
            with self.subTest(family=family):
                (self.prefs / "typography.ini").write_text(f"family={family}\n")
                self.invoke("plume-apply-theme", "--no-reload")
                self.assertEqual(self.read_config()["plumedecor"]["font"], "Noto Sans")
                css = (self.runtime / "waybar/style.css").read_text()
                self.assertIn('font-family: "Noto Sans",', css)
                self.assertNotIn(family, css)
        self.command("fc-list", "exit 0")
        self.invoke("plume-apply-theme", "--no-reload")
        self.assertEqual(self.read_config()["plumedecor"]["font"], "Sans")

    def test_appearance_preserves_unrelated_wayfire_options(self):
        self.env["PLUME_DECORATOR"] = "gtkdecor"
        self.invoke("plume-apply-theme", "--no-reload")
        with self.wf.open("a") as config:
            config.write("[example]\nfont = Mono\nfont_size = 11\nactive_color = #ffff00ff\n")
        (self.prefs / "theme.ini").write_text("mode=light\naccent=#ffffff\n")
        self.invoke("plume-apply-theme", "--no-reload")
        cfg = self.read_config()
        self.assertEqual(cfg["example"]["font"], "Mono")
        self.assertEqual(cfg["example"]["font_size"], "11")
        self.assertEqual(cfg["example"]["active_color"], "#ffff00ff")
        self.assertRegex(cfg["gtkdecor"]["active_color"], r"^#[0-9a-f]{8}$")
        gtk = self.runtime / "share/themes/Plume/gtk-4.0/gtk.css"
        self.assertIn("@define-color accent_fg_color #000000;", gtk.read_text())
        (self.prefs / "theme.ini").write_text("mode=dark\naccent=#000000\n")
        self.invoke("plume-apply-theme", "--no-reload")
        self.assertIn("@define-color accent_fg_color #ffffff;", gtk.read_text())

    def test_repeated_apply_does_not_restart_desktop_components(self):
        self.command("makoctl", 'echo "$*" >> "$HOME/reloads"')
        self.invoke("plume-apply-theme", "--no-reload")
        with socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as listener:
            listener.bind(str(self.runtime / "control"))
            listener.setblocking(False)
            self.invoke("plume-apply-theme")
            with self.assertRaises(BlockingIOError):
                listener.recv(1024)
            (self.prefs / "panel.ini").write_text("position=bottom\n")
            self.invoke("plume-apply-theme")
            self.assertEqual(json.loads(listener.recv(1024))["action"], "panel")
            self.assertFalse((self.home / "reloads").exists())
            (self.prefs / "theme.ini").write_text("mode=light\n")
            self.invoke("plume-apply-theme")
            self.assertEqual(json.loads(listener.recv(1024))["action"], "theme")
            self.assertEqual((self.home / "reloads").read_text(), "reload\n")

    def test_empty_pin_file_is_preserved(self):
        path = self.prefs / "pinned"
        self.invoke("plume-pinned", "init")
        self.assertIn("plume-files.desktop", path.read_text().splitlines())
        path.write_text("")
        self.invoke("plume-pinned", "init")
        self.assertEqual(path.read_text(), "")


class ScreenshotTests(Sandbox):
    def setUp(self):
        super().setUp()
        self.pictures = self.home / "My Pictures"
        self.pictures.mkdir()
        self.output = self.pictures / "Screenshots"
        self.command("xdg-user-dir", 'echo "$HOME/My Pictures"')
        self.command("slurp", 'if [ -f "$HOME/cancel" ]; then exit 1; fi\necho "4,3 20x40"')
        self.command("grim", 'printf "%s\\n" "$@" > "$HOME/args"\n'
                     'if [ -f "$HOME/fail" ]; then exit 1; fi\n'
                     'for path in "$@"; do :; done\ncat "$HOME/image" > "$path"')
        self.command("wl-copy", '[ "$1" = --type ] && [ "$2" = image/png ] || exit 1\n'
                     'cat > "$HOME/clip"\n[ ! -f "$HOME/no-copy" ]')
        self.command("notify-send", 'printf "%s\\n" "$*" > "$HOME/notice"')
        self.image = b"\x89PNG\r\n\x1a\n\0\xff\n\0\n"
        (self.home / "image").write_bytes(self.image)

    def test_png_bytes_and_distinct_paths(self):
        self.invoke("plume-screenshot", "full")
        self.invoke("plume-screenshot", "area")
        self.assertEqual((self.home / "args").read_text().splitlines()[:2], ["-g", "4,3 20x40"])
        self.assertEqual((self.home / "clip").read_bytes(), self.image)
        self.assertEqual([p.read_bytes() for p in self.output.iterdir()], [self.image] * 2)

    def test_cancel_capture_failure_and_copy_failure(self):
        (self.home / "cancel").touch()
        self.invoke("plume-screenshot", "area")
        self.assertFalse((self.home / "args").exists())
        (self.home / "fail").touch()
        self.invoke("plume-screenshot", "full", expected=1)
        self.assertFalse(list(self.output.iterdir()))
        (self.home / "fail").unlink()
        (self.home / "no-copy").touch()
        self.invoke("plume-screenshot", "full", expected=1)
        self.assertEqual(len(list(self.output.iterdir())), 1)
        self.assertIn("не скопирован", (self.home / "notice").read_text())


class IpcTests(unittest.TestCase):
    def test_busy_wayfire_socket_retries_only_before_sending(self):
        with patch.dict(os.environ, WAYFIRE_SOCKET="test"), \
                patch.object(socket, "socket") as create, patch("time.sleep") as pause:
            stream = create.return_value
            stream.__enter__.return_value = stream
            stream.connect.side_effect = [BlockingIOError(), BlockingIOError(), None]
            stream.sendall.side_effect = BlockingIOError()
            with self.assertRaises(BlockingIOError):
                plume_runtime.call("test")
            self.assertEqual(stream.connect.call_count, 3)
            self.assertEqual(stream.sendall.call_count, 1)
            self.assertEqual(pause.call_count, 2)
            stream.connect.side_effect = BlockingIOError()
            with self.assertRaises(BlockingIOError):
                plume_runtime.wayfire_socket()
            self.assertEqual(stream.connect.call_count, 9)
            stream.close.assert_called_once()

    def test_current_workspace_uses_one_query(self):
        for x in range(5):
            response = {"info": {"workspace": {"x": x, "y": 0}}}
            out = io.StringIO()
            with patch.object(sys, "argv", ["plume-ws", "current"]), \
                    patch.object(plume_runtime, "call", return_value=response) as call, \
                    contextlib.redirect_stdout(out):
                runpy.run_path(str(ROOT / "plume-ws"), run_name="__main__")
                call.assert_called_once_with("window-rules/get-focused-output")
                self.assertEqual(out.getvalue(), f"{x + 1}\n")

    def test_current_workspace_rejects_unknown_position(self):
        for workspace in ({}, {"x": 5}, {"x": 1, "y": 2}):
            response = {"info": {"workspace": workspace}}
            with patch.object(sys, "argv", ["plume-ws", "current"]), \
                    patch.object(plume_runtime, "call", return_value=response), \
                    self.assertRaises(SystemExit) as error:
                runpy.run_path(str(ROOT / "plume-ws"), run_name="__main__")
            self.assertEqual(error.exception.code, 1)

    class Fragments(io.BytesIO):
        def recv(self, length):
            return self.read(min(length, 2))

    def test_fragmented_frame(self):
        body = json.dumps({"event": "wset-workspace-changed"}).encode()
        wire = self.Fragments(struct.pack("<I", len(body)) + body)
        self.assertEqual(plume_runtime.receive_message(wire), json.loads(body))

    def test_truncated_and_oversize_frames(self):
        with self.assertRaises(ConnectionError):
            plume_runtime.receive_message(self.Fragments(struct.pack("<I", 10) + b"{}"))
        with self.assertRaises(ValueError):
            plume_runtime.receive_message(self.Fragments(struct.pack("<I", 2**31)))
