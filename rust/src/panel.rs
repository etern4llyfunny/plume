//! Shared Plume panel & dock customization model, presets, CSS builder, validation, and INI persistence.

use crate::runtime::{
    config_dir, normalize_panel_logo, valid_custom_logo_path, write_changed,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
};

pub const MAX_CUSTOM_CSS_BYTES: usize = 32 * 1024;
pub const CUSTOM_CSS_FILE: &str = "panel-custom.css";

pub const PANEL_POSITIONS: &[&str] = &["top", "bottom", "left", "right"];
pub const PANEL_POSITION_LABELS: &[&str] = &["Сверху", "Снизу", "Слева", "Справа"];

pub const DOCK_POSITIONS: &[&str] = &["opposite", "top", "bottom", "left", "right"];
pub const DOCK_POSITION_LABELS: &[&str] = &[
    "Напротив панели",
    "Сверху",
    "Снизу",
    "Слева",
    "Справа",
];

pub const DOCK_SHAPES: &[&str] = &["auto", "pill", "rounded", "sharp", "flat"];
pub const DOCK_SHAPE_LABELS: &[&str] = &[
    "По стилю",
    "Капсула",
    "Скруглённый",
    "Прямые углы",
    "Во всю ширину",
];

pub const PANEL_STYLES: &[&str] = &["flat", "floating", "islands", "capsule"];
pub const PANEL_STYLE_LABELS: &[&str] = &["Сплошная", "Парящая", "Острова", "Капсула"];

pub const WS_STYLES: &[&str] = &["numbers", "dots", "bars", "diamonds", "roman"];
pub const WS_STYLE_LABELS: &[&str] = &["Цифры", "Точки", "Черты", "Ромбы", "Римские"];

pub const WS_ACTIVES: &[&str] = &["underline", "pill", "outline"];
pub const WS_ACTIVE_LABELS: &[&str] = &["Полоса", "Акцентная плашка", "Контур"];

pub const MEMORY_STYLES: &[&str] = &["label", "icon", "percent", "gib", "custom"];
pub const MEMORY_STYLE_LABELS: &[&str] = &[
    "ОЗУ 42%",
    "Иконка + %",
    "Только %",
    "ГиБ / всего",
    "Свой формат",
];

pub const CPU_STYLES: &[&str] = &["label", "icon", "percent"];
pub const CPU_STYLE_LABELS: &[&str] = &["ЦП 12%", "Иконка + %", "Только %"];

pub const CLOCK_STYLES: &[&str] = &["default", "time", "seconds", "date_time", "full", "custom"];
pub const CLOCK_STYLE_LABELS: &[&str] = &[
    "День, дата и время",
    "Только время",
    "Время с секундами",
    "Дата и время",
    "Полный формат",
    "Свой формат",
];

pub const SEPARATOR_STYLES: &[&str] = &["none", "pipe", "dot", "slash"];
pub const SEPARATOR_STYLE_LABELS: &[&str] = &["Нет", "Черта |", "Точка ·", "Слэш /"];

pub const TASKBAR_STYLES: &[&str] = &["icons", "titles", "both"];
pub const TASKBAR_MODES: &[&str] = &["off", "icons", "titles", "both"];
pub const TASKBAR_MODE_LABELS: &[&str] = &[
    "Выключено",
    "Только иконки",
    "Только названия",
    "Иконки и названия",
];

pub const FONT_WEIGHTS: &[i64] = &[0, 400, 500, 600, 700];
pub const FONT_WEIGHT_LABELS: &[&str] = &[
    "По умолчанию",
    "Обычный (400)",
    "Средний (500)",
    "Полужирный (600)",
    "Жирный (700)",
];

#[derive(Clone, Copy, Debug)]
pub struct ModuleMeta {
    pub id: &'static str,
    pub label: &'static str,
    pub short: &'static str,
}

pub const ALL_MODULES: &[ModuleMeta] = &[
    ModuleMeta { id: "launcher", label: "Меню приложений", short: "Меню" },
    ModuleMeta { id: "workspaces", label: "Рабочие столы", short: "1 2 3" },
    ModuleMeta { id: "taskbar", label: "Открытые окна", short: "Окна" },
    ModuleMeta { id: "clock", label: "Часы и дата", short: "14:30" },
    ModuleMeta { id: "mpris", label: "Плеер (MPRIS)", short: "♫ Трек" },
    ModuleMeta { id: "memory", label: "ОЗУ", short: "ОЗУ 42%" },
    ModuleMeta { id: "cpu", label: "ЦП", short: "ЦП 12%" },
    ModuleMeta { id: "temperature", label: "Температура", short: "48°C" },
    ModuleMeta { id: "disk", label: "Диск", short: "Диск" },
    ModuleMeta { id: "tray", label: "Системный трей", short: "Трей" },
    ModuleMeta { id: "kbd", label: "Раскладка", short: "RU" },
    ModuleMeta { id: "network", label: "Сеть", short: "Wi-Fi" },
    ModuleMeta { id: "audio", label: "Звук", short: "Звук" },
    ModuleMeta { id: "backlight", label: "Яркость", short: "Ярк." },
    ModuleMeta { id: "battery", label: "Батарея", short: "92%" },
    ModuleMeta { id: "privacy", label: "Приватность", short: "Микр." },
    ModuleMeta { id: "settings", label: "Быстрые настройки", short: "Опции" },
    ModuleMeta { id: "power", label: "Питание", short: "Выход" },
    ModuleMeta { id: "sep1", label: "Разделитель 1", short: "|" },
    ModuleMeta { id: "sep2", label: "Разделитель 2", short: "|" },
];

pub fn module_meta(id: &str) -> Option<&'static ModuleMeta> {
    ALL_MODULES.iter().find(|m| m.id == id)
}

pub fn default_modules_left() -> Vec<String> {
    vec!["launcher".into(), "workspaces".into()]
}

pub fn default_modules_center() -> Vec<String> {
    vec!["clock".into()]
}

pub fn default_modules_right() -> Vec<String> {
    vec![
        "tray".into(),
        "memory".into(),
        "kbd".into(),
        "network".into(),
        "audio".into(),
        "battery".into(),
        "settings".into(),
        "power".into(),
    ]
}

#[derive(Clone, Debug)]
pub struct PanelConfig {
    // Existing keys
    pub position: String,
    pub logo: String,
    pub logo_file: Option<PathBuf>,
    pub scale: i64,
    pub opacity: i64,
    pub dock_enabled: bool,
    pub dock_position: String,
    pub dock_shape: String,
    pub dock_radius: i64,
    pub dock_margin: i64,
    pub dock_autohide: bool,
    pub dock_icon_size: i64,
    pub dock_opacity: i64,
    pub taskbar_only_when_dock_hidden: bool,
    pub show_memory: bool,
    pub launcher_scale: i64,
    pub launcher_opacity: i64,
    pub popup_mode: String,
    pub popup_scale: i64,
    pub popup_opacity: i64,
    pub popup_scales: [i64; 4],
    pub popup_opacities: [i64; 4],

    // Layout & style
    pub style: String,
    pub radius: i64,
    pub module_radius: i64,
    pub margin_x: i64,
    pub margin_y: i64,
    pub spacing: i64,
    pub module_padding: i64,
    pub border_width: i64,
    pub height_extra: i64,
    pub font_family: String,
    pub font_size: i64,
    pub font_weight: i64,
    pub separator_style: String,

    // Module layout
    pub custom_layout: bool,
    pub modules_left: Vec<String>,
    pub modules_center: Vec<String>,
    pub modules_right: Vec<String>,

