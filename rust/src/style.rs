//! System design language registry (official HIG / M3 / One UI / Nothing / Fluent 2 specs).

use crate::palette;
use std::{collections::HashMap, fs, path::Path};

pub struct StyleSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub css_file: Option<&'static str>,

    // Typography (ordered fallbacks; validated against installed fonts).
    pub ui_fonts: &'static [&'static str],
    pub mono_fonts: &'static [&'static str],

    // System icon themes (open-source equivalents; resolved against local/system dirs).
    pub icon_theme_dark: &'static str,
    pub icon_theme_light: &'static str,

    // Default accents (used when applying the style).
    pub accent_light: &'static str,
    pub accent_dark: &'static str,
    pub default_mode: &'static str,
    pub dynamic_from_wallpaper: bool,

    // Dedicated light/dark wallpaper filenames inside `assets/`.
    pub wallpaper_dark: &'static str,
    pub wallpaper_light: &'static str,

    // Wayfire motion language (applied unless reduce_motion=true).
    pub anim_open: &'static str,
    pub anim_close: &'static str,
    pub anim_minimize: &'static str,
    pub anim_duration: &'static str,
    pub anim_zoom_duration: &'static str,
    pub anim_fade_duration: &'static str,
    pub anim_squeeze_duration: &'static str,
    pub anim_grid_duration: &'static str,
    pub anim_scale_duration: &'static str,
    pub anim_expo_duration: &'static str,
    pub anim_vswitch_duration: &'static str,
    pub anim_switcher_speed: &'static str,

    // Wayfire blur plugin configuration.
    pub blur_enabled: bool,
    pub blur_method: &'static str,
    pub blur_offset: &'static str,
    pub blur_degrade: &'static str,
    pub blur_iterations: &'static str,
    pub blur_saturation: &'static str,
    pub blur_alpha_threshold: &'static str,
    pub blur_alpha_exponent: &'static str,

    // plumedecor window decoration & GLSL shape configuration.
    pub title_height: i64,
    pub border_size: i64,
    pub corner_radius: i64,
    pub corner_power: &'static str, // 2.0 = circular arc, 4.0 = continuous squircle
    pub button_order: &'static str,
    pub button_side: &'static str,  // "right" | "left"
    pub button_style: &'static str, // "plume" | "traffic" | "material" | "oneui" | "nothing" | "fluent"
    pub rim_style: &'static str,    // "none" | "specular" | "hairline"
    pub titlebar_alpha: i64,        // 25..=100
    pub border_style: &'static str, // "solid" | "none" | "dashed"
    pub win_active_opacity: i64,
    pub win_inactive_opacity: i64,

    // Panel / dock / popup / notification defaults.
    pub panel_position: &'static str,
    pub panel_style: &'static str,
    pub panel_radius: i64,
    pub panel_module_radius: i64,
    pub panel_margin_x: i64,
    pub panel_margin_y: i64,
    pub panel_spacing: i64,
    pub panel_module_padding: i64,
    pub panel_opacity: i64,
    pub panel_border_width: i64,
    pub panel_height_extra: i64,
    pub panel_ws_style: &'static str,
    pub panel_ws_active: &'static str,
    pub panel_separator_style: &'static str,
    pub dock_enabled: bool,
    pub dock_position: &'static str,
    pub dock_opacity: i64,
    pub dock_icon_size: i64,
    pub popup_opacity: i64,
    pub launcher_opacity: i64,
    pub mako_radius: i64,
    pub mako_border_size: i64,
    pub mako_opacity: i64,
}

