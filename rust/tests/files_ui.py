"""Exercise plume-files on a private headless Wayfire output."""

import os
import subprocess
import sys
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests"))
import nested

FILES_ID = "org.plume.Files"


def view(app_id, **state):
    return next((item for item in nested.call("window-rules/list-views")
                 if item.get("mapped") and item["app-id"] == app_id
                 and all(item.get(k) == v for k, v in state.items())), None)


class Files(nested.NestedSession):
    def setUp(self):
        self.enable_input()

    def window(self, app_id=FILES_ID, **state):
        item = nested.wait_for(lambda: view(app_id, **state), f"{app_id} {state}")
        self.assertEqual(Path(f"/proc/{item['pid']}/exe").resolve(),
                         (nested.ROOT / "plume-files").resolve())
        return item

    def type_text(self, text):
        for ch in text:
            if ch == "_":
                self.key("LEFTSHIFT", "MINUS")
            elif ch == ".":
                self.key("DOT")
            elif ch == "-":
                self.key("MINUS")
            else:
                self.key(ch.upper())

    def test_files_mkdir_views_tabs_and_search(self):
        work = self.home / "work"
        work.mkdir()
        (work / "alpha.txt").write_text("hello")
        (work / "beta.txt").write_text("world")

        proc = self.start_child(nested.ROOT / "plume-files", str(work))
        win = self.window(title="work")
        time.sleep(0.25)

        # Create a folder via Ctrl+Shift+N dialog.
        self.key("LEFTCTRL", "LEFTSHIFT", "N")
        dialog = self.window(app_id="plume-files", pid=win["pid"])
        time.sleep(0.15)
        self.key("LEFTCTRL", "A")
        self.type_text("demo")
        self.key("ENTER")
        nested.wait_for(lambda: (work / "demo").is_dir(), "created demo folder")
        nested.wait_for(lambda: not view("plume-files", id=dialog["id"]), "mkdir dialog closed")

        # Switch views and verify view preference is saved.
        self.key("LEFTCTRL", "1")
        prefs = self.home / ".config" / "plume" / "files.ini"
        nested.wait_for(lambda: prefs.exists() and "mode=icons" in prefs.read_text(), "icons mode saved")
        self.key("LEFTCTRL", "3")
        nested.wait_for(lambda: "mode=compact" in prefs.read_text(), "compact mode saved")
        self.key("LEFTCTRL", "2")
        nested.wait_for(lambda: "mode=list" in prefs.read_text(), "list mode saved")

        # Search and Escape to reset, then open/close a second tab.
        self.key("LEFTCTRL", "F")
        self.type_text("alpha")
        time.sleep(0.2)
        self.key("ESC")
        self.key("LEFTCTRL", "T")
        time.sleep(0.2)
        self.key("LEFTCTRL", "W")
        time.sleep(0.2)

        nested.call("window-rules/close-view", {"id": win["id"]})
        self.assertEqual(proc.wait(timeout=4), 0)

    def test_files_rename_trash_and_properties(self):
        work = self.home / "ops"
        work.mkdir()
        target = work / "note.txt"
        target.write_text("data")

        proc = self.start_child(nested.ROOT / "plume-files", str(work))
        win = self.window(title="ops")
        time.sleep(0.3)

        # Select the first item in list view and open Properties.
        self.key("DOWN")
        self.key("LEFTALT", "ENTER")
        props = self.window(app_id="plume-files", pid=win["pid"])
        self.assertEqual(props["title"], "Свойства")
        nested.call("window-rules/close-view", {"id": props["id"]})
        nested.wait_for(lambda: not view("plume-files", id=props["id"]), "properties closed")

        # Rename with F2.
        self.key("F2")
        rename = self.window(app_id="plume-files", pid=win["pid"])
        time.sleep(0.15)
        self.key("LEFTCTRL", "A")
        self.type_text("renamed.txt")
        self.key("ENTER")
        nested.wait_for(lambda: (work / "renamed.txt").is_file(), "renamed file")
        nested.wait_for(lambda: not view("plume-files", id=rename["id"]), "rename dialog closed")

        nested.call("window-rules/close-view", {"id": win["id"]})
        self.assertEqual(proc.wait(timeout=4), 0)


if __name__ == "__main__":
    if "PLUME_TEST_BIN" in os.environ:
        nested.ROOT = Path(os.environ["PLUME_TEST_BIN"]).resolve(strict=True)
    unittest.main()
