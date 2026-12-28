"""Run the actual Plume session on an isolated, software-rendered Wayland output."""

import configparser
import json
import os
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from plume_runtime import call


def wait_for(check, description, timeout=8):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = check()
        if value:
            return value
        time.sleep(0.05)
    raise AssertionError(f"Timed out waiting for {description}")


def views():
    return {view["app-id"]: view["id"] for view in call("window-rules/list-views")
            if view.get("mapped") and view.get("app-id")}


class NestedSession(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        temp = tempfile.TemporaryDirectory(prefix="plume-qa-", dir="/tmp")
        cls.addClassCleanup(temp.cleanup)
        cls.home = Path(temp.name)
        prefs = cls.home / ".config/plume"
        prefs.mkdir(parents=True)
        (prefs / "keyboard.env").write_text("XKB_DEFAULT_LAYOUT=us,ru\n")
        run = cls.home / "run"
        run.mkdir(mode=0o700)
        cls.env = dict(HOME=str(cls.home), PATH=f"{ROOT}:{os.environ['PATH']}",
                       LD_LIBRARY_PATH=os.environ.get("LD_LIBRARY_PATH", ""),
                       XDG_RUNTIME_DIR=str(run), DBUS_SYSTEM_BUS_ADDRESS=f"unix:path={run}/none",
                       PULSE_SERVER=f"unix:{run}/pulse", GIO_USE_VFS="local", SHELL="/bin/sh",
                       WLR_BACKENDS="headless", WLR_HEADLESS_OUTPUTS="1", WLR_RENDERER="pixman",
                       GSK_RENDERER="cairo", GTK_A11Y="none", NO_AT_BRIDGE="1",
                       LANG="C.UTF-8", PYTHONDONTWRITEBYTECODE="1")
        cls.log = cls.home / "session.log"
        with cls.log.open("wb") as log:
            cls.session = subprocess.Popen([ROOT / "run-nested.sh"], env=cls.env,
                                           cwd=ROOT, stdout=log, stderr=log, start_new_session=True)
        cls.addClassCleanup(cls.stop)

        def ready():
            if cls.session.poll() is not None:
                raise AssertionError(cls.log.read_text(errors="replace")[-3000:])
            return next(run.glob("plume-*/wm.pid"), None)

        pidfile = wait_for(ready, "the private compositor")
        cls.rt = pidfile.parent
        # Only inspect the Wayfire we just started, never the host compositor.
        pid = int(pidfile.read_text())
        assert os.getpgid(pid) == cls.session.pid
        cls.supervisor = next(int(line.split()[1]) for line in Path(f"/proc/{pid}/status")
                              .read_text().splitlines() if line.startswith("PPid:"))
        raw = Path(f"/proc/{pid}/environ").read_bytes().split(b"\0")
        cls.env.update(os.fsdecode(item).split("=", 1) for item in raw if b"=" in item)
        assert cls.env["PLUME_RUNTIME"] == str(cls.rt) and cls.env["PLUME_PRIVATE_DBUS"] == "1"
        wayland = wait_for(lambda: next((p for p in run.glob("wayland-*") if p.is_socket()), None),
                           "the Wayland socket")
        ipc = wait_for(lambda: next(run.glob("wayfire-*.socket"), None), "the Wayfire socket")
        os.environ["WAYFIRE_SOCKET"] = str(ipc)
        cls.env.update(WAYLAND_DISPLAY=wayland.name, WAYFIRE_SOCKET=str(ipc),
                       GDK_BACKEND="wayland", G_DEBUG="fatal-warnings")
        wait_for(lambda: {"plume-dock", "plume-desktop"} <= views().keys()
                 and ("plume-panel" in views() or "waybar" in views()),
                 "the desktop, dock and panel")

    @classmethod
    def stop(cls):
        try:
            if cls.session.poll() is None and "PLUME_RUNTIME" in cls.env:
                subprocess.run([ROOT / "plume-services", "logout"], env=cls.env,
                               timeout=3, check=True)
            if cls.session.wait(timeout=6) or getattr(cls, "rt", cls.home / "missing").exists():
                raise AssertionError("Session did not exit cleanly")
        finally:
            if cls.session.poll() is None:
                os.killpg(cls.session.pid, signal.SIGTERM)
                cls.session.wait(timeout=5)

    def run_tool(self, tool, *args, expected=0, answer=""):
        result = subprocess.run([ROOT / tool, *args], env=self.env, cwd=self.home,
                                capture_output=True, text=True, timeout=8, input=answer)
        self.assertEqual(result.returncode, expected, result.stderr)
        return result.stdout.strip()

    def enable_input(self):
        # Load Wayfire's test keyboard in this private headless session only.
        self.assertEqual(self.env["WLR_BACKENDS"], "headless")
        self.assertEqual(os.environ["WAYFIRE_SOCKET"], self.env["WAYFIRE_SOCKET"])
        config = configparser.ConfigParser(interpolation=None)
        config.read(self.rt / "wayfire/wayfire.ini")
        plugins = config["core"]["plugins"]
        result = call("wayfire/set-config-options", {"core/plugins": plugins + " stipc"})
        self.assertEqual(result, {"result": "ok"})
        wait_for(lambda: call("stipc/ping").get("result") == "ok", "Wayfire test keyboard")

    def key(self, *keys):
        for down in (True, False):
            for name in keys if down else reversed(keys):
                result = call("stipc/feed_key", {"key": "KEY_" + name, "state": down})
                self.assertEqual(result, {"result": "ok"})

    def start_child(self, *args):
        child = subprocess.Popen(args, env=self.env, cwd=self.home)

        def finish():
            if child.poll() is None:
                child.terminate()
            child.wait(timeout=4)

        self.addCleanup(finish)
        return child

    def test_command_pty_and_arguments(self):
        folder = self.home / "папка с пробелами"
        folder.mkdir()
        command = ['sh', '-c', 'test -t 0 && test -t 1 && printf "%s\\n" "$@" > result && exit 37',
                   'test', '--title', 'аргумент с пробелами', '$(false)', '', '-e']
        self.run_tool("plume-terminal", "--title", "Обновление — Plume", "-d", str(folder),
                      "-e", *command, expected=37)
        self.assertEqual((folder / "result").read_text().splitlines(), command[4:])
        self.run_tool("plume-terminal", "--", "sh", "-c", "pwd > cwd")
        self.assertEqual((self.home / "cwd").read_text().strip(), str(self.home))
        self.run_tool("plume-terminal", "--execute", "/not/a/command", expected=127)

    def test_application_windows(self):
        for app_id, argv in (
            ("org.plume.Terminal", ["plume-terminal", "--preferences"]),
            ("org.ouvert.plume.monitor", ["plume-monitor", "--memory"]),
            ("org.plume.Files", ["plume-files", str(self.home)]),
            ("org.ouvert.plume.settings", ["plume-settings", "--page=applications"]),
        ):
            with self.subTest(app_id=app_id), subprocess.Popen(
                    argv, env=self.env, cwd=self.home, stderr=subprocess.PIPE, text=True) as proc:
                try:
                    view_id = wait_for(lambda: views().get(app_id) or proc.poll() is not None, app_id)
                    if proc.poll() is None:
                        if app_id.endswith("monitor"):
                            self.run_tool("plume-monitor", "--memory")
                        call("window-rules/close-view", {"id": view_id})
                    _, errors = proc.communicate(timeout=5)
                    self.assertEqual(proc.returncode, 0, errors)
                    self.assertIsNot(view_id, True, "The application exited without mapping a window")
                finally:
                    if proc.poll() is None:
                        proc.terminate()

    def test_launcher_typing_after_result_navigation(self):
        self.enable_input()
        self.start_child("plume-launcher")
        wait_for(lambda: "plume-launcher" in views(), "the launcher")
        try:
            # Moving the selection must not select the query and replace it on the next key.
            for key in ("P", "L", "U", "M", "DOWN", "E"):
                self.key(key)
            self.key("LEFTCTRL", "A")
            self.key("LEFTCTRL", "C")
            wait_for(lambda: subprocess.run(["wl-paste", "-n"], env=self.env, capture_output=True,
                                            text=True, timeout=2).stdout == "plume", "the complete query")
        finally:
            self.key("ESC")
            wait_for(lambda: "plume-launcher" not in views(), "launcher dismissal")

    def test_settings_keyboard_opens_application_chooser(self):
        if subprocess.run(["pkg-config", "--atleast-version=4.18", "gtk4"]).returncode:
            self.skipTest("GtkListBox tab behavior requires GTK 4.18")
        self.enable_input()
        self.start_child("plume-settings", "--page=applications")
        settings = "org.ouvert.plume.settings"
        window = wait_for(lambda: views().get(settings), "the application settings")
        self.key("TAB")
        self.key("ENTER")
        dialog = wait_for(lambda: views().get("plume-settings"), "the default application chooser")
        call("window-rules/close-view", {"id": dialog})
        wait_for(lambda: "plume-settings" not in views(), "chooser dismissal")
        call("window-rules/close-view", {"id": window})
        wait_for(lambda: settings not in views(), "settings dismissal")

    def test_panel_and_workspace_switching(self):
        panel_name = "plume-panel" if "plume-panel" in views() else "waybar"
        for index in ("3", "1"):
            self.run_tool("plume-ws", "set", index)
            wait_for(lambda: self.run_tool("plume-ws", "current") == index, "workspace " + index)
        if panel_name == "plume-panel":
            def panel_geom():
                return next((v["geometry"] for v in call("window-rules/list-views")
                             if v.get("mapped") and v.get("app-id") == "plume-panel"), None)

            before = wait_for(panel_geom, "plume-panel geometry")
            self.assertGreater(before["width"], before["height"])
            (self.home / ".config/plume/panel.ini").write_text("position=left\nshow_memory=false\n")
            self.run_tool("plume-apply-theme", "--panel")
            wait_for(lambda: (g := panel_geom()) is not None and g["height"] > g["width"],
                     "plume-panel vertical orientation")
        else:
            panel = self.rt / "waybar/config.jsonc"
            config = json.loads(panel.read_text())
            self.assertIn("memory", config["modules-right"])
            old_id = views()["waybar"]
            (self.home / ".config/plume/panel.ini").write_text("position=left\nshow_memory=false\n")
            self.run_tool("plume-apply-theme", "--panel")
            wait_for(lambda: views().get("waybar") not in (None, old_id), "Waybar restart")
            config = json.loads(panel.read_text())
            self.assertNotIn("memory", config["modules-right"])
            self.assertEqual(config["position"], "left")

    @unittest.skipUnless(hasattr(os, "pidfd_open"), "Linux pidfds required")
    def test_panel_recovers_after_termination(self):
        panel_name = "plume-panel" if "plume-panel" in views() else "waybar"
        old_id = wait_for(lambda: views().get(panel_name), "the original panel")
        children = Path(f"/proc/{self.supervisor}/task/{self.supervisor}/children")
        for child in children.read_text().split():
            proc = Path("/proc") / child
            try:
                fd = os.pidfd_open(int(child))
            except ProcessLookupError:
                continue
            try:
                if (proc / "comm").read_text().strip() != panel_name:
                    continue
                self.assertEqual(os.getpgid(int(child)), self.session.pid)
                self.assertIn(os.fsencode(f"PLUME_RUNTIME={self.rt}"),
                              (proc / "environ").read_bytes().split(b"\0"))
                signal.pidfd_send_signal(fd, signal.SIGTERM)
                break
            except FileNotFoundError:
                continue
            finally:
                os.close(fd)
        else:
            self.fail(f"{panel_name} is not owned by this test session")
        wait_for(lambda: views().get(panel_name) not in (None, old_id), "automatic panel recovery")
        self.assertIn("plume-dock", views())
        self.assertIn("plume-desktop", views())

    def test_secondary_output(self):
        extra = call("wayfire/create-headless-output", {"width": 800, "height": 600})["output"]
        name = extra["name"]

        def read_output():
            return next((item for item in call("window-rules/list-outputs") if item["name"] == name), None)

        self.run_tool("plume-displays", "try", name, "transform", "90", answer="1")
        self.assertEqual(read_output()["geometry"]["width"], 600)
        self.run_tool("plume-displays", "try", name, "enabled", "off", answer="0")
        self.assertEqual(read_output()["geometry"]["width"], 600)
        self.run_tool("plume-displays", "try", name, "enabled", "off", answer="1")
        self.assertIsNone(read_output())
        self.run_tool("plume-displays", "try", name, "enabled", "on", answer="1")
        self.assertGreater(read_output()["geometry"]["x"], 0)
        self.assertFalse((self.home / ".config/plume/displays.json").exists())

    def test_terminal_ctrl_middle_resets_zoom(self):
        self.enable_input()
        tty = self.home / "zoom-tty"
        proc = self.start_child("plume-terminal", "-e", "sh", "-c", "tty > zoom-tty; exec cat")
        geometry = wait_for(lambda: next((v["geometry"] for v in call("window-rules/list-views")
                                          if v.get("mapped") and v["app-id"] == "org.plume.Terminal"),
                                         None), "the terminal window")
        call("stipc/move_cursor", {"x": geometry["x"] + geometry["width"] / 2,
                                   "y": geometry["y"] + geometry["height"] / 2})
        path = wait_for(lambda: tty.exists() and tty.read_text().strip(), "the terminal PTY")
        with open(path, "rb") as terminal:
            # Larger text leaves fewer columns in the same window.
            def columns():
                return os.get_terminal_size(terminal.fileno()).columns

            initial = columns()
            self.key("LEFTCTRL", "EQUAL")
            wait_for(lambda: columns() < initial, "keyboard zoom")
            call("stipc/feed_key", {"key": "KEY_LEFTCTRL", "state": True})
            try:
                result = call("stipc/feed_button", {"combo": "BTN_MIDDLE", "mode": "full"})
                self.assertEqual(result, {"result": "ok"})
            finally:
                call("stipc/feed_key", {"key": "KEY_LEFTCTRL", "state": False})
            wait_for(lambda: columns() == initial, "Ctrl+middle click to restore zoom")
        self.key("LEFTCTRL", "D")
        self.assertEqual(proc.wait(timeout=4), 0)

    def test_terminal_keyboard_and_clipboard(self):
        self.enable_input()
        lines = self.home / "input"
        title = "Проверка ввода"
        proc = self.start_child("plume-terminal", "-e", "sh", "-c",
                                'printf "\\033]0;Проверка ввода\\007"; '
                                'while IFS= read -r x; do printf "%s\\n" "$x" >> input; done')

        def active_title():
            return next((item["title"] for item in call("window-rules/list-views")
                         if item.get("mapped") and item["app-id"] == "org.plume.Terminal"), None)

        wait_for(lambda: active_title() == title, "the running terminal child")
        self.key("Q")
        self.key("ENTER")
        wait_for(lambda: lines.exists() and lines.read_text() == "q\n", "English input")
        self.run_tool("plume-kbd", "next")
        self.key("Q")
        self.key("ENTER")
        wait_for(lambda: lines.read_text() == "q\nй\n", "Russian input")
        self.assertEqual(json.loads(self.run_tool("plume-kbd", "get"))["text"], "RU")
        self.key("LEFTCTRL", "LEFTSHIFT", "T")
        wait_for(lambda: active_title() not in (None, title), "a second tab")
        self.key("LEFTCTRL", "LEFTSHIFT", "W")
        wait_for(lambda: active_title() == title, "the first tab")
        self.run_tool("plume-kbd", "next")
        self.start_child("wl-copy", "--foreground", "раз\nдва\n")
        wait_for(lambda: subprocess.run(["wl-paste", "-n"], env=self.env, capture_output=True,
                                        text=True, timeout=2).stdout == "раз\nдва\n", "clipboard contents")
        self.key("LEFTCTRL", "LEFTSHIFT", "V")
        wait_for(lambda: "plume-terminal" in views(), "paste confirmation")
        self.key("ESC")
        wait_for(lambda: "plume-terminal" not in views(), "paste cancellation")
        self.assertEqual(lines.read_text(), "q\nй\n")
        self.key("LEFTSHIFT", "INSERT")
        wait_for(lambda: "plume-terminal" in views(), "Shift+Insert confirmation")
        self.key("TAB")
        self.key("ENTER")
        wait_for(lambda: lines.read_text() == "q\nй\nраз\nдва\n", "the two pasted lines")
        self.key("LEFTCTRL", "D")
        self.assertEqual(proc.wait(timeout=4), 0)


if __name__ == "__main__":
    unittest.main()