    // Per-module options
    pub launcher_text: String,
    pub launcher_only_text: bool,
    pub ws_style: String,
    pub ws_active: String,
    pub memory_style: String,
    pub memory_format: String,
    pub memory_interval: i64,
    pub memory_warn: i64,
    pub memory_crit: i64,
    pub cpu_style: String,
    pub cpu_interval: i64,
    pub clock_style: String,
    pub clock_format: String,
    pub network_style: String,
    pub audio_style: String,
    pub battery_style: String,
    pub taskbar_style: String,
    pub taskbar_max_len: i64,
    pub disk_path: String,

    // Color overrides ("" = inherit theme)
    pub bg_color: String,
    pub fg_color: String,
    pub accent_color: String,
    pub module_bg: String,
    pub hover_color: String,
    pub border_color: String,
    pub memory_color: String,
}

impl Default for PanelConfig {
    fn default() -> Self {
        Self {
            position: "top".into(),
            logo: "mono".into(),
            logo_file: None,
            scale: 100,
            opacity: 100,
            dock_enabled: true,
            dock_position: "opposite".into(),
            dock_shape: "auto".into(),
            dock_radius: 16,
            dock_margin: 12,
            dock_autohide: false,
            dock_icon_size: 32,
            dock_opacity: 100,
            taskbar_only_when_dock_hidden: false,
            show_memory: true,
            launcher_scale: 100,
            launcher_opacity: 100,
            popup_mode: "global".into(),
            popup_scale: 100,
            popup_opacity: 100,
            popup_scales: [100; 4],
            popup_opacities: [100; 4],

            style: "flat".into(),
            radius: 0,
            module_radius: 8,
            margin_x: 0,
            margin_y: 0,
            spacing: 2,
            module_padding: 8,
            border_width: 1,
            height_extra: 0,
            font_family: String::new(),
            font_size: 0,
            font_weight: 0,
            separator_style: "none".into(),

            custom_layout: false,
            modules_left: default_modules_left(),
            modules_center: default_modules_center(),
            modules_right: default_modules_right(),

            launcher_text: String::new(),
            launcher_only_text: false,
            ws_style: "numbers".into(),
            ws_active: "underline".into(),
            memory_style: "label".into(),
            memory_format: String::new(),
            memory_interval: 3,
            memory_warn: 80,
            memory_crit: 95,
            cpu_style: "label".into(),
            cpu_interval: 2,
            clock_style: "default".into(),
            clock_format: String::new(),
            network_style: "icon".into(),
            audio_style: "full".into(),
            battery_style: "full".into(),
            taskbar_style: "titles".into(),
            taskbar_max_len: 22,
            disk_path: "/".into(),

            bg_color: String::new(),
            fg_color: String::new(),
            accent_color: String::new(),
            module_bg: String::new(),
            hover_color: String::new(),
            border_color: String::new(),
            memory_color: String::new(),
        }
    }
}

pub fn valid_hex(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 7 && b[0] == b'#' && b[1..].iter().all(|c| c.is_ascii_hexdigit())
}

fn sanitize_hex(raw: Option<&str>) -> String {
    raw.map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| valid_hex(s))
        .unwrap_or_default()
}

fn sanitize_choice<'a>(raw: Option<&str>, allowed: &[&'a str], fallback: &'a str) -> String {
    let val = raw.map(str::trim).unwrap_or("");
    allowed
        .iter()
        .copied()
        .find(|item| *item == val)
        .unwrap_or(fallback)
        .to_owned()
}

fn sanitize_int(raw: Option<&str>, fallback: i64, low: i64, high: i64) -> i64 {
    let Some(text) = raw.map(str::trim) else {
        return fallback;
    };
    if text.is_empty() || text.len() > 10 {
        return fallback;
    }
    text.parse::<i64>()
        .map(|v| v.clamp(low, high))
        .unwrap_or(fallback)
}

fn sanitize_percent_strict(raw: Option<&str>, low: i64, high: i64) -> i64 {
    let Some(val) = raw.map(str::trim) else {
        return 100;
    };
    if val.is_empty() || val.len() > 9 || !val.bytes().all(|b| b.is_ascii_digit()) {
        return 100;
    }
    val.parse::<i64>().unwrap_or(100).clamp(low, high)
}

pub fn sanitize_font_family(raw: Option<&str>) -> String {
    let s = raw.map(str::trim).unwrap_or("");
    if s.is_empty()
        || s.len() > 80
        || s.chars()
            .any(|c| c.is_control() || matches!(c, '"' | '\'' | ';' | '{' | '}' | '\\' | '/'))
    {
        return String::new();
    }
    s.to_owned()
}

pub fn sanitize_short_text(raw: Option<&str>, max_chars: usize) -> String {
    raw.unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub fn sanitize_disk_path(raw: Option<&str>) -> String {
    let s = raw.map(str::trim).unwrap_or("/");
    if s.starts_with('/')
        && s.len() <= 128
        && !s.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        s.to_owned()
    } else {
        "/".to_owned()
    }
}

fn parse_module_list(raw: &str, seen: &mut HashSet<String>) -> Vec<String> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let id = part.trim();
        if module_meta(id).is_some() && seen.insert(id.to_owned()) {
            out.push(id.to_owned());
        }
    }
    out
}

pub fn parse_panel_ini(text: &str) -> PanelConfig {
    let mut map = HashMap::new();
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            let kt = k.trim_start();
            if !kt.starts_with('#') && !kt.starts_with(';') {
                map.insert(k.trim().to_owned(), v.trim().to_owned());
            }
        }
    }
    PanelConfig::from_map(&map)
}

