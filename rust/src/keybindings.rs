//! Editable Wayfire keyboard shortcut definitions, persistence, and formatting.

use crate::runtime::config_dir;
use std::{collections::HashMap, fs};

#[derive(Clone, Copy, Debug)]
pub struct ShortcutDef {
    pub id: &'static str,
    pub section: &'static str,
    pub key: &'static str,
    pub label: &'static str,
    pub default_binding: &'static str,
}

pub const SHORTCUTS: &[ShortcutDef] = &[
    ShortcutDef { id: "launcher", section: "command", key: "binding_launcher", label: "Меню приложений", default_binding: "<super> KEY_D" },
    ShortcutDef { id: "control", section: "command", key: "binding_control", label: "Быстрые настройки", default_binding: "<super> KEY_A" },
    ShortcutDef { id: "notifications", section: "command", key: "binding_notifications", label: "Календарь и уведомления", default_binding: "<super> KEY_N" },
    ShortcutDef { id: "clipboard", section: "command", key: "binding_clipboard", label: "История буфера обмена", default_binding: "<super> KEY_V" },
    ShortcutDef { id: "settings", section: "command", key: "binding_settings", label: "Настройки", default_binding: "<super> KEY_I" },
    ShortcutDef { id: "files", section: "command", key: "binding_files", label: "Файлы", default_binding: "<super> KEY_E" },
    ShortcutDef { id: "terminal", section: "command", key: "binding_terminal", label: "Терминал", default_binding: "<super> KEY_ENTER" },
    ShortcutDef { id: "monitor", section: "command", key: "binding_monitor", label: "Системный монитор", default_binding: "<ctrl> <shift> KEY_ESC" },
    ShortcutDef { id: "lock", section: "command", key: "binding_lock", label: "Заблокировать экран", default_binding: "<super> KEY_L" },
    ShortcutDef { id: "shot_full", section: "command", key: "binding_shot_full", label: "Меню снимка экрана", default_binding: "KEY_SYSRQ" },
    ShortcutDef { id: "shot_area", section: "command", key: "binding_shot_area", label: "Снимок области", default_binding: "<shift> KEY_SYSRQ" },
    ShortcutDef { id: "kill_window", section: "command", key: "binding_kill_window", label: "Принудительно закрыть окно", default_binding: "<super> <shift> KEY_Q" },
    ShortcutDef { id: "close_view", section: "core", key: "close_top_view", label: "Закрыть окно", default_binding: "<super> KEY_Q | <alt> KEY_F4" },
    ShortcutDef { id: "scale", section: "scale", key: "toggle", label: "Обзор окон", default_binding: "<super> KEY_TAB" },
    ShortcutDef { id: "scale_all", section: "scale", key: "toggle_all", label: "Окна на всех столах", default_binding: "<super> <shift> KEY_TAB" },
    ShortcutDef { id: "expo", section: "expo", key: "toggle", label: "Обзор рабочих столов", default_binding: "<super> KEY_W" },
    ShortcutDef { id: "maximize", section: "wm-actions", key: "toggle_maximize", label: "Развернуть окно", default_binding: "<super> KEY_M" },
    ShortcutDef { id: "minimize", section: "wm-actions", key: "minimize", label: "Свернуть в док", default_binding: "<super> KEY_H" },
    ShortcutDef { id: "showdesktop", section: "wm-actions", key: "toggle_showdesktop", label: "Показать рабочий стол", default_binding: "<super> <shift> KEY_D" },
    ShortcutDef { id: "fullscreen", section: "wm-actions", key: "toggle_fullscreen", label: "На весь экран", default_binding: "<super> KEY_F" },
    ShortcutDef { id: "always_on_top", section: "wm-actions", key: "toggle_always_on_top", label: "Поверх всех окон", default_binding: "<super> <shift> KEY_T" },
    ShortcutDef { id: "grid_left", section: "grid", key: "slot_l", label: "Прижать окно влево", default_binding: "<super> KEY_LEFT" },
    ShortcutDef { id: "grid_right", section: "grid", key: "slot_r", label: "Прижать окно вправо", default_binding: "<super> KEY_RIGHT" },
    ShortcutDef { id: "grid_max", section: "grid", key: "slot_c", label: "Развернуть по сетке", default_binding: "<super> KEY_UP" },
    ShortcutDef { id: "grid_tl", section: "grid", key: "slot_tl", label: "Четверть экрана: верх-лево", default_binding: "<super> <alt> KEY_Q" },
    ShortcutDef { id: "grid_tr", section: "grid", key: "slot_tr", label: "Четверть экрана: верх-право", default_binding: "<super> <alt> KEY_E" },
    ShortcutDef { id: "grid_bl", section: "grid", key: "slot_bl", label: "Четверть экрана: низ-лево", default_binding: "<super> <alt> KEY_Z" },
    ShortcutDef { id: "grid_br", section: "grid", key: "slot_br", label: "Четверть экрана: низ-право", default_binding: "<super> <alt> KEY_C" },
    ShortcutDef { id: "grid_restore", section: "grid", key: "restore", label: "Восстановить размер окна", default_binding: "<super> KEY_DOWN" },
    ShortcutDef { id: "ws_left", section: "vswitch", key: "binding_left", label: "Предыдущий рабочий стол", default_binding: "<ctrl> <super> KEY_LEFT" },
    ShortcutDef { id: "ws_right", section: "vswitch", key: "binding_right", label: "Следующий рабочий стол", default_binding: "<ctrl> <super> KEY_RIGHT" },
    ShortcutDef { id: "ws_win_left", section: "vswitch", key: "with_win_left", label: "Окно на предыдущий стол", default_binding: "<ctrl> <super> <shift> KEY_LEFT" },
    ShortcutDef { id: "ws_win_right", section: "vswitch", key: "with_win_right", label: "Окно на следующий стол", default_binding: "<ctrl> <super> <shift> KEY_RIGHT" },
    ShortcutDef { id: "ws_1", section: "vswitch", key: "binding_1", label: "Рабочий стол 1", default_binding: "<super> KEY_1" },
    ShortcutDef { id: "ws_2", section: "vswitch", key: "binding_2", label: "Рабочий стол 2", default_binding: "<super> KEY_2" },
    ShortcutDef { id: "ws_3", section: "vswitch", key: "binding_3", label: "Рабочий стол 3", default_binding: "<super> KEY_3" },
    ShortcutDef { id: "ws_4", section: "vswitch", key: "binding_4", label: "Рабочий стол 4", default_binding: "<super> KEY_4" },
    ShortcutDef { id: "ws_5", section: "vswitch", key: "binding_5", label: "Рабочий стол 5", default_binding: "<super> KEY_5" },
];

