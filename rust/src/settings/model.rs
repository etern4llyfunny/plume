use gtk::glib;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub struct LayoutDef {
    pub code: &'static str,
    pub name: &'static str,
}

pub const ALL_LAYOUTS: &[LayoutDef] = &[
    LayoutDef { code: "us", name: "Английская (US)" },
    LayoutDef { code: "ru", name: "Русская (RU)" },
    LayoutDef { code: "de", name: "Немецкая (DE)" },
    LayoutDef { code: "fr", name: "Французская (FR)" },
    LayoutDef { code: "es", name: "Испанская (ES)" },
    LayoutDef { code: "it", name: "Итальянская (IT)" },
    LayoutDef { code: "pl", name: "Польская (PL)" },
    LayoutDef { code: "ee", name: "Эстонская (EE)" },
    LayoutDef { code: "fi", name: "Финская (FI)" },
    LayoutDef { code: "by", name: "Белорусская (BY)" },
    LayoutDef { code: "kz", name: "Казахская (KZ)" },
    LayoutDef { code: "tr", name: "Турецкая (TR)" },
    LayoutDef { code: "gb", name: "Английская (UK)" },
];

pub const TOGGLE_IDS: &[&str] = &[
    "grp:alt_shift_toggle",
    "grp:win_space_toggle",
    "grp:ctrl_shift_toggle",
    "grp:caps_toggle",
];

pub const TOGGLE_LABELS: &[&str] = &[
    "Alt + Shift",
    "Super + Пробел",
    "Ctrl + Shift",
    "Caps Lock",
];

pub const ACCENT_PRESETS: &[&str] = &[
    "#2f7fe6", "#5a8dee", "#22b573", "#e59a24", "#e04f3e", "#8b5cf6",
];

pub const ACCENT_NAMES: &[&str] = &[
    "Синий",
    "Голубой",
    "Зелёный",
    "Янтарный",
    "Красный",
    "Фиолетовый",
];

pub struct BuiltinProfile {
    pub name: &'static str,
    pub mode: &'static str,
    pub accent: &'static str,
    pub wallpaper: Option<&'static str>,
    pub logo: Option<&'static str>,
    pub panel_preset: Option<&'static str>,
    pub win_shape: Option<&'static str>,
    pub win_radius: Option<i64>,
    pub win_active_opacity: Option<i64>,
    pub win_inactive_opacity: Option<i64>,
}

pub const BUILTIN_PROFILES: &[BuiltinProfile] = &[
    BuiltinProfile {
        name: "Plume Graphite",
        mode: "dark",
        accent: "#2f7fe6",
        wallpaper: None,
        logo: None,
        panel_preset: None,
        win_shape: None,
        win_radius: None,
        win_active_opacity: None,
        win_inactive_opacity: None,
    },
    BuiltinProfile {
        name: "Plume Light",
        mode: "light",
        accent: "#2f7fe6",
        wallpaper: None,
        logo: None,
        panel_preset: None,
        win_shape: None,
        win_radius: None,
        win_active_opacity: None,
        win_inactive_opacity: None,
    },
    BuiltinProfile {
        name: "Midnight",
        mode: "dark",
        accent: "#5a8dee",
        wallpaper: None,
        logo: None,
        panel_preset: None,
        win_shape: None,
        win_radius: None,
        win_active_opacity: None,
        win_inactive_opacity: None,
    },
    BuiltinProfile {
        name: "Emerald",
        mode: "dark",
        accent: "#22b573",
        wallpaper: None,
        logo: None,
        panel_preset: None,
        win_shape: None,
        win_radius: None,
        win_active_opacity: None,
        win_inactive_opacity: None,
    },
    BuiltinProfile {
        name: "Amethyst",
        mode: "purple",
        accent: "#8b5cf6",
        wallpaper: Some("flight-purple.png"),
        logo: None,
        panel_preset: Some("floating"),
        win_shape: Some("rounded"),
        win_radius: Some(14),
        win_active_opacity: Some(96),
        win_inactive_opacity: Some(92),
    },
    BuiltinProfile {
        name: "Ouvert Linux",
        mode: "dark",
        accent: "#2e9ff0",
        wallpaper: Some("ouvert.png"),
        logo: Some("ouvert"),
        panel_preset: None,
        win_shape: None,
        win_radius: None,
        win_active_opacity: None,
        win_inactive_opacity: None,
    },
];