impl PanelConfig {
    pub fn from_map(map: &HashMap<String, String>) -> Self {
        let get = |k: &str| map.get(k).map(String::as_str);
        let mut cfg = Self {
            position: sanitize_choice(get("position"), PANEL_POSITIONS, "top"),
            logo: normalize_panel_logo(get("logo")).to_owned(),
            logo_file: valid_custom_logo_path(get("logo_file")),
            scale: sanitize_percent_strict(get("scale"), 75, 150),
            opacity: sanitize_percent_strict(get("opacity"), 20, 100),
            dock_enabled: get("dock_enabled") != Some("false"),
            dock_position: sanitize_choice(get("dock_position"), DOCK_POSITIONS, "opposite"),
            dock_shape: sanitize_choice(get("dock_shape"), DOCK_SHAPES, "auto"),
            dock_radius: sanitize_int(get("dock_radius"), 16, 0, 48),
            dock_margin: sanitize_int(get("dock_margin"), 12, 0, 24),
            dock_autohide: get("dock_autohide") == Some("true"),
            dock_icon_size: sanitize_int(get("dock_icon_size"), 32, 24, 64),
            dock_opacity: sanitize_percent_strict(get("dock_opacity"), 20, 100),
            taskbar_only_when_dock_hidden: get("taskbar_only_when_dock_hidden") == Some("true"),
            show_memory: get("show_memory") != Some("false"),
            launcher_scale: sanitize_percent_strict(get("launcher_scale"), 75, 150),
            launcher_opacity: sanitize_percent_strict(get("launcher_opacity"), 20, 100),
            popup_mode: match get("popup_mode") {
                Some("individual") => "individual".into(),
                Some("global") => "global".into(),
                _ => {
                    let has_override = ["net", "audio", "control", "power"].iter().any(|id| {
                        map.contains_key(&format!("{id}_scale"))
                            || map.contains_key(&format!("{id}_opacity"))
                    });
                    if has_override { "individual" } else { "global" }.into()
                }
            },
            popup_scale: sanitize_percent_strict(get("popup_scale"), 75, 150),
            popup_opacity: sanitize_percent_strict(get("popup_opacity"), 20, 100),
            ..Self::default()
        };
        for (i, id) in ["net", "audio", "control", "power"].iter().enumerate() {
            let s_key = format!("{id}_scale");
            let o_key = format!("{id}_opacity");
            cfg.popup_scales[i] = get(&s_key)
                .filter(|v| !v.is_empty() && v.len() <= 9 && v.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|v| v.parse::<i64>().ok())
                .map(|v| v.clamp(75, 150))
                .unwrap_or(cfg.popup_scale);
            cfg.popup_opacities[i] = get(&o_key)
                .filter(|v| !v.is_empty() && v.len() <= 9 && v.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|v| v.parse::<i64>().ok())
                .map(|v| v.clamp(20, 100))
                .unwrap_or(cfg.popup_opacity);
        }

        cfg.style = sanitize_choice(get("style"), PANEL_STYLES, "flat");
        cfg.radius = sanitize_int(get("radius"), 0, 0, 28);
        cfg.module_radius = sanitize_int(get("module_radius"), 8, 0, 20);
        cfg.margin_x = sanitize_int(get("margin_x"), 0, 0, 64);
        cfg.margin_y = sanitize_int(get("margin_y"), 0, 0, 32);
        cfg.spacing = sanitize_int(get("spacing"), 2, 0, 24);
        cfg.module_padding = sanitize_int(get("module_padding"), 8, 2, 24);
        cfg.border_width = sanitize_int(get("border_width"), 1, 0, 4);
        cfg.height_extra = sanitize_int(get("height_extra"), 0, -12, 32);
        cfg.font_family = sanitize_font_family(get("font_family"));
        let fs_raw = sanitize_int(get("font_size"), 0, 0, 22);
        cfg.font_size = if fs_raw == 0 { 0 } else { fs_raw.clamp(10, 22) };
        let fw_raw = sanitize_int(get("font_weight"), 0, 0, 700);
        cfg.font_weight = if FONT_WEIGHTS.contains(&fw_raw) { fw_raw } else { 0 };
        cfg.separator_style = sanitize_choice(get("separator_style"), SEPARATOR_STYLES, "none");

        let has_explicit_lists = map.contains_key("modules_left")
            || map.contains_key("modules_center")
            || map.contains_key("modules_right");
        if has_explicit_lists {
            cfg.custom_layout = true;
            let mut seen = HashSet::new();
            cfg.modules_left = get("modules_left")
                .map(|s| parse_module_list(s, &mut seen))
                .unwrap_or_default();
            cfg.modules_center = get("modules_center")
                .map(|s| parse_module_list(s, &mut seen))
                .unwrap_or_default();
            cfg.modules_right = get("modules_right")
                .map(|s| parse_module_list(s, &mut seen))
                .unwrap_or_default();
            cfg.show_memory = cfg.contains_module("memory");
        } else {
            cfg.custom_layout = false;
            cfg.modules_left = default_modules_left();
            cfg.modules_center = default_modules_center();
            cfg.modules_right = default_modules_right();
            if !cfg.show_memory {
                cfg.modules_right.retain(|m| m != "memory");
            }
        }

        cfg.launcher_text = sanitize_short_text(get("launcher_text"), 24);
        cfg.launcher_only_text = get("launcher_only_text") == Some("true");
        cfg.ws_style = sanitize_choice(get("ws_style"), WS_STYLES, "numbers");
        cfg.ws_active = sanitize_choice(get("ws_active"), WS_ACTIVES, "underline");
        cfg.memory_style = sanitize_choice(get("memory_style"), MEMORY_STYLES, "label");
        cfg.memory_format = sanitize_short_text(get("memory_format"), 64);
        cfg.memory_interval = sanitize_int(get("memory_interval"), 3, 1, 30);
        cfg.memory_warn = sanitize_int(get("memory_warn"), 80, 30, 95);
        cfg.memory_crit = sanitize_int(get("memory_crit"), 95, 50, 100).max(cfg.memory_warn + 1).min(100);
        cfg.cpu_style = sanitize_choice(get("cpu_style"), CPU_STYLES, "label");
        cfg.cpu_interval = sanitize_int(get("cpu_interval"), 2, 1, 30);
        cfg.clock_style = sanitize_choice(get("clock_style"), CLOCK_STYLES, "default");
        cfg.clock_format = sanitize_short_text(get("clock_format"), 64);
        cfg.network_style = if get("network_style") == Some("full") {
            "full".into()
        } else {
            "icon".into()
        };
        cfg.audio_style = if get("audio_style") == Some("icon") {
            "icon".into()
        } else {
            "full".into()
        };
        cfg.battery_style = if get("battery_style") == Some("icon") {
            "icon".into()
        } else {
            "full".into()
        };
        let legacy_icons_only = get("taskbar_icons_only") == Some("true");
        cfg.taskbar_style = if let Some(raw) = get("taskbar_style") {
            if raw.trim() == "off" {
                cfg.set_module_present("taskbar", false);
                if legacy_icons_only { "icons" } else { "titles" }.to_owned()
            } else {
                sanitize_choice(Some(raw), TASKBAR_STYLES, "titles")
            }
        } else if legacy_icons_only {
            "icons".into()
        } else {
            "titles".into()
        };
        cfg.taskbar_max_len = sanitize_int(get("taskbar_max_len"), 22, 8, 40);
        cfg.disk_path = sanitize_disk_path(get("disk_path"));

        cfg.bg_color = sanitize_hex(get("bg_color"));
        cfg.fg_color = sanitize_hex(get("fg_color"));
        cfg.accent_color = sanitize_hex(get("accent_color"));
        cfg.module_bg = sanitize_hex(get("module_bg"));
        cfg.hover_color = sanitize_hex(get("hover_color"));
        cfg.border_color = sanitize_hex(get("border_color"));
        cfg.memory_color = sanitize_hex(get("memory_color"));

        cfg
    }

    pub fn load() -> Self {
        let text = fs::read_to_string(config_dir().join("panel.ini")).unwrap_or_default();
        parse_panel_ini(&text)
    }

    pub fn contains_module(&self, id: &str) -> bool {
        self.modules_left.iter().any(|m| m == id)
            || self.modules_center.iter().any(|m| m == id)
            || self.modules_right.iter().any(|m| m == id)
    }

    pub fn taskbar_mode(&self) -> &str {
        if !self.contains_module("taskbar") {
            "off"
        } else {
            match self.taskbar_style.as_str() {
                "icons" | "titles" | "both" => &self.taskbar_style,
                _ => "titles",
            }
        }
    }

    pub fn set_taskbar_mode(&mut self, mode: &str) {
        self.custom_layout = true;
        if mode == "off" {
            self.set_module_present("taskbar", false);
            return;
        }
        self.taskbar_style = sanitize_choice(Some(mode), TASKBAR_STYLES, "titles");
        self.set_module_present("taskbar", true);
    }

    pub fn set_module_present(&mut self, id: &str, present: bool) {
        if present {
            if !self.contains_module(id) {
                if id == "memory" {
                    let pos = self
                        .modules_right
                        .iter()
                        .position(|m| m == "tray")
                        .map(|i| i + 1)
                        .unwrap_or(0);
                    self.modules_right.insert(pos, "memory".into());
                } else if id == "taskbar" {
                    let pos = self
                        .modules_left
                        .iter()
                        .position(|m| m == "workspaces")
                        .or_else(|| self.modules_left.iter().position(|m| m == "launcher"))
                        .map(|i| i + 1)
                        .unwrap_or(self.modules_left.len());
                    self.modules_left.insert(pos, "taskbar".into());
                } else {
                    self.modules_right.push(id.into());
                }
            }
        } else {
            self.modules_left.retain(|m| m != id);
            self.modules_center.retain(|m| m != id);
            self.modules_right.retain(|m| m != id);
        }
        if id == "memory" {
            self.show_memory = present;
        } else {
            self.custom_layout = true;
        }
    }