pub const STYLES: &[StyleSpec] = &[
    StyleSpec {
        id: "plume",
        name: "Plume",
        subtitle: "Стандартный",
        css_file: None,
        ui_fonts: &["Adwaita Sans", "Inter", "Inter Variable", "Noto Sans"],
        mono_fonts: &["Adwaita Mono", "JetBrains Mono", "Liberation Mono"],
        icon_theme_dark: "Papirus-Dark",
        icon_theme_light: "Papirus-Light",
        accent_light: "#2f7fe6",
        accent_dark: "#2f7fe6",
        default_mode: "dark",
        dynamic_from_wallpaper: false,
        wallpaper_dark: "flight-dark.png",
        wallpaper_light: "flight-light.png",
        anim_open: "fade",
        anim_close: "fade",
        anim_minimize: "zoom",
        anim_duration: "220ms circle",
        anim_zoom_duration: "180ms circle",
        anim_fade_duration: "180ms linear",
        anim_squeeze_duration: "200ms circle",
        anim_grid_duration: "220ms circle",
        anim_scale_duration: "180ms circle",
        anim_expo_duration: "200ms circle",
        anim_vswitch_duration: "180ms circle",
        anim_switcher_speed: "180ms circle",
        blur_enabled: false,
        blur_method: "kawase",
        blur_offset: "1.7",
        blur_degrade: "3",
        blur_iterations: "2",
        blur_saturation: "1.0",
        blur_alpha_threshold: "0.5",
        blur_alpha_exponent: "1.0",
        title_height: 40,
        border_size: 1,
        corner_radius: 12,
        corner_power: "2.0",
        button_order: "minimize maximize close",
        button_side: "right",
        button_style: "plume",
        rim_style: "none",
        titlebar_alpha: 100,
        border_style: "solid",
        win_active_opacity: 100,
        win_inactive_opacity: 100,
        panel_position: "top",
        panel_style: "flat",
        panel_radius: 0,
        panel_module_radius: 8,
        panel_margin_x: 0,
        panel_margin_y: 0,
        panel_spacing: 2,
        panel_module_padding: 8,
        panel_opacity: 100,
        panel_border_width: 1,
        panel_height_extra: 0,
        panel_ws_style: "numbers",
        panel_ws_active: "underline",
        panel_separator_style: "none",
        dock_enabled: true,
        dock_position: "bottom",
        dock_opacity: 90,
        dock_icon_size: 32,
        popup_opacity: 100,
        launcher_opacity: 100,
        mako_radius: 12,
        mako_border_size: 1,
        mako_opacity: 100,
    },
    StyleSpec {
        // Apple Liquid Glass (iOS 26 / macOS 26 Tahoe HIG):
        // Optical lensing/blur ONLY on floating navigation/control layers; crisp opaque content.
        id: "liquid-glass",
        name: "Liquid Glass",
        subtitle: "macOS / iOS 26 HIG",
        css_file: Some("styles/liquid-glass.css"),
        ui_fonts: &["SF Pro Text", "Inter", "Inter Variable", "Onest", "Adwaita Sans"],
        mono_fonts: &["SF Mono", "JetBrains Mono", "Adwaita Mono"],
        icon_theme_dark: "WhiteSur-dark",
        icon_theme_light: "WhiteSur-light",
        accent_light: "#007aff",
        accent_dark: "#0a84ff",
        default_mode: "dark",
        dynamic_from_wallpaper: false,
        wallpaper_dark: "wall-liquid-glass-dark.png",
        wallpaper_light: "wall-liquid-glass-light.png",
        anim_open: "plume-liquid-glass",
        anim_close: "plume-liquid-glass",
        anim_minimize: "plume-liquid-glass",
        anim_duration: "340ms sigmoid",
        anim_zoom_duration: "340ms sigmoid",
        anim_fade_duration: "190ms sigmoid",
        anim_squeeze_duration: "360ms sigmoid",
        anim_grid_duration: "330ms cubic-bezier 0.30 0.10 0.22 1.00",
        anim_scale_duration: "260ms sigmoid",
        anim_expo_duration: "280ms sigmoid",
        anim_vswitch_duration: "300ms sigmoid",
        anim_switcher_speed: "220ms sigmoid",
        blur_enabled: true,
        blur_method: "kawase",
        blur_offset: "2.4",
        blur_degrade: "2",
        blur_iterations: "3",
        blur_saturation: "1.35",
        blur_alpha_threshold: "0.52",
        blur_alpha_exponent: "4.0",
        title_height: 38,
        border_size: 1,
        corner_radius: 22,
        corner_power: "4.0",
        button_order: "close minimize maximize",
        button_side: "left",
        button_style: "traffic",
        rim_style: "specular",
        titlebar_alpha: 72,
        border_style: "solid",
        win_active_opacity: 100,
        win_inactive_opacity: 98,
        panel_position: "top",
        panel_style: "flat",
        panel_radius: 0,
        panel_module_radius: 10,
        panel_margin_x: 0,
        panel_margin_y: 0,
        panel_spacing: 2,
        panel_module_padding: 8,
        panel_opacity: 40,
        panel_border_width: 0,
        panel_height_extra: -12,
        panel_ws_style: "dots",
        panel_ws_active: "pill",
        panel_separator_style: "none",
        dock_enabled: true,
        dock_position: "bottom",
        dock_opacity: 48,
        dock_icon_size: 44,
        popup_opacity: 68,
        launcher_opacity: 72,
        mako_radius: 22,
        mako_border_size: 1,
        mako_opacity: 72,
    },
    StyleSpec {
        // Apple Classic (macOS Sequoia HIG): matte behind-window vibrancy, 12pt squircles, slim menu bar & traffic lights left.
        id: "apple-classic",
        name: "Apple Classic",
        subtitle: "macOS Sequoia HIG",
        css_file: Some("styles/apple-classic.css"),
        ui_fonts: &["SF Pro Text", "Inter", "Inter Variable", "Onest", "Adwaita Sans"],
        mono_fonts: &["SF Mono", "JetBrains Mono", "Adwaita Mono"],
        icon_theme_dark: "WhiteSur-dark",
        icon_theme_light: "WhiteSur-light",
        accent_light: "#007aff",
        accent_dark: "#0a84ff",
        default_mode: "light",
        dynamic_from_wallpaper: false,
        wallpaper_dark: "wall-apple-classic-dark.png",
        wallpaper_light: "wall-apple-classic-light.png",
        anim_open: "plume-sequoia",
        anim_close: "plume-sequoia",
        anim_minimize: "plume-sequoia",
        anim_duration: "230ms sigmoid",
        anim_zoom_duration: "230ms sigmoid",
        anim_fade_duration: "150ms sigmoid",
        anim_squeeze_duration: "300ms sigmoid",
        anim_grid_duration: "260ms cubic-bezier 0.25 0.10 0.25 1.00",
        anim_scale_duration: "210ms sigmoid",
        anim_expo_duration: "240ms sigmoid",
        anim_vswitch_duration: "260ms sigmoid",
        anim_switcher_speed: "180ms sigmoid",
        blur_enabled: true,
        blur_method: "kawase",
        blur_offset: "1.9",
        blur_degrade: "3",
        blur_iterations: "2",
        blur_saturation: "1.18",
        blur_alpha_threshold: "0.68",
        blur_alpha_exponent: "3.5",
        title_height: 30,
        border_size: 1,
        corner_radius: 12,
        corner_power: "4.0",
        button_order: "close minimize maximize",
        button_side: "left",
        button_style: "traffic",
        rim_style: "hairline",
        titlebar_alpha: 90,
        border_style: "solid",
        win_active_opacity: 100,
        win_inactive_opacity: 100,
        panel_position: "top",
        panel_style: "flat",
        panel_radius: 0,
        panel_module_radius: 5,
        panel_margin_x: 0,
        panel_margin_y: 0,
        panel_spacing: 2,
        panel_module_padding: 8,
        panel_opacity: 82,
        panel_border_width: 1,
        panel_height_extra: -12,
        panel_ws_style: "numbers",
        panel_ws_active: "pill",
        panel_separator_style: "none",
        dock_enabled: true,
        dock_position: "bottom",
        dock_opacity: 76,
        dock_icon_size: 42,
        popup_opacity: 86,
        launcher_opacity: 88,
        mako_radius: 16,
        mako_border_size: 1,
        mako_opacity: 86,
    },
    StyleSpec {
        // Google Material 3 / Material You (M3 Expressive):
        // Dynamic tonal palette from wallpaper, tonal elevation (no heavy borders), pill controls,
        // shape scale XS=4 / S=8 / M=12 / L=16 / XL=28 / Full=pill.
        id: "material-you",
        name: "Material You",
        subtitle: "Google Material 3",
        css_file: Some("styles/material-you.css"),
        ui_fonts: &["Roboto Flex", "Roboto", "Noto Sans", "Adwaita Sans"],
        mono_fonts: &["JetBrains Mono", "Noto Sans Mono", "Adwaita Mono"],
        icon_theme_dark: "plume-material-you-dark",
        icon_theme_light: "plume-material-you-light",
        accent_light: "#6750a4",
        accent_dark: "#d0bcff",
        default_mode: "dark",
        dynamic_from_wallpaper: true,
        wallpaper_dark: "wall-material-you-dark.png",
        wallpaper_light: "wall-material-you-light.png",
        anim_open: "plume-m3",
        anim_close: "plume-m3",
        anim_minimize: "plume-m3",
        anim_duration: "360ms sigmoid",
        anim_zoom_duration: "360ms sigmoid",
        anim_fade_duration: "190ms sigmoid",
        anim_squeeze_duration: "260ms sigmoid",
        anim_grid_duration: "260ms sigmoid",
        anim_scale_duration: "240ms sigmoid",
        anim_expo_duration: "260ms sigmoid",
        anim_vswitch_duration: "250ms sigmoid",
        anim_switcher_speed: "200ms sigmoid",
        blur_enabled: false,
        blur_method: "kawase",
        blur_offset: "1.7",
        blur_degrade: "3",
        blur_iterations: "2",
        blur_saturation: "1.0",
        blur_alpha_threshold: "0.5",
        blur_alpha_exponent: "1.0",
        title_height: 44,
        border_size: 0,
        corner_radius: 20,
        corner_power: "2.0",
        button_order: "minimize maximize close",
        button_side: "right",
        button_style: "material",
        rim_style: "none",
        titlebar_alpha: 100,
        border_style: "none",
        win_active_opacity: 100,
        win_inactive_opacity: 100,
        panel_position: "top",
        panel_style: "floating",
        panel_radius: 24,
        panel_module_radius: 16,
        panel_margin_x: 12,
        panel_margin_y: 6,
        panel_spacing: 4,
        panel_module_padding: 12,
        panel_opacity: 100,
        panel_border_width: 0,
        panel_height_extra: 0,
        panel_ws_style: "dots",
        panel_ws_active: "pill",
        panel_separator_style: "none",
        dock_enabled: true,
        dock_position: "bottom",
        dock_opacity: 100,
        dock_icon_size: 38,
        popup_opacity: 100,
        launcher_opacity: 100,
        mako_radius: 20,
        mako_border_size: 0,
        mako_opacity: 100,
    },
    StyleSpec {
        // Samsung One UI 7:
        // #010101 / #171717 dark, #F2F2F2 / #FCFCFC light, #0381FE blue, 26px squircle cards,
        // generous viewing-area breathing room, pill actions, luminous blurred floating panels.
        id: "one-ui",
        name: "One UI 7",
        subtitle: "Samsung One UI",
        css_file: Some("styles/one-ui.css"),
        ui_fonts: &["One UI Sans", "Inter Variable", "Onest", "Open Sans", "Adwaita Sans"],
        mono_fonts: &["JetBrains Mono", "Adwaita Mono"],
        icon_theme_dark: "Tela-circle-blue-dark",
        icon_theme_light: "Tela-circle-blue-light",
        accent_light: "#0381fe",
        accent_dark: "#0381fe",
        default_mode: "dark",
        dynamic_from_wallpaper: false,
        wallpaper_dark: "wall-one-ui-dark.png",
        wallpaper_light: "wall-one-ui-light.png",
        anim_open: "plume-oneui",
        anim_close: "plume-oneui",
        anim_minimize: "plume-oneui",
        anim_duration: "380ms circle",
        anim_zoom_duration: "380ms circle",
        anim_fade_duration: "230ms circle",
        anim_squeeze_duration: "300ms circle",
        anim_grid_duration: "300ms circle",
        anim_scale_duration: "280ms circle",
        anim_expo_duration: "300ms circle",
        anim_vswitch_duration: "300ms circle",
        anim_switcher_speed: "220ms circle",
        blur_enabled: true,
        blur_method: "kawase",
        blur_offset: "2.2",
        blur_degrade: "2",
        blur_iterations: "3",
        blur_saturation: "1.15",
        blur_alpha_threshold: "0.66",
        blur_alpha_exponent: "3.5",
        title_height: 44,
        border_size: 0,
        corner_radius: 26,
        corner_power: "4.0",
        button_order: "minimize maximize close",
        button_side: "right",
        button_style: "oneui",
        rim_style: "none",
        titlebar_alpha: 100,
        border_style: "none",
        win_active_opacity: 100,
        win_inactive_opacity: 100,
        panel_position: "top",
        panel_style: "capsule",
        panel_radius: 24,
        panel_module_radius: 18,
        panel_margin_x: 16,
        panel_margin_y: 8,
        panel_spacing: 6,
        panel_module_padding: 12,
        panel_opacity: 82,
        panel_border_width: 0,
        panel_height_extra: 2,
        panel_ws_style: "dots",
        panel_ws_active: "pill",
        panel_separator_style: "none",
        dock_enabled: true,
        dock_position: "bottom",
        dock_opacity: 80,
        dock_icon_size: 40,
        popup_opacity: 88,
        launcher_opacity: 90,
        mako_radius: 20,
        mako_border_size: 0,
        mako_opacity: 90,
    },
    StyleSpec {
        // Nothing OS Design Language:
        // True OLED #000000 / paper #F4F4F4, monochrome inversion for active states,
        // Nothing Red (#D71921) strictly as functional signal (errors/destructive/caps/dot),
        // thin crisp 1px borders, dashed seams, zero shadows, zero blur, technical mono figures.
        id: "nothing",
        name: "Nothing OS",
        subtitle: "Монохром и сигнал",
        css_file: Some("styles/nothing.css"),
        ui_fonts: &["NType 82", "Inter Variable", "Onest", "Adwaita Sans"],
        mono_fonts: &["JetBrains Mono", "Adwaita Mono", "Liberation Mono"],
        icon_theme_dark: "plume-nothing-dark",
        icon_theme_light: "plume-nothing-light",
        accent_light: "#d71921",
        accent_dark: "#d71921",
        default_mode: "dark",
        dynamic_from_wallpaper: false,
        wallpaper_dark: "wall-nothing-dark.png",
        wallpaper_light: "wall-nothing-light.png",
        anim_open: "plume-nothing",
        anim_close: "plume-nothing",
        anim_minimize: "plume-nothing",
        anim_duration: "110ms linear",
        anim_zoom_duration: "110ms linear",
        anim_fade_duration: "85ms linear",
        anim_squeeze_duration: "75ms linear",
        anim_grid_duration: "100ms linear",
        anim_scale_duration: "100ms linear",
        anim_expo_duration: "100ms linear",
        anim_vswitch_duration: "110ms linear",
        anim_switcher_speed: "80ms linear",
        blur_enabled: false,
        blur_method: "kawase",
        blur_offset: "1.7",
        blur_degrade: "3",
        blur_iterations: "2",
        blur_saturation: "1.0",
        blur_alpha_threshold: "0.5",
        blur_alpha_exponent: "1.0",
        title_height: 38,
        border_size: 1,
        corner_radius: 16,
        corner_power: "2.0",
        button_order: "minimize maximize close",
        button_side: "right",
        button_style: "nothing",
        rim_style: "none",
        titlebar_alpha: 100,
        border_style: "solid",
        win_active_opacity: 100,
        win_inactive_opacity: 100,
        panel_position: "top",
        panel_style: "islands",
        panel_radius: 0,
        panel_module_radius: 18,
        panel_margin_x: 10,
        panel_margin_y: 6,
        panel_spacing: 6,
        panel_module_padding: 12,
        panel_opacity: 100,
        panel_border_width: 1,
        panel_height_extra: -2,
        panel_ws_style: "dots",
        panel_ws_active: "outline",
        panel_separator_style: "dot",
        dock_enabled: true,
        dock_position: "bottom",
        dock_opacity: 100,
        dock_icon_size: 36,
        popup_opacity: 100,
        launcher_opacity: 100,
        mako_radius: 16,
        mako_border_size: 1,
        mako_opacity: 100,
    },
    StyleSpec {
        // Microsoft Fluent 2 (Windows 11):
        // Exact 4px control radius, 8px window/container/flyout radius, 0px maximized/taskbar,
        // 1px subtle translucent stroke, Mica/Acrylic blur, 46px caption buttons, #005FB8 / #60CDFF.
        id: "fluent",
        name: "Fluent 2",
        subtitle: "Microsoft Windows 11",
        css_file: Some("styles/fluent.css"),
        ui_fonts: &["Segoe UI Variable", "Open Sans", "Adwaita Sans"],
        mono_fonts: &["Cascadia Mono", "JetBrains Mono", "Adwaita Mono"],
        icon_theme_dark: "Fluent-dark",
        icon_theme_light: "Fluent-light",
        accent_light: "#005fb8",
        accent_dark: "#60cdff",
        default_mode: "dark",
        dynamic_from_wallpaper: false,
        wallpaper_dark: "wall-fluent-dark.png",
        wallpaper_light: "wall-fluent-light.png",
        anim_open: "plume-fluent",
        anim_close: "plume-fluent",
        anim_minimize: "plume-fluent",
        anim_duration: "220ms sigmoid",
        anim_zoom_duration: "220ms sigmoid",
        anim_fade_duration: "150ms sigmoid",
        anim_squeeze_duration: "210ms sigmoid",
        anim_grid_duration: "180ms sigmoid",
        anim_scale_duration: "170ms sigmoid",
        anim_expo_duration: "180ms sigmoid",
        anim_vswitch_duration: "190ms sigmoid",
        anim_switcher_speed: "150ms sigmoid",
        blur_enabled: true,
        blur_method: "kawase",
        blur_offset: "2.2",
        blur_degrade: "3",
        blur_iterations: "3",
        blur_saturation: "1.22",
        blur_alpha_threshold: "0.68",
        blur_alpha_exponent: "3.5",
        title_height: 36,
        border_size: 1,
        corner_radius: 8,
        corner_power: "2.0",
        button_order: "minimize maximize close",
        button_side: "right",
        button_style: "fluent",
        rim_style: "hairline",
        titlebar_alpha: 90,
        border_style: "solid",
        win_active_opacity: 100,
        win_inactive_opacity: 100,
        panel_position: "bottom",
        panel_style: "flat",
        panel_radius: 0,
        panel_module_radius: 4,
        panel_margin_x: 0,
        panel_margin_y: 0,
        panel_spacing: 2,
        panel_module_padding: 8,
        panel_opacity: 84,
        panel_border_width: 1,
        panel_height_extra: 4,
        panel_ws_style: "numbers",
        panel_ws_active: "underline",
        panel_separator_style: "none",
        dock_enabled: false,
        dock_position: "top",
        dock_opacity: 84,
        dock_icon_size: 32,
        popup_opacity: 86,
        launcher_opacity: 86,
        mako_radius: 8,
        mako_border_size: 1,
        mako_opacity: 88,
    },
];

