PREFIX ?= /usr
CXXFLAGS = -std=c++17 -O2 -Wall -Wextra -DWLR_USE_UNSTABLE -fPIC
WF_DECOR = $(shell pkg-config --cflags --libs wayfire pangocairo cairo pixman-1 libdrm glesv2)

BINS = target/release/plume-screenshot-ui target/release/plume-monitor \
       target/release/plume-calendar target/release/plume-power \
       target/release/plume-launcher target/release/plume-dock \
       target/release/plume-panel \
       target/release/plume-autostart target/release/plume-clip \
       target/release/plume-desktop target/release/plume-image \
       target/release/plume-text target/release/plume-audio \
       target/release/plume-net target/release/plume-control \
       target/release/plume-osd target/release/plume-terminal \
       target/release/plume-files target/release/plume-settings \
       target/release/plume-session target/release/plume-services \
       target/release/plume-apply-theme target/release/plume-pinned \
       target/release/plume-ws target/release/plume-kbd \
       target/release/plume-displays target/release/plume-lock \
       target/release/plume-screenshot target/release/plume-kill-window
PLUGIN = target/libplumedecor.so

.PHONY: all bins install check unit nested bench-power

all: bins $(PLUGIN)

bins:
	cargo build --release --locked --target-dir target --bins

$(PLUGIN): ../plume-decor.cpp ../plume-anim.hpp
	@mkdir -p target
	g++ $(CXXFLAGS) -shared $< -o $@ $(WF_DECOR)

unit:
	cargo test --release --locked --target-dir target --lib --bins

install: all
	install -dm755 $(DESTDIR)$(PREFIX)/bin
	install -m755 $(BINS) $(DESTDIR)$(PREFIX)/bin/
	install -Dm755 $(PLUGIN) $(DESTDIR)$(PREFIX)/lib/wayfire/libplumedecor.so
	install -Dm644 ../share/wayfire/metadata/plumedecor.xml $(DESTDIR)$(PREFIX)/share/wayfire/metadata/plumedecor.xml
	install -dm755 $(DESTDIR)$(PREFIX)/share/plume
	cp -r ../assets ../config $(DESTDIR)$(PREFIX)/share/plume/
	install -dm755 $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps
	install -m644 ../share/icons/hicolor/scalable/apps/plume-*.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/
	install -dm755 $(DESTDIR)$(PREFIX)/share/themes
	cp -r ../share/themes/* $(DESTDIR)$(PREFIX)/share/themes/
	install -Dm644 ../plume.desktop $(DESTDIR)$(PREFIX)/share/wayland-sessions/plume.desktop
	install -Dm644 ../share/applications/plume-settings.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-settings.desktop
	install -Dm644 ../share/applications/plume-files.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-files.desktop
	install -Dm644 ../share/applications/plume-terminal.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-terminal.desktop
	install -Dm644 ../share/applications/plume-image.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-image.desktop
	install -Dm644 ../share/applications/plume-text.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-text.desktop
	install -Dm644 ../share/applications/plume-monitor.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-monitor.desktop
	install -Dm644 ../config/mimeapps.list $(DESTDIR)$(PREFIX)/share/applications/plume-mimeapps.list
	install -Dm644 ../config/xdg-desktop-portal/portals.conf $(DESTDIR)$(PREFIX)/share/xdg-desktop-portal/plume-portals.conf

check: unit

# Standalone pure-Rust staging installation (does not build or invoke C/Python/shell Plume tools).
check nested bench-power: all
	@set -eu; \
	stage=$$(mktemp -d /tmp/plume-rust-XXXXXXXX); \
	trap 'rm -rf -- "$$stage"' EXIT; \
	if [ "$@" = bench-power ]; then \
	  $(MAKE) -s -C .. DESTDIR="$$stage" PREFIX=/usr install; \
	  bin="$$stage/usr/bin"; \
	  install -m755 ../run-nested.sh "$$bin/"; \
	  cp -a "$$stage/usr" "$$stage/rust"; \
	  install -m755 target/release/plume-power "$$stage/rust/bin/"; \
	  python3 -B tests/bench_power.py "$$bin" "$$stage/rust/bin"; \
	  exit 0; \
	fi; \
	$(MAKE) -s DESTDIR="$$stage" PREFIX=/usr install; \
	bin="$$stage/usr/bin"; \
	install -m755 ../run-nested.sh "$$bin/"; \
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
	  python3 -B tests/cli_regression.py "$$bin"; \
	else \
	  "$$bin/run-nested.sh"; \
	fi