    pub fn to_ini(&self) -> String {
        let mut out = format!(
            "position={}\nlogo={}\nscale={}\nopacity={}\n\
             dock_enabled={}\ndock_position={}\ndock_shape={}\ndock_radius={}\ndock_margin={}\ndock_autohide={}\ndock_icon_size={}\ndock_opacity={}\n\
             taskbar_only_when_dock_hidden={}\n\
             show_memory={}\nlauncher_scale={}\nlauncher_opacity={}\n\
             popup_mode={}\npopup_scale={}\npopup_opacity={}\n",
            self.position,
            self.logo,
            self.scale.clamp(75, 150),
            self.opacity.clamp(20, 100),
            if self.dock_enabled { "true" } else { "false" },
            self.dock_position,
            self.dock_shape,
            self.dock_radius.clamp(0, 48),
            self.dock_margin.clamp(0, 24),
            if self.dock_autohide { "true" } else { "false" },
            self.dock_icon_size.clamp(24, 64),
            self.dock_opacity.clamp(20, 100),
            if self.taskbar_only_when_dock_hidden { "true" } else { "false" },
            if self.show_memory { "true" } else { "false" },
            self.launcher_scale.clamp(75, 150),
            self.launcher_opacity.clamp(20, 100),
            if self.popup_mode == "individual" { "individual" } else { "global" },
            self.popup_scale.clamp(75, 150),
            self.popup_opacity.clamp(20, 100),
        );
        if let Some(ref path) = self.logo_file {
            out.push_str(&format!("logo_file={}\n", path.to_string_lossy()));
        }
        for (i, id) in ["net", "audio", "control", "power"].iter().enumerate() {
            out.push_str(&format!(
                "{id}_scale={}\n{id}_opacity={}\n",
                self.popup_scales[i].clamp(75, 150),
                self.popup_opacities[i].clamp(20, 100),
            ));
        }

        out.push_str(&format!(
            "style={}\nradius={}\nmodule_radius={}\nmargin_x={}\nmargin_y={}\n\
             spacing={}\nmodule_padding={}\nborder_width={}\nheight_extra={}\n\
             font_weight={}\nseparator_style={}\n",
            self.style,
            self.radius.clamp(0, 28),
            self.module_radius.clamp(0, 20),
            self.margin_x.clamp(0, 64),
            self.margin_y.clamp(0, 32),
            self.spacing.clamp(0, 24),
            self.module_padding.clamp(2, 24),
            self.border_width.clamp(0, 4),
            self.height_extra.clamp(-12, 32),
            self.font_weight,
            self.separator_style,
        ));
        if !self.font_family.is_empty() {
            out.push_str(&format!("font_family={}\n", self.font_family));
        }
        if self.font_size > 0 {
            out.push_str(&format!("font_size={}\n", self.font_size.clamp(10, 22)));
        }
        if self.custom_layout {
            out.push_str(&format!(
                "modules_left={}\nmodules_center={}\nmodules_right={}\n",
                self.modules_left.join(","),
                self.modules_center.join(","),
                self.modules_right.join(","),
            ));
        }
        if !self.launcher_text.is_empty() {
            out.push_str(&format!("launcher_text={}\n", self.launcher_text));
        }
        if self.launcher_only_text {
            out.push_str("launcher_only_text=true\n");
        }
        out.push_str(&format!(
            "ws_style={}\nws_active={}\nmemory_style={}\nmemory_interval={}\n\
             memory_warn={}\nmemory_crit={}\ncpu_style={}\ncpu_interval={}\n\
             clock_style={}\nnetwork_style={}\naudio_style={}\nbattery_style={}\n\
             taskbar_style={}\ntaskbar_max_len={}\ndisk_path={}\n",
            self.ws_style,
            self.ws_active,
            self.memory_style,
            self.memory_interval.clamp(1, 30),
            self.memory_warn.clamp(30, 95),
            self.memory_crit
                .clamp(50, 100)
                .max(self.memory_warn.clamp(30, 95) + 1)
                .min(100),
            self.cpu_style,
            self.cpu_interval.clamp(1, 30),
            self.clock_style,
            self.network_style,
            self.audio_style,
            self.battery_style,
            self.taskbar_style,
            self.taskbar_max_len.clamp(8, 40),
            self.disk_path,
        ));
        if !self.memory_format.is_empty() {
            out.push_str(&format!("memory_format={}\n", self.memory_format));
        }
        if !self.clock_format.is_empty() {
            out.push_str(&format!("clock_format={}\n", self.clock_format));
        }
        for (k, v) in [
            ("bg_color", &self.bg_color),
            ("fg_color", &self.fg_color),
            ("accent_color", &self.accent_color),
            ("module_bg", &self.module_bg),
            ("hover_color", &self.hover_color),
            ("border_color", &self.border_color),
            ("memory_color", &self.memory_color),
        ] {
            if !v.is_empty() {
                out.push_str(&format!("{k}={v}\n"));
            }
        }
        out
    }

