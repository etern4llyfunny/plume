"""Exercise the display handshake without connecting to a display server."""

import json
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

RANDR = r'''#!/usr/bin/env python3
import json, os, sys
from pathlib import Path

target = Path(os.environ["FIXTURE"])
outputs = json.loads(target.read_text())
args = sys.argv[1:]
if args == ["--json"]:
    print(json.dumps(outputs))
    sys.exit()
if "--dryrun" in args:
    sys.exit(int("REJECT" in os.environ))
while args:
    key = args.pop(0)
    if key in ("--on", "--off"):
        out["enabled"] = key == "--on"
        if not out["enabled"]:
            out["position"] = {"x": 0, "y": 0}
            out["transform"] = "normal"
            out["scale"] = 1.0
        continue
    value = args.pop(0)
    if key == "--output":
        out = next(out for out in outputs if out["name"] == value)
    elif key == "--scale":
        out["scale"] = float(value)
    elif key == "--mode":
        for mode in out["modes"]:
            mode["current"] = value == "{width}x{height}@{refresh:.3f}Hz".format(**mode)
    elif key == "--pos":
        out["position"] = dict(zip(("x", "y"), map(int, value.split(","))))
    elif key == "--transform":
        out["transform"] = value
    elif key == "--right-of":
        anchor = next(out for out in outputs if out["name"] == value)
        mode = next(mode for mode in anchor["modes"] if mode["current"])
        width = mode["height"] if anchor["transform"].endswith(("90", "270")) else mode["width"]
        out["position"] = {"x": anchor["position"]["x"] + round(width / anchor["scale"]),
                           "y": anchor["position"]["y"]}
    else:
        raise SystemExit(1)
target.write_text(json.dumps(outputs))
'''


class DisplayTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.fixture = self.home / "outputs.json"
        self.prefs = self.home / "plume" / "displays.json"
        script = self.home / "wlr-randr"
        script.write_text(RANDR)
        script.chmod(0o700)
        self.env = dict(PATH=f"{self.home}:/usr/bin", XDG_CONFIG_HOME=str(self.home),
                        HOME=str(self.home), FIXTURE=str(self.fixture), PYTHONDONTWRITEBYTECODE="1")
        self.device = {"name": "DP-1", "make": "Example", "model": "One", "serial": "001",
                       "enabled": True, "scale": 1, "position": {"x": 0, "y": 0},
                       "transform": "normal", "modes": [
                           {"width": 1920, "height": 1080, "refresh": 59.94, "current": True},
                           {"width": 1920, "height": 1080, "refresh": 120, "current": False},
                           {"width": 1280, "height": 720, "refresh": 60, "current": False},
                       ]}
        self.write_device()

    def write_device(self):
        self.fixture.write_text(json.dumps([self.device]))

    def invoke(self, *args, answer="", success=True):
        result = subprocess.run([ROOT / "plume-displays", *args], env=self.env,
                                capture_output=True, text=True, input=answer, timeout=6)
        self.assertEqual(result.returncode == 0, success, result.stderr)
        return result.stdout

    def test_mode_data_and_missing_refresh(self):
        self.assertIn("current=1920;1080;59940", self.invoke("list"))
        self.device["modes"] = [dict(width=800, height=600, refresh=0, current=True)]
        self.write_device()
        data = self.invoke("list")
        self.assertIn("current=800;600;0", data)
        self.assertIn("modes=\n", data)

    def test_close_or_reject_rolls_back(self):
        for option, value in (("scale", "1.25"), ("mode", "1280x720@60.000Hz"),
                              ("transform", "flipped-90")):
            with self.subTest(option=option):
                self.assertIn("ready", self.invoke("try", "DP-1", option, value))
                self.assertEqual(json.loads(self.fixture.read_text()), [self.device])
                self.assertFalse(self.prefs.exists())

    def test_rotate_and_disconnect_extra_output(self):
        self.invoke("try", "DP-1", "enabled", "off", answer="1", success=False)
        self.invoke("try", "DP-1", "transform", "30", answer="1", success=False)
        self.invoke("try", "DP-1", "transform", "90", answer="1")
        self.assertIn("transform=90", self.invoke("list"))
        first, = json.loads(self.fixture.read_text())
        second = dict(self.device, name="HDMI-A-1", serial="002", scale=1.25,
                      position={"x": 1080, "y": 0}, transform="180")
        self.fixture.write_text(json.dumps([first, second]))
        self.invoke("try", "HDMI-A-1", "enabled", "off", answer="0")
        self.assertEqual(json.loads(self.fixture.read_text()), [first, second])
        self.invoke("try", "HDMI-A-1", "enabled", "off", answer="1")
        self.assertFalse(json.loads(self.fixture.read_text())[1]["enabled"])
        self.invoke("try", "DP-1", "enabled", "off", answer="1", success=False)
        self.fixture.write_text(json.dumps([first, second]))
        self.invoke("restore")
        self.assertFalse(json.loads(self.fixture.read_text())[1]["enabled"])
        self.invoke("try", "HDMI-A-1", "enabled", "on", answer="1")
        self.assertEqual(json.loads(self.fixture.read_text())[1]["position"], {"x": 1080, "y": 0})

    def test_invalid_profile_cannot_disable_last_output(self):
        self.invoke("save")
        profiles = json.loads(self.prefs.read_text())
        for layout in profiles.values():
            layout["DP-1"] = {"enabled": False}
        self.prefs.write_text(json.dumps(profiles))
        self.invoke("restore")
        self.assertEqual(json.loads(self.fixture.read_text()), [self.device])

    def test_confirm_and_restore_same_monitor_only(self):
        self.invoke("try", "DP-1", "scale", "1.5", answer="1")
        self.invoke("try", "DP-1", "mode", "1920x1080@120.000Hz", answer="1")
        self.assertEqual(self.prefs.stat().st_mode & 0o777, 0o600)
        self.write_device()
        self.invoke("restore")
        restored, = json.loads(self.fixture.read_text())
        self.assertEqual(restored["scale"], 1.5)
        self.assertTrue(restored["modes"][1]["current"])
        self.device["serial"] = "002"
        self.write_device()
        self.invoke("restore")
        self.assertEqual(json.loads(self.fixture.read_text()), [self.device])

    def test_invalid_modes_and_denied_dry_run(self):
        self.invoke("try", "DP-1", "scale", "0", success=False)
        self.invoke("try", "DP-1", "mode", "1920x1080@144.000Hz", success=False)
        self.env["REJECT"] = "1"
        self.invoke("try", "DP-1", "scale", "2", success=False)
        self.assertEqual(json.loads(self.fixture.read_text()), [self.device])

    def test_nested_layout_does_not_change_preferences(self):
        self.env["PLUME_NESTED"] = "1"
        self.invoke("try", "DP-1", "scale", "1.25", answer="1")
        self.assertFalse(self.prefs.exists())
        self.assertEqual(json.loads(self.fixture.read_text())[0]["scale"], 1.25)
