PREFIX ?= /usr
CFLAGS   = -O2 -Wall -Wextra
CXXFLAGS = -std=c++17 -O2 -Wall -Wextra -DWLR_USE_UNSTABLE -fPIC
LIBS     = $(shell pkg-config --cflags --libs gtk4 gtk4-layer-shell-0 wayland-client gio-unix-2.0)
GTK4     = $(shell pkg-config --cflags --libs gtk4 gio-unix-2.0)
VTE      = $(shell pkg-config --cflags --libs 'vte-2.91-gtk4 >= 0.78')
WF_DECOR = $(shell pkg-config --cflags --libs wayfire pangocairo cairo pixman-1 libdrm glesv2)

BINS    = plume-launcher plume-power plume-settings plume-dock plume-audio plume-files \
          plume-net plume-calendar plume-osd plume-desktop plume-image plume-text \
          plume-monitor plume-screenshot-ui plume-clip plume-autostart plume-control plume-terminal
PLUGINS = libplumedecor.so
SCRIPTS = plume-session plume-lock plume-screenshot
PYTHON_TOOLS = plume-services plume-apply-theme plume-pinned plume-ws plume-kbd plume-displays

all: $(BINS) $(PLUGINS)

.PHONY: all install clean check check-nested

check: all
	python3 -B -m unittest discover -s tests -v

check-nested: all
	python3 -B tests/nested.py -v

plume-autostart: plume-autostart.c plume-startup.o
	$(CC) $(CFLAGS) $^ -o $@ $(shell pkg-config --cflags --libs gio-unix-2.0)

plume-startup.o: plume-startup.c plume-startup.h
	$(CC) $(CFLAGS) -c $< -o $@ $(shell pkg-config --cflags gio-unix-2.0)

APPS = plume-settings plume-files plume-image plume-text plume-monitor
POPOVERS = plume-launcher plume-power plume-audio plume-net plume-calendar plume-clip plume-screenshot-ui plume-control

plume-ui.o: plume-ui.c plume-ui.h
	$(CC) $(CFLAGS) -c $< -o $@ $(shell pkg-config --cflags gtk4)

plume-popup.o: plume-popup.c plume-ui.h plume-popup.h
	$(CC) $(CFLAGS) -c $< -o $@ $(shell pkg-config --cflags gtk4 gtk4-layer-shell-0)

$(APPS): %: %.c plume-ui.o
	$(CC) $(CFLAGS) $^ -o $@ $(GTK4) $(LDLIBS) -lm

plume-terminal-settings.o plume-terminal-input.o: %.o: %.c plume-terminal-settings.h plume-terminal-input.h plume-ui.h
	$(CC) $(CFLAGS) -c $< -o $@ $(shell pkg-config --cflags 'vte-2.91-gtk4 >= 0.78')

plume-terminal: plume-terminal.c plume-terminal-settings.o plume-terminal-input.o plume-ui.o
	$(CC) $(CFLAGS) $^ -o $@ $(VTE) -lm

plume-settings: plume-display-settings.o plume-startup.o

plume-files: plume-transfer.o

plume-transfer.o: plume-transfer.c plume-transfer.h
	$(CC) $(CFLAGS) -c $< -o $@ $(shell pkg-config --cflags gio-2.0)

plume-settings plume-net: plume-network.o plume-bluetooth.o
plume-settings plume-net: LDLIBS += $(shell pkg-config --libs libnm)

plume-network.o plume-bluetooth.o: %.o: %.c plume-network.h plume-ui.h
	$(CC) $(CFLAGS) -c $< -o $@ $(shell pkg-config --cflags gtk4 libnm)

plume-settings plume-audio plume-control: plume-mixer.o
plume-settings plume-audio plume-control plume-osd: plume-sound.o plume-brightness.o
plume-settings plume-audio plume-control plume-osd: LDLIBS += $(shell pkg-config --libs libpulse-mainloop-glib)

plume-sound.o: plume-sound.c plume-sound.h
	$(CC) $(CFLAGS) -c $< -o $@ $(shell pkg-config --cflags libpulse-mainloop-glib)

