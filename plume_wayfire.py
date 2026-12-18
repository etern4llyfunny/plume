"""Generate per-session Wayfire settings without evaluating preference values."""

import configparser
import io
import math
import os
import re
from pathlib import Path

from plume_runtime import ROOT, preferences, write_changed


def number(value, default, low, high):
    try:
        parsed = float(value)
    except (ValueError, TypeError):
        return str(default)
    if not math.isfinite(parsed):
        return str(default)
    return str(round(min(high, max(low, parsed)), 4))


def keyboard():
    # /etc/environment can quote values. It is data, never a shell script.
    defaults = preferences("/etc/environment")
    custom = preferences("keyboard.env")

    def get(name):
        value = custom.get(name) or defaults.get(name, "")
        return value.strip("\"'").replace(" ", "")

    layouts = get("XKB_DEFAULT_LAYOUT")
    options = get("XKB_DEFAULT_OPTIONS")
    if not re.fullmatch(r"[\w-]+(?:,[\w-]+){0,3}", layouts, re.ASCII):
        layouts = "us,ru"
    if not re.fullmatch(r"[\w:-]+(?:,[\w:-]+)*", options, re.ASCII):
        options = "grp:alt_shift_toggle"
    return layouts, options


def input_options():
    mouse = preferences("mouse.ini")
    access = preferences("accessibility.ini")
    layouts, options = keyboard()
    theme = os.environ.get("XCURSOR_THEME", "default")
    if not re.fullmatch(r"[\w.+ -]+", theme) or theme in (".", ".."):
        theme = "default"
    cursor = access.get("cursor_size", "")
    if not re.fullmatch(r"[0-9]{2}", cursor) or not 16 <= int(cursor) <= 64:
        cursor = "24"
    values = {"xkb_layout": layouts, "xkb_options": options,
              "cursor_theme": theme, "cursor_size": cursor}
    for device in ("mouse", "touchpad"):
        key = device + "_cursor_speed"
        values[key] = number(mouse.get(key), 0.0, -1.0, 1.0)
        key = device + "_scroll_speed"
        values[key] = number(mouse.get(key), 1.0, 0.1, 3.0)
    for key, default in (("natural_scroll", "false"), ("tap_to_click", "true"),
                         ("disable_touchpad_while_typing", "true")):
        value = mouse.get(key)
        values[key] = value if value in ("true", "false") else default
    return values, access.get("reduce_motion") == "true"


def load_ini(path):
    cfg = configparser.ConfigParser(interpolation=None, delimiters=("=",))
    cfg.optionxform = str
    cfg.read_string(path.read_text(encoding="utf-8"))
    return cfg


def set_appearance(config, palette):
    def color(key, section):
        value = palette[key]
        if section == "gtkdecor":
            return value + "ff"
        rgb = (int(value[i:i + 2], 16) / 255 for i in (1, 3, 5))
        return " ".join(f"{component:.3f}" for component in rgb) + " 1.000"

    config["core"]["background_color"] = color("base", "core")
    config["scale"]["title_font_size"] = palette["pixels"]
    for section in ("plumedecor", "decoration", "gtkdecor"):
        if section not in config:
            continue
        decor = config[section]
        decor["font"] = palette["family"]
        decor["font_color"] = color("fg", section)
        decor["active_color"] = color("bg", section)
        decor["inactive_color"] = color("base", section)
        if section == "plumedecor":
            decor["font_size"] = palette["pixels"]
            decor["border_color"] = color("border", section)


def configure_wayfire(rt: Path, appearance=None, *, update_input=True):
    """At login and on changes, keep unrelated runtime settings intact."""
    path = rt / "wayfire" / "wayfire.ini"
    template = load_ini(ROOT / "config" / "wayfire" / "wayfire.ini")
    initial = not path.exists()
    if not initial:
        config = load_ini(path)
    else:
        config = template
        decorator = os.environ.get("PLUME_DECORATOR", "plumedecor")
        if decorator in ("decoration", "gtkdecor"):
            config["core"]["plugins"] = config["core"]["plugins"].replace("plumedecor", decorator)
        if decorator == "decoration":
            config["core"]["preferred_decoration_mode"] = "client"
        if decorator != "gtkdecor":
            config.remove_section("gtkdecor")
    if initial or update_input:
        inputs, reduced = input_options()
        config["input"].update(inputs)
        for section in ("animate", "grid", "scale", "expo", "vswitch", "switcher"):
            for key, value in template[section].items():
                if key.endswith("duration") or (section == "switcher" and key == "speed"):
                    config[section][key] = "0ms linear" if reduced else value
    if appearance is not None:
        set_appearance(config, appearance)
    content = io.StringIO()
    config.write(content)
    write_changed(path, content.getvalue())