pub fn normalize_style(raw: Option<&str>) -> &'static str {
    let Some(s) = raw else {
        return "plume";
    };
    let trimmed = s.trim();
    STYLES
        .iter()
        .find(|spec| spec.id == trimmed)
        .map_or("plume", |spec| spec.id)
}

pub fn style_spec(id: &str) -> &'static StyleSpec {
    STYLES
        .iter()
        .find(|spec| spec.id == id)
        .unwrap_or(&STYLES[0])
}

pub fn gtk_button_layout(spec: &StyleSpec) -> &'static str {
    if spec.button_side == "left" {
        "close,minimize,maximize:"
    } else {
        ":minimize,maximize,close"
    }
}

/// Resolve the active style's icon theme against user-local and system icon directories.
pub fn effective_icon_theme(spec: &StyleSpec, is_light: bool) -> String {
    let preferred = if is_light {
        spec.icon_theme_light
    } else {
        spec.icon_theme_dark
    };
    let fallback = if is_light {
        "Papirus-Light"
    } else {
        "Papirus-Dark"
    };
    let local_root = std::env::var_os("HOME")
        .map(|h| Path::new(&h).join(".local/share/icons"));
    for cand in [preferred, fallback, "Papirus", "Adwaita"] {
        if let Some(ref lr) = local_root
            && lr.join(cand).join("index.theme").is_file()
        {
            return cand.to_owned();
        }
        if Path::new("/usr/share/icons").join(cand).join("index.theme").is_file() {
            return cand.to_owned();
        }
    }
    "Adwaita".to_owned()
}

