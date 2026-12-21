BINS = target/release/plume-screenshot-ui target/release/plume-monitor \
       target/release/plume-calendar target/release/plume-power \
       target/release/plume-launcher target/release/plume-dock \
       target/release/plume-autostart target/release/plume-clip \
       target/release/plume-desktop target/release/plume-image \
       target/release/plume-text target/release/plume-audio \
       target/release/plume-net target/release/plume-control \
       target/release/plume-osd target/release/plume-terminal \
       target/release/plume-files target/release/plume-settings

.PHONY: all check unit nested bench-power

all:
	cargo build --release --locked --target-dir target --bins

unit:
	cargo test --release --locked --target-dir target --lib --bins

check: unit

# Only the temporary installation gets the Rust executables.
check nested bench-power: all
	@set -eu; \
	stage=$$(mktemp -d /tmp/plume-rust-XXXXXXXX); \
	trap 'rm -rf -- "$$stage"' EXIT; \
	$(MAKE) -s -C .. DESTDIR="$$stage" PREFIX=/usr install; \
	bin="$$stage/usr/bin"; \
	install -m755 ../run-nested.sh "$$bin/"; \
	if [ "$@" = bench-power ]; then \
	  cp -a "$$stage/usr" "$$stage/rust"; \
	  install -m755 target/release/plume-power "$$stage/rust/bin/"; \
	  python3 -B tests/bench_power.py "$$bin" "$$stage/rust/bin"; \
	  exit 0; \
	fi; \
	install -m755 $(BINS) "$$bin/"; \
	if [ "$@" = check ]; then \
	  export PLUME_TEST_BIN="$$bin"; \
	  python3 -B tests/screenshot_ui.py -v; \
	  python3 -B tests/monitor.py -v -k test_monitor_; \
	  python3 -B tests/calendar_ui.py -v -k test_calendar_; \
	  python3 -B tests/power_ui.py -v -k test_power_; \
	  python3 -B tests/shell_ui.py -v -k test_shell_; \
	  python3 -B tests/clip_ui.py -v -k test_clip_; \
	  python3 -B tests/desktop_ui.py -v -k test_desktop_; \
	  python3 -B tests/apps_ui.py -v -k test_apps_; \
	  python3 -B tests/status_ui.py -v -k test_status_; \
	  python3 -B tests/files_ui.py -v -k test_files_; \
	  python3 -B tests/settings_ui.py -v -k test_settings_; \
	  python3 -B -c 'import sys, unittest; from pathlib import Path; sys.path[:0] = ["..", "../tests"]; import test_history, test_session, test_terminal; root = Path(sys.argv[1]).resolve(strict=True); test_history.ROOT = root; test_session.ROOT = root; test_terminal.ROOT = root; suite = unittest.TestSuite([unittest.defaultTestLoader.loadTestsFromModule(test_history), unittest.defaultTestLoader.loadTestsFromTestCase(test_session.AutostartTests), unittest.defaultTestLoader.loadTestsFromModule(test_terminal)]); raise SystemExit(0 if unittest.TextTestRunner(verbosity=2).run(suite).wasSuccessful() else 1)' "$$bin"; \
	else \
	  "$$bin/run-nested.sh"; \
	fi