plume-mixer.o plume-brightness.o: %.o: %.c plume-mixer.h plume-sound.h plume-ui.h
	$(CC) $(CFLAGS) -c $< -o $@ $(shell pkg-config --cflags gtk4 libpulse-mainloop-glib)

plume-clip: plume-history.o

plume-history.o: plume-history.c plume-history.h plume-ui.h
	$(CC) $(CFLAGS) -c $< -o $@ $(shell pkg-config --cflags gtk4)

plume-settings plume-calendar: plume-notifications.o

plume-notifications.o: plume-notifications.c plume-notifications.h plume-ui.h
	$(CC) $(CFLAGS) -c $< -o $@ $(shell pkg-config --cflags gtk4)

plume-display-settings.o: plume-display-settings.c plume-display-settings.h plume-ui.h
	$(CC) $(CFLAGS) -c $< -o $@ $(shell pkg-config --cflags gtk4)

$(POPOVERS): %: %.c plume-ui.o plume-popup.o
	$(CC) $(CFLAGS) $^ -o $@ $(LIBS) $(LDLIBS) -lm

plume-dock: plume-dock.c wlr-foreign-toplevel-unstable-v1-protocol.c plume-ui.o wlr-foreign-toplevel-unstable-v1-client-protocol.h
	$(CC) $(CFLAGS) $(filter %.c %.o,$^) -o $@ $(LIBS) -lm

plume-desktop plume-osd: %: %.c plume-ui.o
	$(CC) $(CFLAGS) $^ -o $@ $(LIBS) $(LDLIBS) -lm

libplumedecor.so: plume-decor.cpp plume-anim.hpp
	g++ $(CXXFLAGS) -shared $< -o $@ $(WF_DECOR)

install: all
	install -dm755 $(DESTDIR)$(PREFIX)/bin
	install -m755 $(BINS) $(SCRIPTS) $(DESTDIR)$(PREFIX)/bin/
	install -dm755 $(DESTDIR)$(PREFIX)/lib/plume
	install -m755 $(PYTHON_TOOLS) $(DESTDIR)$(PREFIX)/lib/plume/
	install -m644 plume_runtime.py plume_wayfire.py $(DESTDIR)$(PREFIX)/lib/plume/
	for tool in $(PYTHON_TOOLS); do \
		ln -sf "../lib/plume/$$tool" "$(DESTDIR)$(PREFIX)/bin/$$tool" || exit 1; \
	done
	install -Dm755 libplumedecor.so $(DESTDIR)$(PREFIX)/lib/wayfire/libplumedecor.so
	install -Dm644 share/wayfire/metadata/plumedecor.xml $(DESTDIR)$(PREFIX)/share/wayfire/metadata/plumedecor.xml
	install -dm755 $(DESTDIR)$(PREFIX)/share/plume
	cp -r assets config $(DESTDIR)$(PREFIX)/share/plume/
	install -dm755 $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps
	install -m644 share/icons/hicolor/scalable/apps/plume-*.svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/
	install -dm755 $(DESTDIR)$(PREFIX)/share/themes
	cp -r share/themes/* $(DESTDIR)$(PREFIX)/share/themes/
	install -Dm644 plume.desktop $(DESTDIR)$(PREFIX)/share/wayland-sessions/plume.desktop
	install -Dm644 share/applications/plume-settings.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-settings.desktop
	install -Dm644 share/applications/plume-files.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-files.desktop
	install -Dm644 share/applications/plume-terminal.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-terminal.desktop
	install -Dm644 share/applications/plume-image.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-image.desktop
	install -Dm644 share/applications/plume-text.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-text.desktop
	install -Dm644 share/applications/plume-monitor.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-monitor.desktop
	install -Dm644 config/mimeapps.list $(DESTDIR)$(PREFIX)/share/applications/plume-mimeapps.list
	install -Dm644 config/xdg-desktop-portal/portals.conf $(DESTDIR)$(PREFIX)/share/xdg-desktop-portal/plume-portals.conf

clean:
	rm -f $(BINS) $(PLUGINS) plume-ui.o plume-popup.o plume-display-settings.o plume-notifications.o plume-history.o plume-startup.o \
		plume-network.o plume-bluetooth.o plume-sound.o plume-mixer.o plume-brightness.o plume-terminal-settings.o plume-terminal-input.o plume-transfer.o