pub struct DefaultAppGroup {
    pub title: &'static str,
    pub types: &'static [&'static str],
}

pub const DEFAULT_APPS: &[DefaultAppGroup] = &[
    DefaultAppGroup {
        title: "Веб-браузер",
        types: &["x-scheme-handler/https", "x-scheme-handler/http", "text/html"],
    },
    DefaultAppGroup {
        title: "Почта",
        types: &["x-scheme-handler/mailto"],
    },
    DefaultAppGroup {
        title: "Папки",
        types: &["inode/directory"],
    },
    DefaultAppGroup {
        title: "Текстовые файлы",
        types: &["text/plain"],
    },
    DefaultAppGroup {
        title: "Изображения",
        types: &["image/png", "image/jpeg", "image/webp", "image/gif", "image/bmp"],
    },
    DefaultAppGroup {
        title: "Документы PDF",
        types: &["application/pdf"],
    },
];

pub const WALLPAPER_FILES: &[&str] = &[
    "flight-dark.png",
    "flight-light.png",
    "flight-emerald.png",
    "flight-purple.png",
    "wall-liquid-glass-dark.png",
    "wall-liquid-glass-light.png",
    "wall-apple-classic-dark.png",
    "wall-apple-classic-light.png",
    "wall-material-you-dark.png",
    "wall-material-you-light.png",
    "wall-one-ui-dark.png",
    "wall-one-ui-light.png",
    "wall-nothing-dark.png",
    "wall-nothing-light.png",
    "wall-fluent-dark.png",
    "wall-fluent-light.png",
    "wallpaper.png",
    "wallpaper-light.png",
    "ouvert.png",
];

pub const WALLPAPER_TITLES: &[&str] = &[
    "Перо · ночь",
    "Перо · день",
    "Перо · изумруд",
    "Перо · фиолетовый",
    "Liquid Glass · ночь",
    "Liquid Glass · день",
    "Apple Classic · ночь",
    "Apple Classic · день",
    "Material You · ночь",
    "Material You · день",
    "One UI 7 · ночь",
    "One UI 7 · день",
    "Nothing OS · ночь",
    "Nothing OS · день",
    "Fluent 2 · ночь",
    "Fluent 2 · день",
    "Классика · ночь",
    "Классика · день",
    "Ouvert Linux",
];

pub const POWER_PROFILES: &[&str] = &["power-saver", "balanced", "performance"];
pub const POWER_PROFILE_LABELS: &[&str] = &["Экономия", "Баланс", "Производительность"];
pub const WELLBEING_INTERVALS: &[u32] = &[20, 30, 45, 60];
pub const PRIVACY_DELAYS: &[u32] = &[60, 300, 600, 900, 1800];