pub fn sanitize_binding(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return None;
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || matches!(c, '=' | '[' | ']' | ';'))
    {
        return None;
    }
    if !trimmed.contains("KEY_") && !trimmed.contains("BTN_") {
        return None;
    }
    Some(trimmed.to_owned())
}

pub fn parse_keybindings_ini(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let id = k.trim();
        if SHORTCUTS.iter().any(|d| d.id == id)
            && let Some(clean) = sanitize_binding(v)
        {
            map.insert(id.to_owned(), clean);
        }
    }
    map
}

pub fn load_overrides() -> HashMap<String, String> {
    let path = config_dir().join("keybindings.ini");
    fs::read_to_string(path)
        .map(|raw| parse_keybindings_ini(&raw))
        .unwrap_or_default()
}

pub fn save_overrides(overrides: &HashMap<String, String>) -> Result<(), String> {
    let mut out = String::new();
    for def in SHORTCUTS {
        if let Some(val) = overrides.get(def.id)
            && let Some(clean) = sanitize_binding(val)
            && clean != def.default_binding
        {
            out.push_str(&format!("{}={clean}\n", def.id));
        }
    }
    let path = config_dir().join("keybindings.ini");
    if out.is_empty() {
        return match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        };
    }
    crate::runtime::write_changed(&path, &out)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn effective_binding(def: &ShortcutDef, overrides: &HashMap<String, String>) -> String {
    overrides
        .get(def.id)
        .cloned()
        .unwrap_or_else(|| def.default_binding.to_owned())
}

fn format_single(binding: &str) -> String {
    let mut parts = Vec::new();
    for token in binding.split_whitespace() {
        let label = match token {
            "<super>" => "Super".to_owned(),
            "<ctrl>" => "Ctrl".to_owned(),
            "<alt>" => "Alt".to_owned(),
            "<shift>" => "Shift".to_owned(),
            "KEY_ENTER" => "Enter".to_owned(),
            "KEY_KPENTER" => "Num Enter".to_owned(),
            "KEY_ESC" => "Esc".to_owned(),
            "KEY_TAB" => "Tab".to_owned(),
            "KEY_SPACE" => "Пробел".to_owned(),
            "KEY_BACKSPACE" => "Backspace".to_owned(),
            "KEY_DELETE" => "Delete".to_owned(),
            "KEY_SYSRQ" => "Print".to_owned(),
            "KEY_LEFT" => "←".to_owned(),
            "KEY_RIGHT" => "→".to_owned(),
            "KEY_UP" => "↑".to_owned(),
            "KEY_DOWN" => "↓".to_owned(),
            other => {
                if let Some(k) = other.strip_prefix("KEY_") {
                    k.to_owned()
                } else {
                    other.to_owned()
                }
            }
        };
        parts.push(label);
    }
    parts.join(" + ")
}

