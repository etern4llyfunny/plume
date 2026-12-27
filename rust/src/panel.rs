//! Shared Waybar panel customization model, presets, validation, and INI persistence.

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
    pub dock_opacity: i64,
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
            dock_opacity: 100,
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
        let mut cfg = Self::default();

        cfg.position = sanitize_choice(get("position"), PANEL_POSITIONS, "top");
        cfg.logo = normalize_panel_logo(get("logo")).to_owned();
        cfg.logo_file = valid_custom_logo_path(get("logo_file"));
        cfg.scale = sanitize_percent_strict(get("scale"), 75, 150);
        cfg.opacity = sanitize_percent_strict(get("opacity"), 20, 100);
        cfg.dock_opacity = sanitize_percent_strict(get("dock_opacity"), 20, 100);
        cfg.show_memory = get("show_memory") != Some("false");
        cfg.launcher_scale = sanitize_percent_strict(get("launcher_scale"), 75, 150);
        cfg.launcher_opacity = sanitize_percent_strict(get("launcher_opacity"), 20, 100);
        cfg.popup_mode = if get("popup_mode") == Some("individual") {
            "individual".into()
        } else {
            "global".into()
        };
        cfg.popup_scale = sanitize_percent_strict(get("popup_scale"), 75, 150);
        cfg.popup_opacity = sanitize_percent_strict(get("popup_opacity"), 20, 100);
        for (i, id) in ["net", "audio", "control", "power"].iter().enumerate() {
            cfg.popup_scales[i] = sanitize_int(get(&format!("{id}_scale")), cfg.popup_scale, 75, 150);
            cfg.popup_opacities[i] =
                sanitize_int(get(&format!("{id}_opacity")), cfg.popup_opacity, 20, 100);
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
        }
    }

    pub fn to_ini(&self) -> String {
        let mut out = format!(
            "position={}\nlogo={}\nscale={}\nopacity={}\ndock_opacity={}\n\
             show_memory={}\nlauncher_scale={}\nlauncher_opacity={}\n\
             popup_mode={}\npopup_scale={}\npopup_opacity={}\n",
            self.position,
            self.logo,
            self.scale.clamp(75, 150),
            self.opacity.clamp(20, 100),
            self.dock_opacity.clamp(20, 100),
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
            self.memory_crit.clamp(50, 100),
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
        write_changed(&config_dir().join("panel.ini"), &self.to_ini())
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

pub fn load_custom_css() -> String {
    let path = config_dir().join(CUSTOM_CSS_FILE);
    let Ok(bytes) = fs::read(path) else {
        return String::new();
    };
    let slice = if bytes.len() > MAX_CUSTOM_CSS_BYTES {
        &bytes[..MAX_CUSTOM_CSS_BYTES]
    } else {
        &bytes
    };
    String::from_utf8_lossy(slice).into_owned()
}

pub fn save_custom_css(css: &str) -> Result<(), String> {
    let path = config_dir().join(CUSTOM_CSS_FILE);
    let trimmed = css.trim();
    if trimmed.is_empty() {
        if path.exists() {
            let _ = fs::remove_file(path);
        }
        return Ok(());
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
    let dock_opacity = cfg.dock_opacity;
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
    cfg.dock_opacity = dock_opacity;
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
}
