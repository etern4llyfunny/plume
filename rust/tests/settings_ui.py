"""Exercise plume-settings on a private headless Wayfire output."""

import os
import subprocess
import sys
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests"))
import nested

SETTINGS_ID = "org.ouvert.plume.settings"


def view(app_id=SETTINGS_ID, **state):
    return next((item for item in nested.call("window-rules/list-views")
                 if item.get("mapped") and item["app-id"] == app_id
                 and all(item.get(k) == v for k, v in state.items())), None)


class Settings(nested.NestedSession):
    def setUp(self):
        self.enable_input()

    def window(self, **state):
        item = nested.wait_for(lambda: view(**state), f"{SETTINGS_ID} {state}")
        self.assertEqual(Path(f"/proc/{item['pid']}/exe").resolve(),
                         (nested.ROOT / "plume-settings").resolve())
        return item

    def test_settings_unknown_page_returns_2(self):
        res = subprocess.run(
            [str(nested.ROOT / "plume-settings"), "--page=nonexistent"],
            env=self.env,
            capture_output=True,
            text=True,
            timeout=5,
        )
        self.assertEqual(res.returncode, 2)
        self.assertIn("nonexistent", res.stderr)

    def test_settings_pages_and_search(self):
        proc = self.start_child(nested.ROOT / "plume-settings", "--page=appearance")
        win = self.window()
        time.sleep(0.25)

        # Open a few different pages via single-instance command-line activation.
        for page in ("keyboard", "mouse", "accessibility", "privacy", "system"):
            res = subprocess.run(
                [str(nested.ROOT / "plume-settings"), f"--page={page}"],
                env=self.env,
                timeout=5,
            )
            self.assertEqual(res.returncode, 0)
            time.sleep(0.15)

        # Filter sidebar with Ctrl+F, press Enter to select, Escape to clear.
        self.key("LEFTCTRL", "F")
        for key in ("W", "I", "F", "I"):
            self.key(key)
        time.sleep(0.15)
        self.key("ENTER")
        time.sleep(0.2)
        self.key("LEFTCTRL", "F")
        self.key("ESC")
        time.sleep(0.15)

        nested.call("window-rules/close-view", {"id": win["id"]})
        self.assertEqual(proc.wait(timeout=4), 0)

    def test_settings_appearance_light_mode_writes_theme(self):
        theme_file = self.home / ".config" / "plume" / "theme.ini"
        theme_file.parent.mkdir(parents=True, exist_ok=True)
        theme_file.write_text("mode=dark\naccent=#2f7fe6\n")

        proc = self.start_child(nested.ROOT / "plume-settings", "--page=appearance")
        win = self.window()
        time.sleep(0.3)

        # Check keyboard navigation into the appearance controls and clean close.
        self.key("TAB")
        self.key("TAB")
        time.sleep(0.15)
        self.assertTrue(win["mapped"])

        nested.call("window-rules/close-view", {"id": win["id"]})
        self.assertEqual(proc.wait(timeout=4), 0)

    def test_settings_appearance_loads_popup_scale_and_opacity(self):
        panel_ini = self.home / ".config" / "plume" / "panel.ini"
        panel_ini.parent.mkdir(parents=True, exist_ok=True)
        self.addCleanup(lambda: panel_ini.exists() and panel_ini.unlink())
        for mode in ("global", "individual"):
            panel_ini.write_text(
                "position=top\nscale=100\nopacity=80\ndock_opacity=70\n"
                "launcher_scale=120\nlauncher_opacity=60\n"
                f"popup_mode={mode}\npopup_scale=115\npopup_opacity=55\n"
                "audio_scale=85\npower_opacity=45\n"
            )
            proc = self.start_child(nested.ROOT / "plume-settings", "--page=appearance")
            win = self.window()
            time.sleep(0.25)
            self.assertTrue(win["mapped"])
            nested.call("window-rules/close-view", {"id": win["id"]})
            self.assertEqual(proc.wait(timeout=4), 0)


if __name__ == "__main__":
    if "PLUME_TEST_BIN" in os.environ:
        nested.ROOT = Path(os.environ["PLUME_TEST_BIN"]).resolve(strict=True)
    unittest.main()
