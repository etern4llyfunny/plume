#!/bin/sh
DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
export PLUME_ROOT="${PLUME_ROOT:-$DIR}"
# Isolate D-Bus activation from the host desktop: otherwise applications
# started in nested Plume can reuse host instances and keep their host theme.
if ! command -v dbus-run-session >/dev/null 2>&1; then
  echo 'plume: dbus-run-session is required for a nested session' >&2
  exit 1
fi
export PLUME_PRIVATE_DBUS=1 PLUME_NESTED=1

missing=""
for helper in wayfire mako; do
  if ! command -v "$helper" >/dev/null 2>&1; then
    missing="${missing:+$missing }$helper"
  fi
done
if [ -n "$missing" ]; then
  printf 'plume: внимание, не найдены компоненты сессии: %s\n' "$missing" >&2
  printf 'plume: установите их на хосте: sudo pacman -S --needed %s\n' "$missing" >&2
fi

# plume-session prepares a private GTK configuration in its runtime directory.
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

SESSION_BIN="$DIR/plume-session"
if [ -x "$DIR/rust/target/release/plume-session" ]; then
  SESSION_BIN="$DIR/rust/target/release/plume-session"
fi
exec dbus-run-session -- "$SESSION_BIN"