pub fn config_dir() -> PathBuf {
    let dir = glib::user_config_dir().join("plume");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn themes_dir() -> PathBuf {
    let dir = config_dir().join("themes");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn layout_display_name(code: &str) -> &str {
    ALL_LAYOUTS
        .iter()
        .find(|def| def.code == code)
        .map_or(code, |def| def.name)
}

pub fn clamp_byte(v: f64) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

pub fn load_theme_state() -> (String, String, String) {
    let mode = plume::theme_mode();
    let raw_accent = plume::pref(c"theme.ini", c"accent", c"#2f7fe6");
    let accent = if plume::valid_color(&raw_accent) {
        raw_accent
    } else {
        "#2f7fe6".to_owned()
    };
    let tint = plume::theme_tint();
    (mode, accent, tint)
}

pub fn load_theme_style() -> String {
    plume::theme_style()
}

pub fn load_dynamic_wallpaper() -> bool {
    plume::theme_dynamic_wallpaper()
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct ProfileData {
    pub name: Option<String>,
    pub style: Option<String>,
    pub dynamic_wallpaper: Option<bool>,
    pub mode: Option<String>,
    pub accent: Option<String>,
    pub tint: Option<String>,
    pub wallpaper: Option<String>,
    pub logo: Option<String>,
    pub logo_file: Option<String>,
    pub panel_kv: Vec<(String, String)>,
    pub windows_kv: Vec<(String, String)>,
}

pub fn parse_profile_ini(content: &str) -> ProfileData {
    let mut out = ProfileData::default();
    let mut section = "";
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = match sec.trim() {
                "panel" => "panel",
                "windows" => "windows",
                _ => "other",
            };
            continue;
        }
        let Some((k, v)) = raw.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        match section {
            "panel" => {
                if !key.is_empty() {
                    out.panel_kv.push((key.to_owned(), val.to_owned()));
                }
            }
            "windows" => {
                if !key.is_empty() {
                    out.windows_kv.push((key.to_owned(), val.to_owned()));
                }
            }
            "" => match key {
                "name" if !val.is_empty() => out.name = Some(val.to_owned()),
                "style" => out.style = Some(plume::style::normalize_style(Some(val)).to_owned()),
                "dynamic_wallpaper" => out.dynamic_wallpaper = Some(val != "false"),
                "mode" if matches!(val, "light" | "dark" | "purple" | "custom") => {
                    out.mode = Some(val.to_owned());
                }
                "accent" if is_valid_hex_color(val) => out.accent = Some(val.to_owned()),
                "tint" if is_valid_hex_color(val) => out.tint = Some(val.to_owned()),
                "wallpaper" => out.wallpaper = Some(val.to_owned()),
                "logo" if !val.is_empty() => out.logo = Some(val.to_owned()),
                "logo_file" if !val.is_empty() => out.logo_file = Some(val.to_owned()),
                _ => {}
            },
            _ => {}
        }
    }
    out
}

pub fn is_valid_hex_color(hex: &str) -> bool {
    let bytes = hex.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

/// Match `plume_wayfire.keyboard()`: the last assignment in each file wins,
/// and the user's file overrides `/etc/environment`.
pub fn parse_env_for_kbd(content: &str, out_layout: &mut Option<String>, out_opts: &mut Option<String>) {
    let parsed = plume::runtime::parse_env_text(content);
    if out_layout.is_none()
        && let Some(v) = parsed.get("XKB_DEFAULT_LAYOUT").filter(|s| !s.is_empty())
    {
        *out_layout = Some(v.clone());
    }
    if out_opts.is_none()
        && let Some(v) = parsed.get("XKB_DEFAULT_OPTIONS").filter(|s| !s.is_empty())
    {
        *out_opts = Some(v.clone());
    }
}

pub fn parse_keyboard_selection(
    raw_layouts: Option<&str>,
    raw_opts: Option<&str>,
) -> (Vec<String>, usize) {
    let src = raw_layouts.filter(|s| !s.is_empty()).unwrap_or("us,ru");
    let mut layouts = Vec::new();
    for part in src.split(',') {
        let code = part.trim();
        if layouts.len() < 4 && !code.is_empty() && !layouts.iter().any(|item| item == code) {
            layouts.push(code.to_owned());
        }
    }
    if layouts.is_empty() {
        layouts.push("us".to_owned());
    }
    let toggle_idx = raw_opts
        .and_then(|opts| {
            opts.split(',')
                .map(str::trim)
                .find_map(|tok| TOGGLE_IDS.iter().position(|id| *id == tok))
        })
        .unwrap_or(0);
    (layouts, toggle_idx)
}

pub fn safe_desktop_filename(prefix: &str, value: &str) -> String {
    let raw = if value.is_empty() { "application" } else { value };
    let safe: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    if safe.ends_with(".desktop") {
        format!("{prefix}-{safe}")
    } else {
        format!("{prefix}-{safe}.desktop")
    }
}

pub fn parse_power_profiles(output: &str) -> ([bool; 3], Option<usize>) {
    let mut supported = [false; 3];
    let mut current = None;
    for raw in output.lines() {
        let mut line = raw.trim();
        let active = line.starts_with('*');
        if active {
            line = line[1..].trim();
        }
        let Some(name) = line.strip_suffix(':') else {
            continue;
        };
        if let Some(idx) = POWER_PROFILES.iter().position(|p| *p == name) {
            supported[idx] = true;
            if active {
                current = Some(idx);
            }
        }
    }
    (supported, current)
}

pub fn parse_workspace_index(output: &str) -> Option<usize> {
    let bytes = output.as_bytes();
    if bytes.len() == 1 && (b'1'..=b'5').contains(&bytes[0]) {
        Some((bytes[0] - b'1') as usize)
    } else {
        None
    }
}

pub fn read_battery_status() -> String {
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return "Данные батареи недоступны".to_owned();
    };
    for entry in entries.flatten() {
        let base = entry.path();
        let Ok(kind) = fs::read_to_string(base.join("type")) else {
            continue;
        };
        if kind.trim() != "Battery" {
            continue;
        }
        if fs::read_to_string(base.join("scope"))
            .ok()
            .is_some_and(|s| s.trim() == "Device")
        {
            continue;
        }
        let capacity = fs::read_to_string(base.join("capacity"))
            .map(|s| s.trim().to_owned())
            .unwrap_or_else(|_| "?".to_owned());
        let status = fs::read_to_string(base.join("status"))
            .map(|s| s.trim().to_owned())
            .unwrap_or_default();
        let translated = match status.as_str() {
            "Charging" => "Заряжается",
            "Discharging" => "Разряжается",
            "Full" => "Полностью заряжена",
            "Not charging" => "Не заряжается",
            _ => "Состояние неизвестно",
        };
        return format!("{capacity}% · {translated}");
    }
    "Батарея не обнаружена".to_owned()
}

pub fn parse_default_printer(output: &str) -> String {
    output
        .split_once(':')
        .map_or("", |(_, rest)| rest.trim())
        .to_owned()
}

pub fn format_speed(value: f64, scroll: bool) -> String {
    if scroll {
        format!("{value:.2}×")
    } else if value.abs() < 0.001 {
        "0%".to_owned()
    } else {
        format!("{:+.0}%", value * 100.0)
    }
}

pub fn load_keyfile(path: &Path, flags: glib::KeyFileFlags) -> Option<glib::KeyFile> {
    let key = glib::KeyFile::new();
    key.load_from_file(path, flags).ok()?;
    Some(key)
}

pub fn merge_xkb_options(existing: Option<&str>, toggle: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if let Some(raw) = existing {
        for item in raw.split(',') {
            let trimmed = item.trim();
            if trimmed.is_empty() || TOGGLE_IDS.contains(&trimmed) {
                continue;
            }
            if !parts.contains(&trimmed) {
                parts.push(trimmed);
            }
        }
    }
    parts.insert(0, toggle);
    parts.join(",")
}

pub fn write_private_file(path: &Path, content: &str) -> std::io::Result<()> {
    plume::runtime::write_changed(path, content).map(|_| ())
}

pub fn parse_panel_number(value: &str) -> f64 {
    if !value.is_empty() && value.len() <= 9 && value.bytes().all(|b| b.is_ascii_digit()) {
        value.parse::<f64>().unwrap_or(100.0)
    } else {
        100.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_parser_uses_last_assignment_and_strips_quotes() {
        let mut layout = None;
        let mut opts = None;
        let user = "XKB_DEFAULT_LAYOUT=\"us,de\"\nXKB_DEFAULT_LAYOUT='ru,us'\nXKB_DEFAULT_OPTIONS=\"grp:win_space_toggle\"\n";
        let system = "XKB_DEFAULT_LAYOUT=fr\nXKB_DEFAULT_OPTIONS=grp:caps_toggle\n";
        parse_env_for_kbd(user, &mut layout, &mut opts);
        parse_env_for_kbd(system, &mut layout, &mut opts);
        let (layouts, toggle) = parse_keyboard_selection(layout.as_deref(), opts.as_deref());
        assert_eq!(layouts, vec!["ru", "us"]);
        assert_eq!(toggle, 1);
    }

    #[test]
    fn keyboard_selection_deduplicates_and_caps_at_four() {
        let (layouts, toggle) =
            parse_keyboard_selection(Some("us, ru, us, de, fr, es"), Some("unknown"));
        assert_eq!(layouts, vec!["us", "ru", "de", "fr"]);
        assert_eq!(toggle, 0);
        let (fallback, _) = parse_keyboard_selection(Some(" , "), None);
        assert_eq!(fallback, vec!["us"]);
    }

    #[test]
    fn profile_parser_validates_mode_and_hex_color() {
        let data = parse_profile_ini(
            "name=Custom\nmode=light\naccent=#12abEF\nwallpaper=/tmp/wall.png\nlogo=ouvert\nlogo_file=/tmp/logo.png\n",
        );
        assert_eq!(data.name.as_deref(), Some("Custom"));
        assert_eq!(data.mode.as_deref(), Some("light"));
        assert_eq!(data.accent.as_deref(), Some("#12abEF"));
        assert_eq!(data.wallpaper.as_deref(), Some("/tmp/wall.png"));
        assert_eq!(data.logo.as_deref(), Some("ouvert"));
        assert_eq!(data.logo_file.as_deref(), Some("/tmp/logo.png"));

        let purple = parse_profile_ini("mode=purple\naccent=#8b5cf6\n");
        assert_eq!(purple.mode.as_deref(), Some("purple"));
        assert_eq!(purple.accent.as_deref(), Some("#8b5cf6"));

        let custom = parse_profile_ini(
            "name=Forest\nmode=custom\ntint=#14532d\naccent=#22c55e\n\
             [panel]\nstyle=floating\ndock_enabled=false\n\
             [windows]\nshape=sharp\ncorner_radius=0\n",
        );
        assert_eq!(custom.mode.as_deref(), Some("custom"));
        assert_eq!(custom.tint.as_deref(), Some("#14532d"));
        assert_eq!(custom.panel_kv.len(), 2);
        assert_eq!(custom.windows_kv.len(), 2);

        let bad = parse_profile_ini("mode=neon\naccent=#12345z\ntint=bad\n");
        assert_eq!(bad.mode, None);
        assert_eq!(bad.accent, None);
        assert_eq!(bad.tint, None);
    }

    #[test]
    fn helpers_format_and_parse_status_outputs() {
        assert_eq!(safe_desktop_filename("plume", "my app/1"), "plume-my-app-1.desktop");
        assert_eq!(safe_desktop_filename("plume", "foo.desktop"), "plume-foo.desktop");
        assert_eq!(
            parse_power_profiles("  performance:\n* balanced:\n  power-saver:\n"),
            ([true, true, true], Some(1))
        );
        assert_eq!(parse_workspace_index("3"), Some(2));
        assert_eq!(parse_workspace_index("6"), None);
        assert_eq!(parse_default_printer("system default destination: HP_Laser"), "HP_Laser");
        assert_eq!(format_speed(0.0, false), "0%");
        assert_eq!(format_speed(0.25, false), "+25%");
        assert_eq!(format_speed(1.5, true), "1.50×");
        assert_eq!(parse_panel_number("85"), 85.0);
        assert_eq!(parse_panel_number("abc"), 100.0);
        assert_eq!(
            merge_xkb_options(Some("compose:ralt,grp:alt_shift_toggle,caps:escape"), "grp:win_space_toggle"),
            "grp:win_space_toggle,compose:ralt,caps:escape"
        );
    }
}