pub fn resolve_font_from_installed(candidates: &[&str], installed: &[String], fallback: &str) -> String {
    for &cand in candidates {
        if installed.iter().any(|f| f.eq_ignore_ascii_case(cand)) {
            return cand.to_owned();
        }
    }
    fallback.to_owned()
}

pub fn wayfire_blur_options(spec: &StyleSpec) -> Vec<(&'static str, String)> {
    vec![
        (
            "blur_by_default",
            "(type is \"toplevel\" | type is \"panel\" | type is \"overlay\")".to_owned(),
        ),
        ("method", spec.blur_method.to_owned()),
        ("kawase_offset", spec.blur_offset.to_owned()),
        ("kawase_degrade", spec.blur_degrade.to_owned()),
        ("kawase_iterations", spec.blur_iterations.to_owned()),
        ("saturation", spec.blur_saturation.to_owned()),
        ("alpha_threshold", spec.blur_alpha_threshold.to_owned()),
        ("alpha_exponent", spec.blur_alpha_exponent.to_owned()),
    ]
}

pub fn wayfire_decor_style_options(spec: &StyleSpec) -> Vec<(&'static str, String)> {
    vec![
        ("title_height", spec.title_height.to_string()),
        ("border_size", spec.border_size.to_string()),
        ("corner_power", spec.corner_power.to_owned()),
        ("button_order", spec.button_order.to_owned()),
        ("button_side", spec.button_side.to_owned()),
        ("button_style", spec.button_style.to_owned()),
        ("rim_style", spec.rim_style.to_owned()),
        ("titlebar_alpha", spec.titlebar_alpha.to_string()),
        ("border_style", spec.border_style.to_owned()),
    ]
}