pub fn format_binding(raw: &str) -> String {
    raw.split('|')
        .map(|part| format_single(part.trim()))
        .collect::<Vec<_>>()
        .join("  или  ")
}

fn format_mods_and_key(
    key: &str,
    ctrl: bool,
    alt: bool,
    shift: bool,
    super_k: bool,
) -> Option<String> {
    let mut mods = Vec::new();
    if ctrl {
        mods.push("<ctrl>");
    }
    if alt {
        mods.push("<alt>");
    }
    if super_k {
        mods.push("<super>");
    }
    if shift {
        mods.push("<shift>");
    }
    let is_fkey = key
        .strip_prefix("KEY_F")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if mods.is_empty() && key != "KEY_SYSRQ" && !is_fkey {
        // Avoid stealing plain typing keys.
        return None;
    }
    mods.push(key);
    Some(mods.join(" "))
}

/// Map a Wayland/XKB hardware keycode (evdev + 8) to a Wayfire `KEY_*` name,
/// independent of the active keyboard layout (e.g. Cyrillic).
pub fn evdev_keycode_to_wayfire(
    keycode: u32,
    key_name: Option<&str>,
    ctrl: bool,
    alt: bool,
    shift: bool,
    super_k: bool,
) -> Option<String> {
    if keycode >= 8 {
        let evdev = keycode - 8;
        let mapped = match evdev {
            1 => Some("KEY_ESC"),
            2 => Some("KEY_1"),
            3 => Some("KEY_2"),
            4 => Some("KEY_3"),
            5 => Some("KEY_4"),
            6 => Some("KEY_5"),
            7 => Some("KEY_6"),
            8 => Some("KEY_7"),
            9 => Some("KEY_8"),
            10 => Some("KEY_9"),
            11 => Some("KEY_0"),
            12 => Some("KEY_MINUS"),
            13 => Some("KEY_EQUAL"),
            14 => Some("KEY_BACKSPACE"),
            15 => Some("KEY_TAB"),
            16 => Some("KEY_Q"),
            17 => Some("KEY_W"),
            18 => Some("KEY_E"),
            19 => Some("KEY_R"),
            20 => Some("KEY_T"),
            21 => Some("KEY_Y"),
            22 => Some("KEY_U"),
            23 => Some("KEY_I"),
            24 => Some("KEY_O"),
            25 => Some("KEY_P"),
            26 => Some("KEY_LEFTBRACE"),
            27 => Some("KEY_RIGHTBRACE"),
            28 => Some("KEY_ENTER"),
            96 => Some("KEY_KPENTER"),
            30 => Some("KEY_A"),
            31 => Some("KEY_S"),
            32 => Some("KEY_D"),
            33 => Some("KEY_F"),
            34 => Some("KEY_G"),
            35 => Some("KEY_H"),
            36 => Some("KEY_J"),
            37 => Some("KEY_K"),
            38 => Some("KEY_L"),
            39 => Some("KEY_SEMICOLON"),
            40 => Some("KEY_APOSTROPHE"),
            41 => Some("KEY_GRAVE"),
            43 => Some("KEY_BACKSLASH"),
            44 => Some("KEY_Z"),
            45 => Some("KEY_X"),
            46 => Some("KEY_C"),
            47 => Some("KEY_V"),
            48 => Some("KEY_B"),
            49 => Some("KEY_N"),
            50 => Some("KEY_M"),
            51 => Some("KEY_COMMA"),
            52 => Some("KEY_DOT"),
            53 => Some("KEY_SLASH"),
            57 => Some("KEY_SPACE"),
            59 => Some("KEY_F1"),
            60 => Some("KEY_F2"),
            61 => Some("KEY_F3"),
            62 => Some("KEY_F4"),
            63 => Some("KEY_F5"),
            64 => Some("KEY_F6"),
            65 => Some("KEY_F7"),
            66 => Some("KEY_F8"),
            67 => Some("KEY_F9"),
            68 => Some("KEY_F10"),
            87 => Some("KEY_F11"),
            88 => Some("KEY_F12"),
            99 => Some("KEY_SYSRQ"),
            102 => Some("KEY_HOME"),
            103 => Some("KEY_UP"),
            104 => Some("KEY_PAGEUP"),
            105 => Some("KEY_LEFT"),
            106 => Some("KEY_RIGHT"),
            107 => Some("KEY_END"),
            108 => Some("KEY_DOWN"),
            109 => Some("KEY_PAGEDOWN"),
            110 => Some("KEY_INSERT"),
            111 => Some("KEY_DELETE"),
            // Ignore bare modifiers.
            29 | 42 | 54 | 56 | 58 | 69 | 97 | 100 | 125 | 126 => return None,
            _ => None,
        };
        if let Some(key) = mapped {
            return format_mods_and_key(key, ctrl, alt, shift, super_k);
        }
    }
    key_name.and_then(|name| gdk_key_to_wayfire(name, ctrl, alt, shift, super_k))
}

