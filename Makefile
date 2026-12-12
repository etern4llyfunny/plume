PREFIX ?= /usr
CFLAGS   = -O2 -Wall -Wextra
CXXFLAGS = -std=c++17 -O2 -Wall -Wextra -DWLR_USE_UNSTABLE -fPIC
LIBS     = $(shell pkg-config --cflags --libs gtk4 gtk4-layer-shell-0 wayland-client gio-unix-2.0)
GTK4     = $(shell pkg-config --cflags --libs gtk4)
WF_DECOR = $(shell pkg-config --cflags --libs wayfire pangocairo cairo pixman-1 libdrm)

BINS    = plume-launcher plume-power plume-settings plume-dock plume-audio plume-files \
          plume-net plume-calendar plume-osd plume-desktop plume-image plume-text \
          plume-monitor plume-screenshot-ui plume-clip
PLUGINS = libplumedecor.so
SCRIPTS = plume-session plume-apply-theme plume-lock plume-screenshot plume-pinned plume-ws plume-kbd

all: $(BINS) $(PLUGINS)

.PHONY: all install clean

plume-launcher: plume-launcher.c
	gcc $(CFLAGS) $< -o $@ $(LIBS)

plume-power: plume-power.c
	gcc $(CFLAGS) $< -o $@ $(LIBS)

plume-settings: plume-settings.c
	gcc $(CFLAGS) $< -o $@ $(GTK4)

plume-dock: plume-dock.c wlr-foreign-toplevel-unstable-v1-protocol.c
	gcc $(CFLAGS) plume-dock.c wlr-foreign-toplevel-unstable-v1-protocol.c -o $@ $(LIBS)

plume-audio: plume-audio.c
	gcc $(CFLAGS) $< -o $@ $(LIBS)

plume-files: plume-files.c
	gcc $(CFLAGS) $< -o $@ $(GTK4)

plume-net: plume-net.c
	gcc $(CFLAGS) $< -o $@ $(LIBS)

plume-calendar: plume-calendar.c
	gcc $(CFLAGS) $< -o $@ $(LIBS)

plume-osd: plume-osd.c
	gcc $(CFLAGS) $< -o $@ $(LIBS)

plume-desktop: plume-desktop.c
	gcc $(CFLAGS) $< -o $@ $(LIBS)

plume-screenshot-ui: plume-screenshot-ui.c
	gcc $(CFLAGS) $< -o $@ $(LIBS)

plume-clip: plume-clip.c
	gcc $(CFLAGS) $< -o $@ $(LIBS)

plume-image: plume-image.c
	gcc $(CFLAGS) $< -o $@ $(GTK4)

plume-text: plume-text.c
	gcc $(CFLAGS) $< -o $@ $(GTK4)

plume-monitor: plume-monitor.c
	gcc $(CFLAGS) $< -o $@ $(GTK4) -lm

libplumedecor.so: plume-decor.cpp
	g++ $(CXXFLAGS) -shared $< -o $@ $(WF_DECOR)

install: all
	install -dm755 $(DESTDIR)$(PREFIX)/bin
	install -m755 $(BINS) $(SCRIPTS) $(DESTDIR)$(PREFIX)/bin/
	install -Dm755 libplumedecor.so $(DESTDIR)$(PREFIX)/lib/wayfire/libplumedecor.so
	install -Dm644 share/wayfire/metadata/plumedecor.xml $(DESTDIR)$(PREFIX)/share/wayfire/metadata/plumedecor.xml
	install -dm755 $(DESTDIR)$(PREFIX)/share/plume
	cp -r assets config $(DESTDIR)$(PREFIX)/share/plume/
	install -dm755 $(DESTDIR)$(PREFIX)/share/themes
	cp -r share/themes/* $(DESTDIR)$(PREFIX)/share/themes/
	install -Dm644 plume.desktop $(DESTDIR)$(PREFIX)/share/wayland-sessions/plume.desktop
	install -Dm644 share/applications/plume-settings.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-settings.desktop
	install -Dm644 share/applications/plume-files.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-files.desktop
	install -Dm644 share/applications/plume-image.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-image.desktop
	install -Dm644 share/applications/plume-text.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-text.desktop
	install -Dm644 share/applications/plume-monitor.desktop $(DESTDIR)$(PREFIX)/share/applications/plume-monitor.desktop
	install -Dm644 config/mimeapps.list $(DESTDIR)$(PREFIX)/share/applications/mimeapps.list

clean:
	rm -f $(BINS) $(PLUGINS)