pub fn wayfire_animation_options(
    spec: &StyleSpec,
    reduced: bool,
) -> Vec<(&'static str, &'static str, &'static str)> {
    let dur = |v: &'static str| if reduced { "0ms linear" } else { v };
    vec![
        ("animate", "open_animation", if reduced { "none" } else { spec.anim_open }),
        ("animate", "close_animation", if reduced { "none" } else { spec.anim_close }),
        ("animate", "minimize_animation", if reduced { "none" } else { spec.anim_minimize }),
        ("animate", "duration", dur(spec.anim_duration)),
        ("animate", "zoom_duration", dur(spec.anim_zoom_duration)),
        ("animate", "fade_duration", dur(spec.anim_fade_duration)),
        ("animate", "squeezimize_duration", dur(spec.anim_squeeze_duration)),
        ("animate", "startup_duration", dur(spec.anim_fade_duration)),
        ("grid", "duration", dur(spec.anim_grid_duration)),
        ("scale", "duration", dur(spec.anim_scale_duration)),
        ("expo", "duration", dur(spec.anim_expo_duration)),
        ("vswitch", "duration", dur(spec.anim_vswitch_duration)),
        ("switcher", "speed", dur(spec.anim_switcher_speed)),
    ]
}

fn parse_gtk_palette(css: &str) -> HashMap<String, String> {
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
        let bytes = val.as_bytes();
        if bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit) {
            colors.insert(name.to_owned(), val.to_ascii_lowercase());
        }
    }
    colors
}