/// Convert a GTK key event into Wayfire `<mod> KEY_NAME` syntax, ignoring bare modifiers.
pub fn gdk_key_to_wayfire(key_name: &str, ctrl: bool, alt: bool, shift: bool, super_k: bool) -> Option<String> {
    let key = match key_name {
        "Control_L" | "Control_R" | "Alt_L" | "Alt_R" | "Shift_L" | "Shift_R" | "Super_L"
        | "Super_R" | "Meta_L" | "Meta_R" | "ISO_Level3_Shift" | "Caps_Lock" | "Num_Lock" => {
            return None;
        }
        "Return" => "KEY_ENTER".to_owned(),
        "KP_Enter" => "KEY_KPENTER".to_owned(),
        "Escape" => "KEY_ESC".to_owned(),
        "Tab" | "ISO_Left_Tab" => "KEY_TAB".to_owned(),
        "space" => "KEY_SPACE".to_owned(),
        "BackSpace" => "KEY_BACKSPACE".to_owned(),
        "Delete" => "KEY_DELETE".to_owned(),
        "Insert" => "KEY_INSERT".to_owned(),
        "Home" => "KEY_HOME".to_owned(),
        "End" => "KEY_END".to_owned(),
        "Page_Up" => "KEY_PAGEUP".to_owned(),
        "Page_Down" => "KEY_PAGEDOWN".to_owned(),
        "Print" | "Sys_Req" => "KEY_SYSRQ".to_owned(),
        "Left" => "KEY_LEFT".to_owned(),
        "Right" => "KEY_RIGHT".to_owned(),
        "Up" => "KEY_UP".to_owned(),
        "Down" => "KEY_DOWN".to_owned(),
        "minus" => "KEY_MINUS".to_owned(),
        "equal" => "KEY_EQUAL".to_owned(),
        "comma" => "KEY_COMMA".to_owned(),
        "period" => "KEY_DOT".to_owned(),
        "slash" => "KEY_SLASH".to_owned(),
        "semicolon" => "KEY_SEMICOLON".to_owned(),
        "apostrophe" => "KEY_APOSTROPHE".to_owned(),
        "grave" => "KEY_GRAVE".to_owned(),
        "bracketleft" => "KEY_LEFTBRACE".to_owned(),
        "bracketright" => "KEY_RIGHTBRACE".to_owned(),
        "backslash" => "KEY_BACKSLASH".to_owned(),
        other if other.len() == 1 && other.as_bytes()[0].is_ascii_alphanumeric() => {
            format!("KEY_{}", other.to_ascii_uppercase())
        }
        other
            if other
                .strip_prefix('F')
                .is_some_and(|n| {
                    !n.is_empty()
                        && !n.starts_with('0')
                        && n.bytes().all(|b| b.is_ascii_digit())
                        && n.parse::<u8>().is_ok_and(|v| (1..=12).contains(&v))
                }) =>
        {
            format!("KEY_{other}")
        }
        _ => return None,
    };

    format_mods_and_key(&key, ctrl, alt, shift, super_k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_validation_and_formatting() {
        let parsed = parse_keybindings_ini(
            "launcher=<super> KEY_SPACE\nunknown=<super> KEY_X\nfiles=not_a_key\nlock=<ctrl> <alt> KEY_L\n",
        );
        assert_eq!(parsed.get("launcher").map(String::as_str), Some("<super> KEY_SPACE"));
        assert_eq!(parsed.get("lock").map(String::as_str), Some("<ctrl> <alt> KEY_L"));
        assert!(!parsed.contains_key("unknown"));
        assert!(!parsed.contains_key("files"));

        assert_eq!(format_binding("<super> KEY_ENTER"), "Super + Enter");
        assert_eq!(
            format_binding("<super> KEY_Q | <alt> KEY_F4"),
            "Super + Q  или  Alt + F4"
        );
        assert_eq!(
            gdk_key_to_wayfire("d", false, false, false, true).as_deref(),
            Some("<super> KEY_D")
        );
        assert_eq!(
            gdk_key_to_wayfire("Shift_L", false, false, true, false),
            None
        );
        assert_eq!(gdk_key_to_wayfire("a", false, false, false, false), None);
        assert_eq!(gdk_key_to_wayfire("Print", false, false, false, false).as_deref(), Some("KEY_SYSRQ"));
        assert_eq!(gdk_key_to_wayfire("KP_Enter", false, false, false, true).as_deref(), Some("<super> KEY_KPENTER"));
        assert_eq!(format_binding("<super> KEY_KPENTER"), "Super + Num Enter");
        assert_eq!(gdk_key_to_wayfire("F01", false, false, false, false), None);
        assert_eq!(gdk_key_to_wayfire("F+1", false, false, false, false), None);
    }
}