    pub fn save(&self) -> Result<(), String> {
        let dir = config_dir();
        let _lock = crate::runtime::open_lock_file(&dir.join(".panel.ini.lock"))
            .map_err(|e| e.to_string())?;
        write_changed(&dir.join("panel.ini"), &self.to_ini())
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

pub fn load_custom_css() -> String {
    let path = config_dir().join(CUSTOM_CSS_FILE);
    let Ok(bytes) = fs::read(path) else {
        return String::new();
    };
    let mut slice = if bytes.len() > MAX_CUSTOM_CSS_BYTES {
        &bytes[..MAX_CUSTOM_CSS_BYTES]
    } else {
        &bytes
    };
    if let Err(err) = std::str::from_utf8(slice)
        && slice.len() == MAX_CUSTOM_CSS_BYTES
    {
        let valid = err.valid_up_to();
        if slice.len() - valid < 4 {
            slice = &slice[..valid];
        }
    }
    String::from_utf8_lossy(slice).into_owned()
}

pub fn save_custom_css(css: &str) -> Result<(), String> {
    let path = config_dir().join(CUSTOM_CSS_FILE);
    let trimmed = css.trim();
    if trimmed.is_empty() {
        return match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        };
    }
    if css.len() > MAX_CUSTOM_CSS_BYTES {
        return Err("Свой CSS превышает 32 КиБ".into());
    }
    write_changed(&path, css)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub struct PanelPreset {
    pub id: &'static str,
    pub name: &'static str,
}

pub const PANEL_PRESETS: &[PanelPreset] = &[
    PanelPreset { id: "plume", name: "Plume" },
    PanelPreset { id: "floating", name: "Парящая" },
    PanelPreset { id: "islands", name: "Острова" },
    PanelPreset { id: "capsule", name: "Капсула" },
    PanelPreset { id: "minimal", name: "Минимализм" },
    PanelPreset { id: "hacker", name: "Терминал" },
];

pub fn apply_preset(cfg: &mut PanelConfig, id: &str) {
    // Keep position, logo, dock/launcher/popup prefs intact while styling the panel.
    let position = cfg.position.clone();
    let logo = cfg.logo.clone();
    let logo_file = cfg.logo_file.clone();
    let dock_enabled = cfg.dock_enabled;
    let dock_position = cfg.dock_position.clone();
    let dock_shape = cfg.dock_shape.clone();
    let dock_radius = cfg.dock_radius;
    let dock_margin = cfg.dock_margin;
    let dock_autohide = cfg.dock_autohide;
    let dock_icon_size = cfg.dock_icon_size;
    let dock_opacity = cfg.dock_opacity;
    let taskbar_only_when_dock_hidden = cfg.taskbar_only_when_dock_hidden;
    let launcher_scale = cfg.launcher_scale;
    let launcher_opacity = cfg.launcher_opacity;
    let popup_mode = cfg.popup_mode.clone();
    let popup_scale = cfg.popup_scale;
    let popup_opacity = cfg.popup_opacity;
    let popup_scales = cfg.popup_scales;
    let popup_opacities = cfg.popup_opacities;

    *cfg = PanelConfig::default();
    cfg.position = position;
    cfg.logo = logo;
    cfg.logo_file = logo_file;
    cfg.dock_enabled = dock_enabled;
    cfg.dock_position = dock_position;
    cfg.dock_shape = dock_shape;
    cfg.dock_radius = dock_radius;
    cfg.dock_margin = dock_margin;
    cfg.dock_autohide = dock_autohide;
    cfg.dock_icon_size = dock_icon_size;
    cfg.dock_opacity = dock_opacity;
    cfg.taskbar_only_when_dock_hidden = taskbar_only_when_dock_hidden;
    cfg.launcher_scale = launcher_scale;
    cfg.launcher_opacity = launcher_opacity;
    cfg.popup_mode = popup_mode;
    cfg.popup_scale = popup_scale;
    cfg.popup_opacity = popup_opacity;
    cfg.popup_scales = popup_scales;
    cfg.popup_opacities = popup_opacities;

    match id {
        "floating" => {
            cfg.style = "floating".into();
            cfg.radius = 12;
            cfg.module_radius = 9;
            cfg.margin_x = 12;
            cfg.margin_y = 6;
            cfg.spacing = 4;
            cfg.module_padding = 10;
            cfg.opacity = 90;
            cfg.border_width = 1;
            cfg.ws_active = "pill".into();
        }
        "islands" => {
            cfg.style = "islands".into();
            cfg.radius = 0;
            cfg.module_radius = 12;
            cfg.margin_x = 10;
            cfg.margin_y = 6;
            cfg.spacing = 6;
            cfg.module_padding = 10;
            cfg.opacity = 92;
            cfg.border_width = 1;
            cfg.ws_style = "numbers".into();
            cfg.ws_active = "pill".into();
            cfg.memory_style = "icon".into();
            cfg.cpu_style = "icon".into();
            cfg.custom_layout = true;
            cfg.modules_left = vec!["launcher".into(), "workspaces".into(), "taskbar".into()];
            cfg.modules_center = vec!["clock".into()];
            cfg.modules_right = vec![
                "tray".into(),
                "cpu".into(),
                "memory".into(),
                "kbd".into(),
                "network".into(),
                "audio".into(),
                "battery".into(),
                "settings".into(),
                "power".into(),
            ];
            cfg.launcher_text = "Меню".into();
        }
        "capsule" => {
            cfg.style = "capsule".into();
            cfg.radius = 20;
            cfg.module_radius = 14;
            cfg.margin_x = 28;
            cfg.margin_y = 8;
            cfg.spacing = 4;
            cfg.module_padding = 10;
            cfg.opacity = 85;
            cfg.border_width = 1;
            cfg.ws_style = "dots".into();
            cfg.ws_active = "pill".into();
            cfg.clock_style = "time".into();
            cfg.memory_style = "icon".into();
            cfg.network_style = "icon".into();
            cfg.audio_style = "icon".into();
        }
        "minimal" => {
            cfg.style = "flat".into();
            cfg.radius = 0;
            cfg.module_radius = 6;
            cfg.opacity = 65;
            cfg.border_width = 0;
            cfg.spacing = 4;
            cfg.module_padding = 8;
            cfg.ws_style = "dots".into();
            cfg.ws_active = "outline".into();
            cfg.clock_style = "time".into();
            cfg.custom_layout = true;
            cfg.modules_left = vec!["launcher".into(), "workspaces".into()];
            cfg.modules_center = vec!["clock".into()];
            cfg.modules_right = vec!["network".into(), "audio".into(), "battery".into(), "power".into()];
            cfg.show_memory = false;
        }
        "hacker" => {
            cfg.style = "islands".into();
            cfg.radius = 0;
            cfg.module_radius = 0;
            cfg.margin_x = 6;
            cfg.margin_y = 4;
            cfg.spacing = 4;
            cfg.module_padding = 8;
            cfg.opacity = 95;
            cfg.border_width = 1;
            cfg.font_family = "monospace".into();
            cfg.font_weight = 600;
            cfg.separator_style = "pipe".into();
            cfg.ws_style = "roman".into();
            cfg.ws_active = "outline".into();
            cfg.clock_style = "seconds".into();
            cfg.memory_style = "gib".into();
            cfg.cpu_style = "label".into();
            cfg.network_style = "full".into();
            cfg.bg_color = "#0d1117".into();
            cfg.module_bg = "#161b22".into();
            cfg.fg_color = "#d2f8d2".into();
            cfg.accent_color = "#22c55e".into();
            cfg.border_color = "#22c55e".into();
            cfg.memory_color = "#38bdf8".into();
            cfg.custom_layout = true;
            cfg.modules_left = vec!["launcher".into(), "workspaces".into(), "taskbar".into()];
            cfg.modules_center = vec!["clock".into()];
            cfg.modules_right = vec![
                "cpu".into(),
                "memory".into(),
                "disk".into(),
                "temperature".into(),
                "kbd".into(),
                "network".into(),
                "audio".into(),
                "power".into(),
            ];
            cfg.launcher_text = "APPS".into();
            cfg.launcher_only_text = true;
        }
        _ => {}
    }
}

pub fn separator_glyph(style: &str) -> &'static str {
    match style {
        "pipe" => "|",
        "dot" => "·",
        "slash" => "/",
        _ => "",
    }
}

/// Resolve the effective screen edge occupied by the dock.
pub fn dock_edge_for(panel_pos: &str, dock_pos: &str) -> &'static str {
    match dock_pos {
        "top" => "top",
        "bottom" => "bottom",
        "left" => "left",
        "right" => "right",
        _ => match panel_pos {
            "left" => "right",
            "right" => "left",
            "bottom" => "top",
            _ => "bottom",
        },
    }
}

pub fn dock_state_path() -> Option<PathBuf> {
    std::env::var_os("PLUME_RUNTIME")
        .filter(|s| !s.is_empty())
        .map(|rt| PathBuf::from(rt).join("dock-state"))
}

pub fn write_dock_state(visible: bool) {
    if let Some(path) = dock_state_path() {
        let state = if visible { "visible\n" } else { "hidden\n" };
        let _ = write_changed(&path, state);
    }
}

pub fn load_dock_hidden(cfg: &PanelConfig) -> bool {
    if !cfg.dock_enabled {
        return true;
    }
    let Some(path) = dock_state_path() else {
        return false;
    };
    match fs::read_to_string(path) {
        Ok(text) => text.trim() == "hidden",
        Err(_) => false,
    }
}

/// Truncate a string by Unicode scalar values (never splits UTF-8 / Cyrillic bytes).
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

pub fn hex_with_alpha(hex: &str, opacity_pct: i64) -> String {
    let hex = if valid_hex(hex) { hex } else { "#16181c" };
    let alpha_byte = ((255.0 * (opacity_pct.clamp(0, 100) as f64) / 100.0).round() as i64).clamp(0, 255);
    if alpha_byte >= 255 {
        return hex.to_owned();
    }
    let br = u8::from_str_radix(&hex[1..3], 16).unwrap_or(22);
    let bg = u8::from_str_radix(&hex[3..5], 16).unwrap_or(24);
    let bb = u8::from_str_radix(&hex[5..7], 16).unwrap_or(28);
    format!("rgba({br}, {bg}, {bb}, {:.3})", (alpha_byte as f64) / 255.0)
}