/// Build the complete semantic palette map for any (style, mode, accent, tint, wallpaper_seed) combination.
/// Shared single source of truth across `ui.rs`, `panel.rs`, and `plume-apply-theme`.
pub fn build_style_palette(
    root: &Path,
    style_id: &str,
    mode: &str,
    accent: &str,
    tint: &str,
    wallpaper_seed: Option<&str>,
) -> HashMap<String, String> {
    let spec = style_spec(style_id);
    let is_light = mode == "light" || (mode == "custom" && palette::is_light_tint(tint));
    let mut p = if spec.id == "material-you" && mode == "custom" {
        // Material You always builds a proper M3 Expressive tonal scheme from the chosen seed color.
        palette::m3_tokens(tint, is_light)
    } else if mode == "custom" && spec.id != "liquid-glass" {
        palette::custom_tokens(tint)
    } else if mode == "purple" && spec.id == "plume" {
        let css = fs::read_to_string(root.join("config/gtk/purple.css")).unwrap_or_default();
        parse_gtk_palette(&css)
    } else {
        match spec.id {
            "liquid-glass" => {
                if is_light {
                    map_of(&[
                        ("base", "#e8eaf0"),
                        ("bg", "#f5f5f7"),
                        ("card", "#ffffff"),
                        ("hover", "#e5e5ea"),
                        ("border", "#d1d1d6"),
                        ("fg", "#1d1d1f"),
                        ("muted", "#6e6e73"),
                        ("danger", "#ff3b30"),
                        ("positive", "#34c759"),
                    ])
                } else {
                    map_of(&[
                        ("base", "#141416"),
                        ("bg", "#1c1c1e"),
                        ("card", "#262629"),
                        ("hover", "#323236"),
                        ("border", "#3a3a3e"),
                        ("fg", "#f5f5f7"),
                        ("muted", "#98989d"),
                        ("danger", "#ff453a"),
                        ("positive", "#30d158"),
                    ])
                }
            }
            "apple-classic" => {
                if is_light {
                    map_of(&[
                        ("base", "#ebebee"),
                        ("bg", "#f6f6f6"),
                        ("card", "#ffffff"),
                        ("hover", "#e3e3e6"),
                        ("border", "#d6d6da"),
                        ("fg", "#1d1d1f"),
                        ("muted", "#6c6c70"),
                        ("danger", "#ff3b30"),
                        ("positive", "#28cd41"),
                    ])
                } else {
                    map_of(&[
                        ("base", "#242426"),
                        ("bg", "#1e1e1e"),
                        ("card", "#2c2c2e"),
                        ("hover", "#3a3a3c"),
                        ("border", "#424245"),
                        ("fg", "#f5f5f7"),
                        ("muted", "#98989d"),
                        ("danger", "#ff453a"),
                        ("positive", "#32d74b"),
                    ])
                }
            }
            "material-you" => {
                let seed = wallpaper_seed.unwrap_or(accent);
                palette::m3_tokens(seed, is_light)
            }
            "one-ui" => {
                // Exact Samsung One UI 7 tokens.
                if is_light {
                    map_of(&[
                        ("base", "#f2f2f2"),
                        ("bg", "#f2f2f2"),
                        ("card", "#fcfcfc"),
                        ("hover", "#e6e6e9"),
                        ("border", "#e0e0e4"),
                        ("fg", "#010101"),
                        ("muted", "#636366"),
                        ("danger", "#d93e3e"),
                        ("positive", "#0b9b6e"),
                    ])
                } else {
                    map_of(&[
                        ("base", "#010101"),
                        ("bg", "#010101"),
                        ("card", "#171717"),
                        ("hover", "#262628"),
                        ("border", "#2c2c2e"),
                        ("fg", "#fafafa"),
                        ("muted", "#a6a6a6"),
                        ("danger", "#ff5252"),
                        ("positive", "#2ec27e"),
                    ])
                }
            }
            "nothing" => {
                // True OLED monochrome (light: clean paper #F4F4F4); red is signal only.
                if is_light {
                    map_of(&[
                        ("base", "#ebebeb"),
                        ("bg", "#f4f4f4"),
                        ("card", "#ffffff"),
                        ("hover", "#e2e2e2"),
                        ("border", "#cfcfcf"),
                        ("fg", "#000000"),
                        ("muted", "#5c5c5f"),
                        ("danger", "#d71921"),
                        ("positive", "#1c1c1e"),
                    ])
                } else {
                    map_of(&[
                        ("base", "#000000"),
                        ("bg", "#000000"),
                        ("card", "#111111"),
                        ("hover", "#1d1d1f"),
                        ("border", "#2c2c2e"),
                        ("fg", "#ffffff"),
                        ("muted", "#9a9a9e"),
                        ("danger", "#d71921"),
                        ("positive", "#e5e5e7"),
                    ])
                }
            }
            "fluent" => {
                // Official Microsoft Fluent 2 / Windows 11 Light & Dark tokens.
                if is_light {
                    map_of(&[
                        ("base", "#ececec"),
                        ("bg", "#f3f3f3"),
                        ("card", "#ffffff"),
                        ("hover", "#e9e9e9"),
                        ("border", "#dedede"),
                        ("fg", "#1a1a1a"),
                        ("muted", "#5c5c5c"),
                        ("danger", "#c42b1c"),
                        ("positive", "#0f7b0f"),
                    ])
                } else {
                    map_of(&[
                        ("base", "#1c1c1c"),
                        ("bg", "#202020"),
                        ("card", "#2b2b2b"),
                        ("hover", "#353535"),
                        ("border", "#3d3d3d"),
                        ("fg", "#f3f3f3"),
                        ("muted", "#b5b5b5"),
                        ("danger", "#ff99a4"),
                        ("positive", "#6ccb5f"),
                    ])
                }
            }
            _ => {
                let css_name = if mode == "purple" {
                    "purple.css"
                } else if is_light {
                    "light.css"
                } else {
                    "dark.css"
                };
                let css = fs::read_to_string(root.join("config/gtk").join(css_name))
                    .unwrap_or_default();
                parse_gtk_palette(&css)
            }
        }
    };

    let effective_accent = if spec.id == "material-you" {
        p.get("accent")
            .cloned()
            .unwrap_or_else(|| accent.to_owned())
    } else if spec.id == "liquid-glass" && mode == "custom" {
        tint.to_owned()
    } else if spec.id == "nothing" {
        // Nothing OS enforces monochrome inversion for active controls; red is signal only.
        if is_light { "#000000" } else { "#ffffff" }.to_owned()
    } else {
        accent.to_owned()
    };

    let on_acc = if spec.id == "material-you" {
        p.get("on_accent")
            .cloned()
            .unwrap_or_else(|| palette::on_color(&effective_accent).to_owned())
    } else {
        palette::on_color(&effective_accent).to_owned()
    };

    let base_fb = p.get("base").cloned().unwrap_or_else(|| "#16181c".to_owned());
    let bg_fb = p.get("bg").cloned().unwrap_or_else(|| "#1c1e22".to_owned());
    let card_fb = p.get("card").cloned().unwrap_or_else(|| "#26292e".to_owned());
    let hover_fb = p.get("hover").cloned().unwrap_or_else(|| "#33373e".to_owned());
    let border_fb = p.get("border").cloned().unwrap_or_else(|| "#383c43".to_owned());
    let fg_fb = p
        .get("fg")
        .cloned()
        .unwrap_or_else(|| if is_light { "#1d1d1f" } else { "#f5f5f7" }.to_owned());

    p.insert("style".into(), spec.id.into());
    p.insert("mode".into(), if is_light { "light" } else { "dark" }.into());
    p.insert("accent".into(), effective_accent.clone());
    p.insert("on_accent".into(), on_acc);
    p.entry("container".into()).or_insert_with(|| {
        palette::blend_hex(&base_fb, &effective_accent, if is_light { 0.14 } else { 0.22 })
    });
    p.entry("on_container".into()).or_insert(fg_fb);
    p.entry("signal".into()).or_insert_with(|| {
        if spec.id == "nothing" {
            "#d71921".into()
        } else {
            effective_accent
        }
    });
    p.entry("surface_lowest".into()).or_insert(base_fb);
    p.entry("surface_low".into()).or_insert(bg_fb);
    p.entry("surface_high".into()).or_insert(card_fb);
    p.entry("surface_highest".into()).or_insert(hover_fb);
    p.entry("outline".into()).or_insert_with(|| border_fb.clone());
    p.entry("outline_variant".into()).or_insert(border_fb);
    p.insert("is_light".into(), if is_light { "true" } else { "false" }.into());
    p
}

