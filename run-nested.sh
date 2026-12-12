#!/bin/sh
DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
export PLUME_ROOT="$DIR"
# Isolate D-Bus activation from the host desktop: otherwise applications
# started in nested Plume can reuse host instances and keep their host theme.
if ! command -v dbus-run-session >/dev/null 2>&1; then
  echo 'plume: dbus-run-session is required for a nested session' >&2
  exit 1
fi
export PLUME_PRIVATE_DBUS=1

missing=""
for helper in waybar swaybg mako; do
  if ! command -v "$helper" >/dev/null 2>&1; then
    missing="${missing:+$missing }$helper"
  fi
done
if [ -n "$missing" ]; then
  printf 'plume: внимание, не найдены компоненты сессии: %s\n' "$missing" >&2
  printf 'plume: установи их на хосте: sudo pacman -S --needed %s\n' "$missing" >&2
fi

# Isolate GTK3/GTK4 user CSS from the host desktop while keeping Plume settings,
# XDG user directories, MIME defaults, and bookmarks pointing to the real home.
HOST_CFG="${XDG_CONFIG_HOME:-$HOME/.config}"
mkdir -p "$HOST_CFG/plume"
NESTED_CFG="$(mktemp -d "${XDG_RUNTIME_DIR:-/tmp}/plume-nested-cfg.XXXXXX")"
mkdir -p "$NESTED_CFG/gtk-3.0" "$NESTED_CFG/gtk-4.0"
ln -sfn "$HOST_CFG/plume" "$NESTED_CFG/plume"
for item in user-dirs.dirs user-dirs.locale mimeapps.list; do
  if [ -e "$HOST_CFG/$item" ]; then
    ln -sfn "$HOST_CFG/$item" "$NESTED_CFG/$item"
  fi
done
if [ -e "$HOST_CFG/gtk-3.0/bookmarks" ]; then
  ln -sfn "$HOST_CFG/gtk-3.0/bookmarks" "$NESTED_CFG/gtk-3.0/bookmarks"
fi
export PLUME_NESTED_CFG="$NESTED_CFG"
export XDG_CONFIG_HOME="$NESTED_CFG"
export GSK_RENDERER="${GSK_RENDERER:-cairo}"

niri_nested_windows() {
  windows="$(niri msg --json windows 2>/dev/null)" || return 1
  printf '%s\n' "$windows" | python3 -c '
import json
import sys

try:
    windows = json.load(sys.stdin)
except ValueError:
    sys.exit(1)
print(" ".join(str(window["id"]) for window in windows
    if window.get("app_id") == "wlroots"))
'
}

if [ -n "${NIRI_SOCKET:-}" ] && command -v niri >/dev/null 2>&1 &&
   command -v python3 >/dev/null 2>&1 &&
   existing="$(niri_nested_windows)"; then
  (
    tries=0
    while [ "$tries" -lt 50 ]; do
      current="$(niri_nested_windows)" || break
      for id in $current; do
        case " $existing " in
          *" $id "*) ;;
          *)
            niri msg action fullscreen-window --id "$id" >/dev/null 2>&1
            exit
            ;;
        esac
      done
      tries=$((tries + 1))
      sleep 0.1
    done
  ) &
fi

exec dbus-run-session -- "$DIR/plume-session"