pub fn parse_gtk_palette(css: &str) -> HashMap<String, String> {
    let mut colors = HashMap::new();
    for line in css.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("@define-color plume_") else {
            continue;
        };
        let Some((name, val_part)) = rest.split_once(' ') else {
            continue;
        };
        let val = val_part.trim().trim_end_matches(';');
        if valid_hex(val) {
            colors.insert(name.to_owned(), val.to_owned());
        }
    }
    colors
}

pub fn load_panel_palette() -> HashMap<String, String> {
    let t = crate::ui::theme();
    let seed = crate::ui::wallpaper_seed_for(&t);
    let mut p = crate::style::build_style_palette(
        &crate::root_dir(),
        &t.style,
        &t.mode,
        &t.accent,
        &t.tint,
        seed.as_deref(),
    );
    let large = crate::runtime::preferences("accessibility.ini")
        .get("large_text")
        .is_some_and(|v| v == "true");
    p.insert("family".into(), crate::ui::effective_ui_font(&t.style));
    p.insert("pixels".into(), if large { "18" } else { "14" }.into());
    p
}

/// Build the GTK4 CSS shared between `plume-panel` and the live preview in `plume-settings`.
pub fn build_panel_css(cfg: &PanelConfig, p: &HashMap<String, String>, compact: bool) -> String {
    let pick = |ov: &str, key: &str, fallback: &str| -> String {
        if !ov.is_empty() {
            ov.to_owned()
        } else {
            p.get(key).cloned().unwrap_or_else(|| fallback.to_owned())
        }
    };
    let mode = p.get("mode").map(String::as_str).unwrap_or("dark");
    let style_id = p.get("style").map(String::as_str).unwrap_or("plume");
    let is_light = mode == "light";
    let base_hex = pick(&cfg.bg_color, "base", "#16181c");
    let border_hex = pick(&cfg.border_color, "border", "#383c43");
    let hover_hex = pick(&cfg.hover_color, "hover", "#33373e");
    let fg_hex = pick(&cfg.fg_color, "fg", "#f1f2f4");
    let muted_hex = p.get("muted").map(String::as_str).unwrap_or("#adb3bd");
    let accent_hex = pick(&cfg.accent_color, "accent", "#2f7fe6");
    let on_accent_hex = if !cfg.accent_color.is_empty() {
        let black = crate::palette::contrast_ratio(&accent_hex, "#000000");
        let white = crate::palette::contrast_ratio(&accent_hex, "#ffffff");
        if black > white { "#000000" } else { "#ffffff" }
    } else {
        p.get("on_accent").map(String::as_str).unwrap_or("#ffffff")
    };
    let signal_hex = p.get("signal").map(String::as_str).unwrap_or(&accent_hex);
    let danger_hex = p.get("danger").map(String::as_str).unwrap_or("#ff9397");
    let module_bg_hex = if cfg.module_bg.is_empty() {
        base_hex.clone()
    } else {
        cfg.module_bg.clone()
    };
    let warning_hex = if mode == "light" { "#925400" } else { "#f1bf6a" };

    let base_color = hex_with_alpha(&base_hex, cfg.opacity);
    let module_bg_color = hex_with_alpha(&module_bg_hex, cfg.opacity);

    let scale_f = cfg.scale.clamp(75, 150) as f64 / 100.0;
    let sc = |v: i64| -> i64 { ((v as f64) * scale_f).round().max(0.0) as i64 };
    let font_fam = if cfg.font_family.is_empty() {
        p.get("family").map(String::as_str).unwrap_or("Adwaita Sans")
    } else {
        cfg.font_family.as_str()
    };
    let base_px = p
        .get("pixels")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(14);
    let font_px = if cfg.font_size > 0 {
        sc(cfg.font_size.clamp(10, 22)).max(9)
    } else {
        sc(base_px).max(9)
    };
    let normal_pad = sc(cfg.module_padding).max(2);
    let compact_pad = sc((cfg.module_padding / 2).max(2)).max(2);
    let mod_pad = if compact { compact_pad } else { normal_pad };
    let mod_rad = sc(cfg.module_radius);
    let bar_rad = if cfg.style == "capsule" && cfg.radius == 0 {
        sc(20)
    } else {
        sc(cfg.radius)
    };
    let bw = cfg.border_width.clamp(0, 4);
    let vertical = matches!(cfg.position.as_str(), "left" | "right");
    let min_bar_h = ((40 + cfg.height_extra) as f64 * scale_f).round().max(24.0) as i64;
    let min_bar_w = ((48 + cfg.height_extra) as f64 * scale_f).round().max(32.0) as i64;
    let weight_rule = if cfg.font_weight > 0 {
        format!("font-weight: {};", cfg.font_weight)
    } else {
        String::new()
    };
    let border_expr = if bw > 0 {
        format!("{bw}px solid {border_hex}")
    } else {
        "none".to_owned()
    };
    let bar_chrome = match cfg.style.as_str() {
        "islands" => "background: transparent; border: none; border-radius: 0;".to_owned(),
        "floating" | "capsule" => {
            format!("background: {base_color}; border: {border_expr}; border-radius: {bar_rad}px;")
        }
        _ => {
            let side = match cfg.position.as_str() {
                "bottom" => "border-top",
                "left" => "border-right",
                "right" => "border-left",
                _ => "border-bottom",
            };
            let bdr = if bw > 0 {
                format!("{side}: {border_expr};")
            } else {
                "border: none;".to_owned()
            };
            format!("background: {base_color}; {bdr} border-radius: {bar_rad}px;")
        }
    };
    let ws_active_css = if style_id == "nothing" {
        format!(
            ".plume-panel-ws.active {{ background-image: none; background-color: {fg_hex}; \
             color: {base_hex}; border: 1px solid {signal_hex}; font-weight: 600; }}"
        )
    } else if style_id == "material-you" {
        // Active Material You workspace draws the 9-lobe scalloped M3 Expressive badge in Cairo.
        ".plume-panel-ws.active { background: transparent; border-color: transparent; box-shadow: none; }".to_owned()
    } else if style_id == "liquid-glass" && cfg.ws_active == "pill" {
        let pill_bg = if is_light {
            "rgba(0, 0, 0, 0.10)"
        } else {
            "rgba(255, 255, 255, 0.18)"
        };
        let pill_rim = if is_light {
            "rgba(255, 255, 255, 0.78)"
        } else {
            "rgba(255, 255, 255, 0.22)"
        };
        format!(
            ".plume-panel-ws.active {{ background: {pill_bg}; color: {fg_hex}; \
             box-shadow: inset 0 1px 0 {pill_rim}; font-weight: 600; }}"
        )
    } else if style_id == "apple-classic" && cfg.ws_active == "pill" {
        let pill_bg = if is_light {
            "rgba(0, 0, 0, 0.10)"
        } else {
            "rgba(255, 255, 255, 0.16)"
        };
        format!(
            ".plume-panel-ws.active {{ background: {pill_bg}; color: {fg_hex}; font-weight: 600; }}"
        )
    } else {
        match cfg.ws_active.as_str() {
            "pill" => format!(
                ".plume-panel-ws.active {{ background: {accent_hex}; color: {on_accent_hex}; }}"
            ),
            "outline" => format!(
                ".plume-panel-ws.active {{ background: alpha({accent_hex}, 0.16); border: 1px solid {accent_hex}; color: {fg_hex}; }}"
            ),
            _ => {
                let (sz, pos) = match cfg.position.as_str() {
                    "bottom" => ("16px 3px", "center top"),
                    "left" => ("3px 16px", "right center"),
                    "right" => ("3px 16px", "left center"),
                    _ => ("16px 3px", "center bottom"),
                };
                format!(
                    ".plume-panel-ws.active {{ \
                     background-image: image(@pp_highlight); \
                     background-repeat: no-repeat; \
                     background-size: {sz}; \
                     background-position: {pos}; \
                     color: {fg_hex}; font-weight: 600; }}"
                )
            }
        }
    };
    let style_extra_css = match style_id {
        "liquid-glass" => {
            let rim = if is_light { "rgba(255,255,255,0.78)" } else { "rgba(255,255,255,0.22)" };
            let shd = if is_light { "rgba(0,0,0,0.12)" } else { "rgba(0,0,0,0.42)" };
            let edg = if is_light { "rgba(255,255,255,0.48)" } else { "rgba(255,255,255,0.14)" };
            if cfg.style == "flat" {
                format!(
                    ".plume-panel-bar {{ border: none; box-shadow: inset 0 -1px 0 {edg}; font-weight: 500; }}\n"
                )
            } else {
                format!(
                    ".plume-panel-bar {{ border-color: {edg}; box-shadow: inset 0 1px 0 {rim}, 0 6px 20px {shd}; }}\n"
                )
            }
        }
        "apple-classic" => {
            let sep = if is_light { "rgba(0,0,0,0.09)" } else { "rgba(255,255,255,0.10)" };
            format!(".plume-panel-bar {{ border-bottom-color: {sep}; font-weight: 500; }}\n")
        }
        "nothing" => format!(
            ".plume-panel-clock, .plume-panel-memory, .plume-panel-cpu, .plume-panel-temp, \
             .plume-panel-disk, .plume-panel-battery, .plume-panel-ws, .plume-panel-kbd \
             {{ font-family: \"JetBrains Mono\", \"Adwaita Mono\", monospace; }}\n\
             .plume-panel-kbd.caps {{ color: #ffffff; background: {signal_hex}; }}\n\
             .plume-panel-bar {{ box-shadow: none; }}\n"
        ),
        "fluent" => {
            let stroke = if is_light { "rgba(0,0,0,0.08)" } else { "rgba(255,255,255,0.08)" };
            format!(".plume-panel-bar {{ border-color: {stroke}; }}\n")
        }
        _ => String::new(),
    };
    let island_css = if cfg.style == "islands" {
        format!(
            ".plume-panel-mod, .plume-panel-ws, .plume-panel-task, .plume-panel-tray-item {{ \
             background: {module_bg_color}; border: {border_expr}; border-radius: {mod_rad}px; }}"
        )
    } else {
        String::new()
    };
    let mem_custom_css = if !cfg.memory_color.is_empty() {
        format!(
            ".plume-panel-memory:not(.warning):not(.critical) {{ color: {}; }}",
            cfg.memory_color
        )
    } else {
        String::new()
    };
    let dim_rule = if vertical {
        format!("min-width: {min_bar_w}px; padding: {}px 0;", sc(4).max(2))
    } else {
        format!("min-height: {min_bar_h}px; padding: 0 {}px;", sc(4).max(2))
    };
    let mod_my = if min_bar_h <= 30 { 2 } else { sc(4).max(2) };
    let mod_h = (min_bar_h - mod_my * 2).clamp(20, sc(26).max(20));
    let mod_geom = if vertical {
        format!("min-width: {}px; min-height: {}px; padding: {}px 0; margin: 0 {}px;", sc(36).max(24), sc(26).max(20), sc(2).max(1), sc(4).max(2))
    } else {
        format!("min-height: {mod_h}px; padding: 0 {mod_pad}px; margin: {mod_my}px 0;")
    };
    let clock_pad = if vertical {
        format!("padding: {}px 0;", sc(2).max(1))
    } else {
        format!("padding: 0 {}px;", mod_pad + 2)
    };
    let compact_css = if !vertical && !compact {
        format!(
            ".plume-panel-bar.compact .plume-panel-mod {{ padding: 0 {compact_pad}px; }}\n\
             .plume-panel-bar.compact .plume-panel-clock {{ padding: 0 {}px; }}\n",
            compact_pad + 2
        )
    } else {
        String::new()
    };
    let ws_min = if vertical {
        format!("min-width: {}px; min-height: {}px;", sc(34).max(24), sc(24).max(18))
    } else if cfg.ws_style == "dots" {
        let sz = sc(24).max(18).min(mod_h);
        format!("min-width: {sz}px; min-height: {sz}px; margin: {mod_my}px 1px; padding: 0; border-radius: 9999px;")
    } else {
        format!("min-width: {}px; min-height: {mod_h}px;", sc(28).max(20))
    };
    let mod_hover_bg = match style_id {
        "liquid-glass" => {
            if is_light {
                "rgba(0, 0, 0, 0.08)"
            } else {
                "rgba(255, 255, 255, 0.14)"
            }
        }
        "apple-classic" => {
            if is_light {
                "rgba(0, 0, 0, 0.08)"
            } else {
                "rgba(255, 255, 255, 0.13)"
            }
        }
        _ => hover_hex.as_str(),
    };

    format!(
        "@define-color pp_base {base_hex};\n\
         @define-color pp_fg {fg_hex};\n\
         @define-color pp_muted {muted_hex};\n\
         @define-color pp_accent {accent_hex};\n\
         @define-color pp_highlight mix({accent_hex}, {fg_hex}, 0.34);\n\
         @define-color pp_hover {hover_hex};\n\
         @define-color pp_border {border_hex};\n\
         @define-color pp_warning {warning_hex};\n\
         @define-color pp_danger {danger_hex};\n\
         window.plume-panel-win {{ background: transparent; box-shadow: none; }}\n\
         .plume-panel-bar {{\n\
           font-family: \"{font_fam}\", \"Symbols Nerd Font\", sans-serif;\n\
           font-size: {font_px}px;\n\
           {weight_rule}\n\
           color: {fg_hex};\n\
           {bar_chrome}\n\
           {dim_rule}\n\
         }}\n\
         .plume-panel-mod, .plume-panel-ws, .plume-panel-task, .plume-panel-tray-item {{\n\
           background: transparent;\n\
           color: {fg_hex};\n\
           border: 1px solid transparent;\n\
           border-radius: {mod_rad}px;\n\
           box-shadow: none;\n\
           font-feature-settings: \"tnum\";\n\
           {mod_geom}\n\
         }}\n\
         .plume-panel-ws {{ color: {muted_hex}; font-weight: 500; padding: 0; {ws_min} }}\n\
         .plume-panel-task {{ color: {muted_hex}; padding: 0 {}px; }}\n\
         .plume-panel-task.active {{ color: {fg_hex}; background: alpha({accent_hex}, 0.22); }}\n\
         .plume-panel-task.minimized {{ opacity: 0.65; }}\n\
         .plume-panel-clock {{ font-weight: 500; {clock_pad} }}\n\
         .plume-panel-memory, .plume-panel-kbd {{ font-size: 0.93em; font-weight: 500; }}\n\
         .plume-panel-kbd.caps {{ color: @pp_highlight; }}\n\
         .plume-panel-sep {{ color: alpha({muted_hex}, 0.55); padding: 0 2px; }}\n\
         .plume-panel-icon {{ font-family: \"Symbols Nerd Font\", sans-serif; font-size: 1.12em; }}\n\
         .plume-panel-memory.warning, .plume-panel-cpu.warning, .plume-panel-temp.critical, .plume-panel-battery.warning {{ color: {warning_hex}; }}\n\
         .plume-panel-memory.critical, .plume-panel-cpu.critical, .plume-panel-battery.critical:not(.charging) {{ background: alpha({danger_hex}, 0.14); color: {danger_hex}; }}\n\
         .plume-panel-audio.muted, .plume-panel-network.disconnected {{ color: {muted_hex}; }}\n\
         .plume-panel-tray-item {{ padding: 0 4px; }}\n\
         .plume-panel-tray-item.passive {{ opacity: 0.65; }}\n\
         .plume-panel-tray-item.needs-attention {{ color: @pp_warning; }}\n\
         .plume-panel-mpris {{ border-radius: {mod_rad}px; }}\n\
         .plume-panel-mpris-btn {{ padding: 0 4px; min-width: {}px; font-family: \"Symbols Nerd Font\", sans-serif; }}\n\
         .plume-panel-mpris-title {{ padding: 0 {}px; font-size: 0.93em; }}\n\
         {compact_css}\
         {island_css}\n\
         {ws_active_css}\n\
         {style_extra_css}\n\
         {mem_custom_css}\n\
         .plume-panel-mod:hover, .plume-panel-ws:hover, .plume-panel-task:hover, .plume-panel-tray-item:hover {{\n\
           color: {fg_hex};\n\
           background-color: {mod_hover_bg};\n\
         }}\n\
         .plume-panel-power:hover {{\n\
           background: alpha({danger_hex}, 0.18);\n\
           color: {danger_hex};\n\
         }}\n",
        sc(6).max(3),
        sc(22).max(18),
        sc(6).max(3),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_legacy_show_memory_behave_correctly() {
        let cfg = parse_panel_ini("position=bottom\nscale=110\n");
        assert_eq!(cfg.position, "bottom");
        assert_eq!(cfg.scale, 110);
        assert!(!cfg.custom_layout);
        assert!(cfg.contains_module("memory"));

        let no_mem = parse_panel_ini("show_memory=false\n");
        assert!(!no_mem.contains_module("memory"));
    }

    #[test]
    fn roundtrip_and_deduplication_and_validation() {
        let mut cfg = PanelConfig::default();
        apply_preset(&mut cfg, "hacker");
        let text = cfg.to_ini();
        let parsed = parse_panel_ini(&text);
        assert_eq!(parsed.style, "islands");
        assert_eq!(parsed.ws_style, "roman");
        assert_eq!(parsed.accent_color, "#22c55e");
        assert_eq!(parsed.launcher_text, "APPS");
        assert!(parsed.launcher_only_text);
        assert!(parsed.contains_module("cpu"));
        assert!(parsed.contains_module("disk"));

        let hostile = parse_panel_ini(
            "modules_left=launcher,launcher,evil,workspaces\n\
             modules_right=workspaces,memory,memory\n\
             bg_color=not-hex\n\
             font_family=Evil\";}\n\
             disk_path=../../etc passwd\n\
             radius=999\n\
             memory_interval=0\n",
        );
        assert_eq!(hostile.modules_left, vec!["launcher", "workspaces"]);
        assert_eq!(hostile.modules_right, vec!["memory"]);
        assert_eq!(hostile.bg_color, "");
        assert_eq!(hostile.font_family, "");
        assert_eq!(hostile.disk_path, "/");
        assert_eq!(hostile.radius, 28);
        assert_eq!(hostile.memory_interval, 1);
    }

    #[test]
    fn taskbar_modes_migrate_and_roundtrip() {
        let mut cfg = PanelConfig::default();
        assert_eq!(cfg.taskbar_mode(), "off");

        for mode in ["icons", "titles", "both"] {
            cfg.set_taskbar_mode(mode);
            assert_eq!(cfg.taskbar_mode(), mode);
            assert_eq!(cfg.modules_left, vec!["launcher", "workspaces", "taskbar"]);
            let parsed = parse_panel_ini(&cfg.to_ini());
            assert_eq!(parsed.taskbar_mode(), mode);
        }

        cfg.set_taskbar_mode("off");
        assert_eq!(cfg.taskbar_mode(), "off");
        assert!(!cfg.contains_module("taskbar"));
        let parsed_off = parse_panel_ini(&cfg.to_ini());
        assert_eq!(parsed_off.taskbar_mode(), "off");

        let legacy_icons = parse_panel_ini("modules_left=launcher,taskbar\ntaskbar_icons_only=true\n");
        assert_eq!(legacy_icons.taskbar_mode(), "icons");

        let legacy_titles = parse_panel_ini("modules_left=launcher,taskbar\ntaskbar_icons_only=false\n");
        assert_eq!(legacy_titles.taskbar_mode(), "titles");

        let explicit_off = parse_panel_ini("modules_left=launcher,taskbar\ntaskbar_style=off\n");
        assert_eq!(explicit_off.taskbar_mode(), "off");
    }

    #[test]
    fn dock_settings_edge_and_unicode_truncation() {
        let ini = "position=left\ndock_enabled=false\ndock_position=top\ndock_shape=rounded\ndock_radius=99\ndock_margin=30\ndock_autohide=true\ndock_icon_size=99\ndock_opacity=75\ntaskbar_only_when_dock_hidden=true\n";
        let cfg = parse_panel_ini(ini);
        assert!(!cfg.dock_enabled);
        assert_eq!(cfg.dock_position, "top");
        assert_eq!(cfg.dock_shape, "rounded");
        assert_eq!(cfg.dock_radius, 48);
        assert_eq!(cfg.dock_margin, 24);
        assert!(cfg.dock_autohide);
        assert_eq!(cfg.dock_icon_size, 64);
        assert_eq!(cfg.dock_opacity, 75);
        assert!(cfg.taskbar_only_when_dock_hidden);

        let rt = parse_panel_ini(&cfg.to_ini());
        assert!(!rt.dock_enabled);
        assert_eq!(rt.dock_position, "top");
        assert_eq!(rt.dock_shape, "rounded");
        assert_eq!(rt.dock_radius, 48);
        assert_eq!(rt.dock_margin, 24);
        assert!(rt.dock_autohide);
        assert_eq!(rt.dock_icon_size, 64);
        assert!(rt.taskbar_only_when_dock_hidden);

        let bad_shape = parse_panel_ini("dock_shape=hexagon\ndock_radius=-5\ndock_margin=-2\n");
        assert_eq!(bad_shape.dock_shape, "auto");
        assert_eq!(bad_shape.dock_radius, 0);
        assert_eq!(bad_shape.dock_margin, 0);

        assert_eq!(dock_edge_for("top", "opposite"), "bottom");
        assert_eq!(dock_edge_for("bottom", "opposite"), "top");
        assert_eq!(dock_edge_for("left", "opposite"), "right");
        assert_eq!(dock_edge_for("right", "opposite"), "left");
        assert_eq!(dock_edge_for("top", "left"), "left");

        // Must never split UTF-8 Cyrillic characters!
        assert_eq!(truncate_chars("Привет мир", 20), "Привет мир");
        assert_eq!(truncate_chars("Файловый менеджер Plume", 10), "Файловый …");
        assert_eq!(truncate_chars("Привет", 6), "Привет");
        assert_eq!(truncate_chars("Привет!", 6), "Приве…");

        let css = build_panel_css(&cfg, &HashMap::new(), false);
        assert!(css.contains(".plume-panel-bar"));
        assert!(css.contains(".plume-panel-ws.active"));
    }

    #[test]
    fn apple_menu_bars_keep_slim_height_and_translucent_hover() {
        for (style, ws_style) in [("liquid-glass", "dots"), ("apple-classic", "numbers")] {
            let cfg = PanelConfig {
                style: "flat".into(),
                height_extra: -12,
                ws_style: ws_style.into(),
                ws_active: "pill".into(),
                ..PanelConfig::default()
            };
            let mut p = HashMap::new();
            p.insert("style".into(), style.into());
            p.insert("mode".into(), "dark".into());
            let css = build_panel_css(&cfg, &p, false);
            assert!(css.contains("min-height: 28px;"), "{style}: expected 28px menu bar");
            assert!(css.contains("min-height: 24px;"), "{style}: expected <=24px module height");
            assert!(css.contains("background-color: rgba(255, 255, 255, 0.1"), "{style}: expected translucent hover");
        }
    }
}