fn map_of(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

/// Format extended semantic `@define-color plume_*` declarations for GTK4 CSS overlays.
pub fn extended_css_defines(p: &HashMap<String, String>, style_id: &str) -> String {
    let is_light = p.get("mode").is_some_and(|m| m == "light");
    let get = |k: &str, fb: &str| p.get(k).cloned().unwrap_or_else(|| fb.to_owned());
    let glass_chrome = if is_light {
        "rgba(255, 255, 255, 0.62)"
    } else {
        "rgba(32, 32, 36, 0.56)"
    };
    let glass_rim = if is_light {
        "rgba(255, 255, 255, 0.80)"
    } else {
        "rgba(255, 255, 255, 0.22)"
    };
    let glass_edge = if is_light {
        "rgba(255, 255, 255, 0.48)"
    } else {
        "rgba(255, 255, 255, 0.14)"
    };
    let glass_shadow = if is_light {
        "rgba(0, 0, 0, 0.12)"
    } else {
        "rgba(0, 0, 0, 0.42)"
    };
    let glass_track = if is_light {
        "rgba(29, 29, 31, 0.24)"
    } else {
        "rgba(255, 255, 255, 0.13)"
    };
    let glass_track_top = if is_light {
        "rgba(0, 0, 0, 0.08)"
    } else {
        "rgba(0, 0, 0, 0.24)"
    };
    let glass_track_bot = if is_light {
        "rgba(255, 255, 255, 0.08)"
    } else {
        "rgba(255, 255, 255, 0.03)"
    };
    let glass_track_edge = if is_light {
        "rgba(0, 0, 0, 0.00)"
    } else {
        "rgba(255, 255, 255, 0.09)"
    };
    let glass_track_shadow = if is_light {
        "rgba(0, 0, 0, 0.14)"
    } else {
        "rgba(0, 0, 0, 0.36)"
    };
    let glass_thumb = if is_light {
        "rgba(255, 255, 255, 0.54)"
    } else {
        "rgba(232, 236, 244, 0.28)"
    };
    let glass_thumb_hover = if is_light {
        "rgba(255, 255, 255, 0.62)"
    } else {
        "rgba(238, 242, 250, 0.38)"
    };
    let glass_thumb_active = if is_light {
        "rgba(255, 255, 255, 0.26)"
    } else {
        "rgba(230, 236, 248, 0.16)"
    };
    let glass_thumb_spec = if is_light {
        "#ffffff"
    } else {
        "rgba(255, 255, 255, 0.42)"
    };
    let glass_thumb_spec_soft = if is_light {
        "rgba(255, 255, 255, 0.78)"
    } else {
        "rgba(255, 255, 255, 0.18)"
    };
    let glass_thumb_caustic = if is_light {
        "#ffffff"
    } else {
        "rgba(255, 255, 255, 0.18)"
    };
    let glass_thumb_top = if is_light {
        "rgba(255, 255, 255, 0.52)"
    } else {
        "rgba(255, 255, 255, 0.18)"
    };
    let glass_thumb_dark = if is_light {
        "rgba(0, 0, 0, 0.13)"
    } else {
        "rgba(0, 0, 0, 0.22)"
    };
    let glass_thumb_mid = if is_light {
        "rgba(255, 255, 255, 0.12)"
    } else {
        "rgba(255, 255, 255, 0.04)"
    };
    let glass_thumb_bot = if is_light {
        "rgba(255, 255, 255, 0.46)"
    } else {
        "rgba(255, 255, 255, 0.14)"
    };
    let glass_thumb_rim = if is_light {
        "rgba(255, 255, 255, 0.72)"
    } else {
        "rgba(255, 255, 255, 0.20)"
    };
    let glass_thumb_inner_bot = if is_light {
        "rgba(255, 255, 255, 0.60)"
    } else {
        "rgba(255, 255, 255, 0.14)"
    };
    let glass_thumb_active_rim = if is_light {
        "rgba(255, 255, 255, 0.85)"
    } else {
        "rgba(255, 255, 255, 0.40)"
    };
    let glass_thumb_active_bot = if is_light {
        "rgba(255, 255, 255, 0.76)"
    } else {
        "rgba(255, 255, 255, 0.26)"
    };
    let glass_dock_bot = if is_light {
        "rgba(255, 255, 255, 0.16)"
    } else {
        "rgba(255, 255, 255, 0.07)"
    };
    let glass_segment = if is_light {
        "#ffffff"
    } else {
        "#3e3e43"
    };
    let glass_segment_rim = if is_light {
        "rgba(255, 255, 255, 0.10)"
    } else {
        "rgba(255, 255, 255, 0.08)"
    };
    let vibrancy_chrome = if is_light {
        "rgba(244, 244, 246, 0.86)"
    } else {
        "rgba(38, 38, 41, 0.86)"
    };
    let classic_btn = if is_light { "#ffffff" } else { "#3a3a3d" };
    let classic_btn_hover = if is_light { "#f4f4f6" } else { "#46464a" };
    let classic_btn_border = if is_light {
        "rgba(0, 0, 0, 0.14)"
    } else {
        "rgba(255, 255, 255, 0.12)"
    };
    let classic_btn_top = if is_light {
        "rgba(255, 255, 255, 0.90)"
    } else {
        "rgba(255, 255, 255, 0.09)"
    };
    let classic_segment = if is_light { "#ffffff" } else { "#56565a" };
    let mica_stroke = if is_light {
        "rgba(0, 0, 0, 0.08)"
    } else {
        "rgba(255, 255, 255, 0.09)"
    };
    let mica_highlight = if is_light {
        "rgba(255, 255, 255, 0.72)"
    } else {
        "rgba(255, 255, 255, 0.10)"
    };
    let mica_chrome = if is_light {
        "rgba(243, 243, 243, 0.84)"
    } else {
        "rgba(32, 32, 32, 0.84)"
    };
    let inv_fg = if is_light { "#ffffff" } else { "#000000" };
    let inv_bg = if is_light { "#000000" } else { "#ffffff" };
    let win_chrome = match style_id {
        "liquid-glass" => glass_chrome.to_owned(),
        "apple-classic" => vibrancy_chrome.to_owned(),
        "fluent" => mica_chrome.to_owned(),
        _ => get("base", "#16181c"),
    };
    format!(
        "@define-color plume_base {base};\n\
         @define-color plume_bg {bg};\n\
         @define-color plume_card {card};\n\
         @define-color plume_hover {hover};\n\
         @define-color plume_border {border};\n\
         @define-color plume_fg {fg};\n\
         @define-color plume_muted {muted};\n\
         @define-color plume_danger {danger};\n\
         @define-color plume_positive {positive};\n\
         @define-color plume_container {container};\n\
         @define-color plume_on_container {on_container};\n\
         @define-color plume_surface_lowest {s0};\n\
         @define-color plume_surface_low {s1};\n\
         @define-color plume_surface_high {s3};\n\
         @define-color plume_surface_highest {s4};\n\
         @define-color plume_outline {outline};\n\
         @define-color plume_outline_variant {outline_v};\n\
         @define-color plume_signal {signal};\n\
         @define-color plume_chrome_bg {win_chrome};\n\
         @define-color plume_glass_rim {glass_rim};\n\
         @define-color plume_glass_edge {glass_edge};\n\
         @define-color plume_glass_shadow {glass_shadow};\n\
         @define-color plume_glass_track {glass_track};\n\
         @define-color plume_glass_track_top {glass_track_top};\n\
         @define-color plume_glass_track_bot {glass_track_bot};\n\
         @define-color plume_glass_track_edge {glass_track_edge};\n\
         @define-color plume_glass_track_shadow {glass_track_shadow};\n\
         @define-color plume_glass_thumb {glass_thumb};\n\
         @define-color plume_glass_thumb_hover {glass_thumb_hover};\n\
         @define-color plume_glass_thumb_active {glass_thumb_active};\n\
         @define-color plume_glass_thumb_spec {glass_thumb_spec};\n\
         @define-color plume_glass_thumb_spec_soft {glass_thumb_spec_soft};\n\
         @define-color plume_glass_thumb_caustic {glass_thumb_caustic};\n\
         @define-color plume_glass_thumb_top {glass_thumb_top};\n\
         @define-color plume_glass_thumb_dark {glass_thumb_dark};\n\
         @define-color plume_glass_thumb_mid {glass_thumb_mid};\n\
         @define-color plume_glass_thumb_bot {glass_thumb_bot};\n\
         @define-color plume_glass_thumb_rim {glass_thumb_rim};\n\
         @define-color plume_glass_thumb_inner_bot {glass_thumb_inner_bot};\n\
         @define-color plume_glass_thumb_active_rim {glass_thumb_active_rim};\n\
         @define-color plume_glass_thumb_active_bot {glass_thumb_active_bot};\n\
         @define-color plume_glass_dock_bot {glass_dock_bot};\n\
         @define-color plume_glass_segment {glass_segment};\n\
         @define-color plume_glass_segment_rim {glass_segment_rim};\n\
         @define-color plume_classic_btn {classic_btn};\n\
         @define-color plume_classic_btn_hover {classic_btn_hover};\n\
         @define-color plume_classic_btn_border {classic_btn_border};\n\
         @define-color plume_classic_btn_top {classic_btn_top};\n\
         @define-color plume_classic_segment {classic_segment};\n\
         @define-color plume_mica_stroke {mica_stroke};\n\
         @define-color plume_mica_highlight {mica_highlight};\n\
         @define-color plume_inv_bg {inv_bg};\n\
         @define-color plume_inv_fg {inv_fg};\n",
        base = get("base", "#16181c"),
        bg = get("bg", "#1c1e22"),
        card = get("card", "#26292e"),
        hover = get("hover", "#33373e"),
        border = get("border", "#383c43"),
        fg = get("fg", "#f1f2f4"),
        muted = get("muted", "#adb3bd"),
        danger = get("danger", "#ff9397"),
        positive = get("positive", "#54cba2"),
        container = get("container", "#26292e"),
        on_container = get("on_container", "#f1f2f4"),
        s0 = get("surface_lowest", &get("base", "#16181c")),
        s1 = get("surface_low", &get("bg", "#1c1e22")),
        s3 = get("surface_high", &get("card", "#26292e")),
        s4 = get("surface_highest", &get("hover", "#33373e")),
        outline = get("outline", &get("border", "#383c43")),
        outline_v = get("outline_variant", &get("border", "#383c43")),
        signal = get("signal", "#d71921"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_styles_have_unique_ids_and_readable_palettes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut seen = std::collections::HashSet::new();
        for spec in STYLES {
            assert!(seen.insert(spec.id), "duplicate style id {}", spec.id);
            assert_eq!(normalize_style(Some(spec.id)), spec.id);
            for mode in ["dark", "light"] {
                let accent = if mode == "light" {
                    spec.accent_light
                } else {
                    spec.accent_dark
                };
                let p = build_style_palette(root, spec.id, mode, accent, "#6d28d9", Some("#006b5e"));
                assert!(
                    palette::contrast_ratio(&p["fg"], &p["bg"]) >= 7.0,
                    "style {} mode {} fg/bg contrast",
                    spec.id,
                    mode
                );
                assert!(
                    palette::contrast_ratio(&p["muted"], &p["bg"]) >= 4.5,
                    "style {} mode {} muted/bg contrast",
                    spec.id,
                    mode
                );
            }
        }
        assert_eq!(normalize_style(None), "plume");
        assert_eq!(normalize_style(Some("unknown")), "plume");
    }

    #[test]
    fn apple_styles_match_sequoia_and_tahoe_profiles() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let classic = style_spec("apple-classic");
        let tahoe = style_spec("liquid-glass");
        assert!(classic.blur_enabled);
        assert_eq!(classic.rim_style, "hairline");
        assert_eq!(classic.panel_height_extra, -12);
        assert!(classic.panel_opacity > tahoe.panel_opacity);
        assert!(classic.dock_opacity > tahoe.dock_opacity);
        assert!(tahoe.blur_enabled);
        assert_eq!(tahoe.rim_style, "specular");
        assert_eq!(tahoe.panel_style, "flat");
        assert_eq!(tahoe.panel_margin_x, 0);
        assert_eq!(tahoe.panel_margin_y, 0);
        assert_eq!(tahoe.panel_height_extra, -12);

        let dark_classic = build_style_palette(root, "apple-classic", "dark", "#0a84ff", "#6d28d9", None);
        let dark_classic_css = extended_css_defines(&dark_classic, "apple-classic");
        assert!(dark_classic_css.contains("@define-color plume_chrome_bg rgba(38, 38, 41, 0.86);"));
        assert!(dark_classic_css.contains("@define-color plume_classic_btn #3a3a3d;"));
        assert!(dark_classic_css.contains("@define-color plume_classic_segment #56565a;"));
    }

    #[test]
    fn liquid_glass_uses_distinct_dark_and_light_control_tokens() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let light = build_style_palette(root, "liquid-glass", "light", "#007aff", "#6d28d9", None);
        let dark = build_style_palette(root, "liquid-glass", "dark", "#0a84ff", "#6d28d9", None);
        let light_css = extended_css_defines(&light, "liquid-glass");
        let dark_css = extended_css_defines(&dark, "liquid-glass");
        assert!(light_css.contains("@define-color plume_glass_thumb_spec #ffffff;"));
        assert!(dark_css.contains("@define-color plume_glass_thumb_spec rgba(255, 255, 255, 0.42);"));
        assert!(dark_css.contains("@define-color plume_glass_track rgba(255, 255, 255, 0.13);"));
        assert!(dark_css.contains("@define-color plume_glass_thumb_rim rgba(255, 255, 255, 0.20);"));
        assert!(dark_css.contains("@define-color plume_glass_segment #3e3e43;"));
        assert!(light_css.contains("@define-color plume_glass_segment #ffffff;"));
    }

    #[test]
    fn reduced_motion_disables_apple_window_transitions() {
        for id in ["apple-classic", "liquid-glass"] {
            let options = wayfire_animation_options(style_spec(id), true);
            assert!(options.contains(&("grid", "duration", "0ms linear")));
            assert!(options.contains(&("animate", "minimize_animation", "none")));
            assert!(options.contains(&("animate", "close_animation", "none")));
        }
    }

    #[test]
    fn nothing_keeps_active_monochrome_and_signal_red() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let dark = build_style_palette(root, "nothing", "dark", "#d71921", "#6d28d9", None);
        assert_eq!(dark["bg"], "#000000");
        assert_eq!(dark["accent"], "#ffffff");
        assert_eq!(dark["on_accent"], "#000000");
        assert_eq!(dark["signal"], "#d71921");

        let light = build_style_palette(root, "nothing", "light", "#d71921", "#6d28d9", None);
        assert_eq!(light["bg"], "#f4f4f4");
        assert_eq!(light["accent"], "#000000");
        assert_eq!(light["on_accent"], "#ffffff");
        assert_eq!(light["signal"], "#d71921");
    }
}
