"""Run the repository's CLI/session/display/history/terminal regression suites against the Rust binaries."""

import os
import sys
import unittest
from pathlib import Path

RUST_DIR = Path(__file__).resolve().parents[1]
REPO_DIR = RUST_DIR.parent
sys.path[:0] = [str(REPO_DIR), str(REPO_DIR / "tests")]

import test_displays  # noqa: E402
import test_history  # noqa: E402
import test_session  # noqa: E402
import test_terminal  # noqa: E402


def build_suite(bin_dir: Path, share_root: Path) -> unittest.TestSuite:
    test_displays.ROOT = bin_dir
    test_history.ROOT = bin_dir
    test_terminal.ROOT = bin_dir
    test_session.ROOT = bin_dir

    class RustSessionCli(test_session.Sandbox):
        def setUp(self):
            super().setUp()
            self.env["PLUME_ROOT"] = str(share_root)

        test_lock_wallpaper_fallback = test_session.SessionTests.test_lock_wallpaper_fallback
        test_incomplete_session_fails_before_starting_services = (
            test_session.SessionTests.test_incomplete_session_fails_before_starting_services
        )

    class RustConfigTests(test_session.ConfigTests):
        def setUp(self):
            test_session.Sandbox.setUp(self)
            self.env["PLUME_ROOT"] = str(share_root)
            self.wf = self.runtime / "wayfire/wayfire.ini"
            panel = self.runtime / "waybar/config.jsonc"
            panel.parent.mkdir()
            panel.write_bytes((share_root / "config/waybar/config.jsonc").read_bytes())
            self.panel = panel
            self.command("gsettings", 'printf "%s\\n" "$*" >> "$HOME/settings"')

    class RustScreenshotTests(test_session.ScreenshotTests):
        def setUp(self):
            super().setUp()
            self.env["PLUME_ROOT"] = str(share_root)

    loader = unittest.defaultTestLoader
    suite = unittest.TestSuite([
        loader.loadTestsFromModule(test_displays),
        loader.loadTestsFromModule(test_history),
        loader.loadTestsFromTestCase(test_session.AutostartTests),
        loader.loadTestsFromModule(test_terminal),
        loader.loadTestsFromTestCase(RustSessionCli),
        loader.loadTestsFromTestCase(RustScreenshotTests),
    ])
    for name in (
        "test_input_validation_and_restore",
        "test_theme_panel_and_repeated_apply",
        "test_interface_font_and_large_text",
        "test_font_fallback_and_untrusted_family",
        "test_appearance_preserves_unrelated_wayfire_options",
        "test_repeated_apply_does_not_restart_desktop_components",
        "test_empty_pin_file_is_preserved",
    ):
        suite.addTest(RustConfigTests(name))
    return suite


def main() -> int:
    bin_dir = Path(sys.argv[1] if len(sys.argv) > 1 else os.environ["PLUME_TEST_BIN"]).resolve(strict=True)
    share_root = (bin_dir.parent / "share/plume").resolve(strict=True)
    result = unittest.TextTestRunner(verbosity=2).run(build_suite(bin_dir, share_root))
    return 0 if result.wasSuccessful() else 1


if __name__ == "__main__":
    raise SystemExit(main())
