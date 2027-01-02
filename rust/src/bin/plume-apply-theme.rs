//! Theme, Waybar, GTK, Mako, and Wayfire config generator (replaces `plume-apply-theme`).

use plume::{
    json::{self, Value},
    panel::{PanelConfig, load_custom_css, separator_glyph},
    runtime::{
        builtin_raster_logo_path, call, configure_wayfire, preferences, render_logo_svg, request,
        root_dir, run_command_timeout, safe_logo_extension, write_bytes_changed, write_changed,
    },
};
use std::{
    collections::{HashMap, HashSet},
    env,
    ffi::{CStr, c_char, c_int},
    fs,
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::Duration,
};

const LC_TIME: c_int = 2;

unsafe extern "C" {
    fn setlocale(category: c_int, locale: *const c_char) -> *const c_char;
}

fn valid_hex_color(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 7
        && b[0] == b'#'
        && b[1..].iter().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

fn load_theme() -> (String, String, String, String) {
    let values = preferences("theme.ini");
    let style = plume::style::normalize_style(values.get("style").map(String::as_str)).to_owned();
    let spec = plume::style::style_spec(&style);
    let mode = match values.get("mode").map(String::as_str) {
        Some("light") => "light",
        Some("purple") => "purple",
        Some("custom") => "custom",
        _ => "dark",
    }
    .to_owned();
    let tint = values
        .get("tint")
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| valid_hex_color(s))
        .unwrap_or_else(|| "#6d28d9".to_owned());
    let is_light = mode == "light" || (mode == "custom" && plume::palette::is_light_tint(&tint));
    let default_accent = if is_light {
        spec.accent_light
    } else {
        spec.accent_dark
    };
    let accent = values
        .get("accent")
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| valid_hex_color(s))
        .unwrap_or_else(|| default_accent.to_owned());
    (style, mode, accent, tint)
}

struct PanelCfg {
    cfg: PanelConfig,
    compact: bool,
}

fn load_panel() -> PanelCfg {
    PanelCfg {
        cfg: PanelConfig::load(),
        compact: false,
    }
}

fn run_with_timeout(cmd: &mut Command, secs: u64) -> Option<std::process::Output> {
    run_command_timeout(cmd, Duration::from_secs(secs), false).ok()
}

fn pal<'a>(p: &'a HashMap<String, String>, key: &str, fallback: &'a str) -> &'a str {
    p.get(key).map(String::as_str).filter(|s| !s.is_empty()).unwrap_or(fallback)
}

fn interface_font(spec: &plume::style::StyleSpec) -> String {
    let families: Vec<String> = fs::read_to_string(root_dir().join("config/gtk/fonts.list"))
        .unwrap_or_else(|_| "Adwaita Sans".to_owned())
        .lines()
        .map(str::to_owned)
        .collect();
    let selected = preferences("typography.ini").get("family").cloned();
    let mut cmd = Command::new("fc-list");
    cmd.args([":lang=ru", "-f", "%{family[0]}\\n"]);
    let Some(out) = run_with_timeout(&mut cmd, 2).filter(|o| o.status.success()) else {
        return spec
            .ui_fonts
            .first()
            .map(|s| (*s).to_owned())
            .or_else(|| families.first().cloned())
            .unwrap_or_else(|| "Sans".to_owned());
    };
    let Ok(stdout) = String::from_utf8(out.stdout) else {
        return spec
            .ui_fonts
            .first()
            .map(|s| (*s).to_owned())
            .or_else(|| families.first().cloned())
            .unwrap_or_else(|| "Sans".to_owned());
    };
    let installed: HashSet<&str> = stdout.lines().collect();
    if let Some(sel) = selected
        && families.iter().any(|f| f == &sel)
        && installed.contains(sel.as_str())
    {
        return sel;
    }
    if let Some(style_font) = spec.ui_fonts.iter().find(|f| installed.contains(*f)) {
        return (*style_font).to_owned();
    }
    families
        .into_iter()
        .find(|f| installed.contains(f.as_str()))
        .unwrap_or_else(|| "Sans".to_owned())
}

fn compact_panel(panel: &PanelCfg, pixels: i64) -> bool {
    if env::var("WAYFIRE_SOCKET").ok().filter(|s| !s.is_empty()).is_none() {
        return false;
    }
    let Ok(outputs) = call("window-rules/list-outputs", None) else {
        return false;
    };
    let Some(list) = outputs.as_array() else {
        return false;
    };
    let vertical = matches!(panel.cfg.position.as_str(), "left" | "right");
    let axis = if vertical { "height" } else { "width" };
    let min_len = list
        .iter()
        .filter_map(|o| o.get("geometry")?.get(axis)?.as_f64())
        .filter(|&v| v > 0.0)
        .reduce(f64::min);
    let Some(length) = min_len else {
        return false;
    };
    let mut normal = if vertical {
        330 + 12 * pixels
    } else {
        270 + 37 * pixels
    };
    if panel.cfg.contains_module("memory") {
        normal += if vertical { 5 } else { 12 } * pixels;
    }
    length < (normal as f64) * (panel.cfg.scale as f64) / 100.0
}

fn selection_text(accent: &str) -> &'static str {
    let safe = if valid_hex_color(&accent.to_ascii_lowercase()) {
        accent
    } else {
        "#2f7fe6"
    };
    let linear = |idx: usize| -> f64 {
        let c = u8::from_str_radix(&safe[idx..idx + 2], 16).unwrap_or(0) as f64 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let y = 0.2126 * linear(1) + 0.7152 * linear(3) + 0.0722 * linear(5);
    if y > 0.179 { "#000000" } else { "#ffffff" }
}

fn build_palette(style: &str, mode: &str, accent: &str, tint: &str) -> HashMap<String, String> {
    let seed = plume::wallpaper_seed();
    let mut p = plume::style::build_style_palette(
        &root_dir(),
        style,
        mode,
        accent,
        tint,
        seed.as_deref(),
    );
    let large = preferences("accessibility.ini")
        .get("large_text")
        .is_some_and(|v| v == "true");
    let gtk = "resource:///org/gtk/libgtk/theme";
    let is_light = p.get("mode").is_some_and(|m| m == "light");
    let base_mode = if is_light { "light" } else { "dark" };
    let variant = if is_light { "" } else { "-dark" };
    let eff_accent = p
        .get("accent")
        .cloned()
        .unwrap_or_else(|| accent.to_owned());
    if !p.get("on_accent").is_some_and(|v| !v.is_empty()) {
        p.insert("on_accent".into(), selection_text(&eff_accent).into());
    }
    let spec = plume::style::style_spec(style);
    p.insert("family".into(), interface_font(spec));
    p.insert("size".into(), if large { "13" } else { "10.5" }.into());
    p.insert("pixels".into(), if large { "18" } else { "14" }.into());
    p.insert(
        "gtk3_base".into(),
        format!("{gtk}/Adwaita/gtk-contained{variant}.css"),
    );
    p.insert(
        "gtk4_base".into(),
        format!("{gtk}/Default/Default-{base_mode}.css"),
    );
    p
}

fn replace_define_color(css: &str, name: &str, color: &str) -> String {
    let prefix = format!("@define-color {name} ");
    let mut out = String::with_capacity(css.len() + 32);
    let mut rest = css;
    while let Some(idx) = rest.find(&prefix) {
        out.push_str(&rest[..idx]);
        let after_prefix = &rest[idx + prefix.len()..];
        if let Some(semi) = after_prefix.find(';') {
            out.push_str(&prefix);
            out.push_str(color);
            out.push(';');
            rest = &after_prefix[semi + 1..];
        } else {
            out.push_str(&rest[idx..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn scale_px_values(css: &str, scale: f64) -> String {
    let bytes = css.as_bytes();
    let mut out = String::with_capacity(css.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if bytes.get(i) == Some(&b'.') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if bytes.get(i..i + 2) == Some(b"px") {
                let num: f64 = css[start..i].parse().unwrap_or(0.0);
                let scaled = if num == 0.0 {
                    0
                } else {
                    (num * scale).round().max(1.0) as i64
                };
                out.push_str(&format!("{scaled}px"));
                i += 2;
            } else {
                out.push_str(&css[start..i]);
            }
        } else {
            let ch = css[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn hex_with_alpha(hex: &str, opacity_pct: i64) -> String {
    let alpha_byte = ((255.0 * (opacity_pct as f64) / 100.0).round() as i64).clamp(0, 255);
    if alpha_byte >= 255 {
        return hex.to_owned();
    }
    let bytes = hex.as_bytes();
    let safe = if bytes.len() == 7
        && bytes[0] == b'#'
        && bytes[1..].iter().all(u8::is_ascii_hexdigit)
    {
        hex
    } else {
        "#16181c"
    };
    let br = u8::from_str_radix(&safe[1..3], 16).unwrap_or(22);
    let bg = u8::from_str_radix(&safe[3..5], 16).unwrap_or(24);
    let bb = u8::from_str_radix(&safe[5..7], 16).unwrap_or(28);
    format!("rgba({br}, {bg}, {bb}, {:.3})", (alpha_byte as f64) / 255.0)
}

fn write_waybar_css(rt: &Path, p: &HashMap<String, String>, panel: &PanelCfg) -> bool {
    let dir = rt.join("waybar");
    let _ = fs::create_dir_all(&dir);
    let cfg = &panel.cfg;
    let Ok(mut css) = fs::read_to_string(root_dir().join("config/waybar/style.css")) else {
        return false;
    };

    let base_hex = if cfg.bg_color.is_empty() { pal(p, "base", "#16181c") } else { cfg.bg_color.as_str() };
    let border_hex = if cfg.border_color.is_empty() { pal(p, "border", "#383c43") } else { cfg.border_color.as_str() };
    let hover_hex = if cfg.hover_color.is_empty() { pal(p, "hover", "#26292e") } else { cfg.hover_color.as_str() };
    let fg_hex = if cfg.fg_color.is_empty() { pal(p, "fg", "#f1f2f4") } else { cfg.fg_color.as_str() };
    let accent_hex = if cfg.accent_color.is_empty() { pal(p, "accent", "#2f7fe6") } else { cfg.accent_color.as_str() };
    let module_bg_hex = if cfg.module_bg.is_empty() { base_hex } else { cfg.module_bg.as_str() };

    let base_color = hex_with_alpha(base_hex, cfg.opacity);
    let module_bg_color = hex_with_alpha(module_bg_hex, cfg.opacity);
    let warning = if pal(p, "mode", "dark") == "light" {
        "#925400"
    } else {
        "#f1bf6a"
    };
    for (name, color) in [
        ("base", base_color.as_str()),
        ("border", border_hex),
        ("hover", hover_hex),
        ("text", fg_hex),
        ("muted", pal(p, "muted", "#9da4b0")),
        ("accent", accent_hex),
        ("danger", pal(p, "danger", "#e04f3e")),
        ("warning", warning),
    ] {
        css = replace_define_color(&css, name, color);
    }
    let vertical = matches!(cfg.position.as_str(), "left" | "right");
    if vertical {
        css = css.replace("window#waybar.vertical", "window#waybar");
    }
    if panel.compact {
        let orient = if vertical { "vertical" } else { "horizontal" };
        css = css.replace(&format!("window#waybar.compact.{orient}"), "window#waybar");
    }
    let font_fam = if cfg.font_family.is_empty() { pal(p, "family", "Adwaita Sans") } else { cfg.font_family.as_str() };
    let font_px = if cfg.font_size > 0 { cfg.font_size.to_string() } else { pal(p, "pixels", "14").to_owned() };
    css = css.replace("font-size: 14px;", &format!("font-size: {font_px}px;"));
    css = scale_px_values(&css, (cfg.scale as f64) / 100.0);
    css = css.replace("\"Adwaita Sans\"", &format!("\"{font_fam}\""));

    // Extra Plume panel customization rules (styles, islands, radii, module padding, typography, new modules).
    let scale_f = cfg.scale as f64 / 100.0;
    let sc = |v: i64| -> i64 { ((v as f64) * scale_f).round().max(0.0) as i64 };
    let mod_pad = sc(cfg.module_padding).max(1);
    let mod_rad = sc(cfg.module_radius);
    let bar_rad = sc(cfg.radius);
    let bw = cfg.border_width.clamp(0, 4);

    let mut extra = String::from("\n/* --- Plume panel customization --- */\n");
    if cfg.font_weight > 0 {
        extra.push_str(&format!("* {{ font-weight: {}; }}\n", cfg.font_weight));
    }
    extra.push_str(
        "#custom-launcher-text, #cpu, #temperature, #disk, #backlight, #privacy {\n\
         color: @text;\n\
         margin: 4px 0;\n\
         font-feature-settings: \"tnum\";\n\
         }\n\
         #custom-launcher-text:hover, #cpu:hover, #temperature:hover, #disk:hover, #backlight:hover, #taskbar button:hover {\n\
         color: @text;\n\
         background-color: @hover;\n\
         }\n\
         #taskbar button { padding: 0 6px; margin: 4px 1px; color: @muted; }\n\
         #taskbar button.active { color: @text; background-color: alpha(@accent, 0.22); }\n\
         #cpu.warning, #temperature.critical { color: @warning; }\n\
         #cpu.critical { background: alpha(@danger, 0.14); color: @danger; }\n\
         #custom-sep1, #custom-sep2 { color: alpha(@muted, 0.55); padding: 0 2px; margin: 0; }\n",
    );
    extra.push_str(&format!(
        "#image.plume, #custom-launcher-text, #custom-ws1, #custom-ws2, #custom-ws3, #custom-ws4, #custom-ws5, \
         #taskbar button, #pulseaudio, #clock, #network, #battery, #custom-settings, #custom-power, #custom-kbd, \
         #memory, #cpu, #temperature, #disk, #backlight, #privacy {{ border-radius: {mod_rad}px; }}\n"
    ));
    if !vertical {
        extra.push_str(&format!(
            "#custom-launcher-text, #pulseaudio, #network, #battery, #custom-settings, #custom-power, \
             #custom-kbd, #memory, #cpu, #temperature, #disk, #backlight, #privacy {{ padding: 0 {mod_pad}px; }}\n\
             #clock {{ padding: 0 {}px; }}\n",
            mod_pad + 2
        ));
    }

    match cfg.style.as_str() {
        "islands" => {
            extra.push_str(
                "window#waybar, window#waybar.top, window#waybar.bottom, window#waybar.left, window#waybar.right { background: transparent; border: none; }\n",
            );
            let island_border = if bw > 0 {
                format!("{bw}px solid {border_hex}")
            } else {
                "none".to_owned()
            };
            extra.push_str(&format!(
                "#image.plume, #custom-launcher-text, #custom-ws1, #custom-ws2, #custom-ws3, #custom-ws4, #custom-ws5, \
                 #taskbar button, #tray, #pulseaudio, #clock, #network, #battery, #custom-settings, #custom-power, \
                 #custom-kbd, #memory, #cpu, #temperature, #disk, #backlight, #privacy {{ \
                 background: {module_bg_color}; border: {island_border}; border-radius: {mod_rad}px; margin: 2px 0; }}\n\
                 #taskbar {{ background: transparent; border: none; margin: 0; }}\n\
                 #image.plume:hover, #custom-launcher-text:hover, #custom-ws1:hover, #custom-ws2:hover, #custom-ws3:hover, #custom-ws4:hover, #custom-ws5:hover, \
                 #pulseaudio:hover, #clock:hover, #network:hover, #battery:hover, #custom-settings:hover, \
                 #custom-kbd:hover, #memory:hover, #cpu:hover, #temperature:hover, #disk:hover, #backlight:hover, #taskbar button:hover {{ \
                 background: {hover_hex}; }}\n\
                 #custom-power:hover {{ background: alpha(@danger, 0.22); color: @danger; }}\n"
            ));
        }
        "floating" | "capsule" => {
            let eff_rad = if cfg.style == "capsule" && bar_rad == 0 {
                sc(20)
            } else {
                bar_rad
            };
            let bdr = if bw > 0 {
                format!("{bw}px solid {border_hex}")
            } else {
                "none".to_owned()
            };
            extra.push_str(&format!(
                "window#waybar, window#waybar.top, window#waybar.bottom, window#waybar.left, window#waybar.right {{ \
                 background: {base_color}; border: {bdr}; border-radius: {eff_rad}px; }}\n"
            ));
        }
        _ => {
            if bar_rad > 0 {
                extra.push_str(&format!("window#waybar {{ border-radius: {bar_rad}px; }}\n"));
            }
            let edge = match cfg.position.as_str() {
                "bottom" => "border-top",
                "left" => "border-right",
                "right" => "border-left",
                _ => "border-bottom",
            };
            if bw == 0 {
                extra.push_str("window#waybar.top, window#waybar.bottom, window#waybar.left, window#waybar.right { border: none; }\n");
            } else if bw != 1 {
                extra.push_str(&format!("window#waybar.{} {{ {edge}: {bw}px solid {border_hex}; }}\n", cfg.position));
            }
        }
    }

    match cfg.ws_active.as_str() {
        "pill" => {
            let text_on_accent = selection_text(accent_hex);
            extra.push_str(&format!(
                "#custom-ws1.active, #custom-ws2.active, #custom-ws3.active, #custom-ws4.active, #custom-ws5.active {{ \
                 background-image: none; background-color: @accent; color: {text_on_accent}; }}\n"
            ));
        }
        "outline" => {
            extra.push_str(
                "#custom-ws1.active, #custom-ws2.active, #custom-ws3.active, #custom-ws4.active, #custom-ws5.active { \
                 background-image: none; background-color: alpha(@accent, 0.16); border: 1px solid @accent; color: @text; }\n",
            );
        }
        _ => {}
    }

    if !cfg.memory_color.is_empty() {
        extra.push_str(&format!(
            "#memory:not(.warning):not(.critical) {{ color: {}; }}\n",
            cfg.memory_color
        ));
    }

    let custom_css = load_custom_css();
    if !custom_css.trim().is_empty() {
        extra.push_str("\n/* --- panel-custom.css --- */\n");
        extra.push_str(&custom_css);
        extra.push('\n');
    }

    css.push_str(&extra);
    write_changed(&dir.join("style.css"), &css).unwrap_or(false)
}

fn system_time_locale() -> Option<String> {
    let ptr = unsafe { setlocale(LC_TIME, c"".as_ptr()) };
    if ptr.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned();
    (!s.is_empty()).then_some(s)
}

fn taskbar_format(cfg: &PanelConfig) -> String {
    let max_len = cfg.taskbar_max_len.clamp(8, 40);
    match cfg.taskbar_style.as_str() {
        "icons" => "{icon}".to_owned(),
        "both" => format!("{{icon}} {{title:.{max_len}}}"),
        _ => format!("{{title:.{max_len}}}"),
    }
}

fn expand_module(id: &str, cfg: &PanelConfig) -> Vec<Value> {
    let mut out = Vec::new();
    let push = |out: &mut Vec<Value>, s: &str| out.push(Value::Str(s.to_owned()));
    match id {
        "launcher" => {
            if cfg.launcher_only_text && !cfg.launcher_text.is_empty() {
                push(&mut out, "custom/launcher-text");
            } else {
                push(&mut out, "image#plume");
                if !cfg.launcher_text.is_empty() {
                    push(&mut out, "custom/launcher-text");
                }
            }
        }
        "workspaces" => {
            for i in 1..=5 {
                push(&mut out, &format!("custom/ws{i}"));
            }
        }
        "taskbar" => push(&mut out, "wlr/taskbar"),
        "clock" => push(&mut out, "clock"),
        "memory" => push(&mut out, "memory"),
        "cpu" => push(&mut out, "cpu"),
        "temperature" => push(&mut out, "temperature"),
        "disk" => push(&mut out, "disk"),
        "network" => push(&mut out, "network"),
        "audio" => push(&mut out, "pulseaudio"),
        "backlight" => push(&mut out, "backlight"),
        "battery" => push(&mut out, "battery"),
        "kbd" => push(&mut out, "custom/kbd"),
        "tray" => push(&mut out, "tray"),
        "settings" => push(&mut out, "custom/settings"),
        "power" => push(&mut out, "custom/power"),
        "privacy" => push(&mut out, "privacy"),
        "sep1" => push(&mut out, "custom/sep1"),
        "sep2" => push(&mut out, "custom/sep2"),
        _ => {}
    }
    out
}

fn write_waybar_config(rt: &Path, panel: &PanelCfg, logo_path: &Path) -> bool {
    let path = rt.join("waybar/config.jsonc");
    let Ok(previous_raw) = fs::read_to_string(&path) else {
        return false;
    };
    let Ok(mut config) = json::parse(&previous_raw) else {
        return false;
    };
    let previous_normalized = config.to_pretty_string();
    let cfg = &panel.cfg;

    if let Some(img) = config.get_mut("image#plume") {
        img.insert("path", Value::Str(logo_path.to_string_lossy().into_owned()));
    }
    config.insert("position", Value::Str(cfg.position.clone()));
    config.insert("spacing", Value::Int(cfg.spacing.clamp(0, 24)));

    let vertical = matches!(cfg.position.as_str(), "left" | "right");
    for key in ["margin-top", "margin-bottom", "margin-left", "margin-right"] {
        config.remove(key);
    }
    let mx = cfg.margin_x.clamp(0, 64);
    let my = cfg.margin_y.clamp(0, 32);
    if mx > 0 || my > 0 {
        match cfg.position.as_str() {
            "bottom" => {
                if my > 0 { config.insert("margin-bottom", Value::Int(my)); }
                if mx > 0 {
                    config.insert("margin-left", Value::Int(mx));
                    config.insert("margin-right", Value::Int(mx));
                }
            }
            "left" => {
                if mx > 0 { config.insert("margin-left", Value::Int(mx)); }
                if my > 0 {
                    config.insert("margin-top", Value::Int(my));
                    config.insert("margin-bottom", Value::Int(my));
                }
            }
            "right" => {
                if mx > 0 { config.insert("margin-right", Value::Int(mx)); }
                if my > 0 {
                    config.insert("margin-top", Value::Int(my));
                    config.insert("margin-bottom", Value::Int(my));
                }
            }
            _ => {
                if my > 0 { config.insert("margin-top", Value::Int(my)); }
                if mx > 0 {
                    config.insert("margin-left", Value::Int(mx));
                    config.insert("margin-right", Value::Int(mx));
                }
            }
        }
    }

    let (left_ids, center_ids, right_ids) = if cfg.custom_layout {
        (
            cfg.modules_left.clone(),
            cfg.modules_center.clone(),
            cfg.modules_right.clone(),
        )
    } else {
        let mut left = cfg.modules_left.clone();
        let center = cfg.modules_center.clone();
        let mut right: Vec<String> = cfg
            .modules_right
            .iter()
            .filter(|m| m.as_str() != "tray")
            .cloned()
            .collect();
        if vertical {
            left.push("tray".to_owned());
        } else {
            right.insert(0, "tray".to_owned());
        }
        (left, center, right)
    };

    let expand_all = |ids: &[String]| -> Vec<Value> {
        let mut res = Vec::new();
        for id in ids {
            res.extend(expand_module(id, cfg));
        }
        res
    };
    config.insert("modules-left", Value::Array(expand_all(&left_ids)));
    config.insert("modules-center", Value::Array(expand_all(&center_ids)));
    config.insert("modules-right", Value::Array(expand_all(&right_ids)));

    let scale_f = cfg.scale as f64 / 100.0;
    if !vertical {
        config.remove("width");
        config.insert(
            "height",
            Value::Int(((40 + cfg.height_extra) as f64 * scale_f).round().max(24.0) as i64),
        );
    } else {
        config.remove("height");
        config.insert(
            "width",
            Value::Int(((48 + cfg.height_extra) as f64 * scale_f).round().max(32.0) as i64),
        );
    }

    if !cfg.launcher_text.is_empty() {
        let escaped_fmt = cfg
            .launcher_text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('{', "{{")
            .replace('}', "}}");
        config.insert(
            "custom/launcher-text",
            Value::obj(vec![
                ("format", Value::Str(escaped_fmt)),
                ("on-click", Value::Str("plume-launcher".to_owned())),
                ("tooltip", Value::Bool(false)),
            ]),
        );
    } else {
        config.remove("custom/launcher-text");
    }

    for i in 1..=5 {
        let key = format!("custom/ws{i}");
        if let Some(ws) = config.get_mut(&key) {
            let exec = if cfg.ws_style == "numbers" {
                format!("plume-ws get {i}")
            } else {
                format!("plume-ws get {i} {}", cfg.ws_style)
            };
            ws.insert("exec", Value::Str(exec));
        }
    }

    let short = vertical || panel.compact;
    if let Some(mem) = config.get_mut("memory") {
        mem.insert("interval", Value::Int(cfg.memory_interval.clamp(1, 30)));
        mem.insert(
            "states",
            Value::obj(vec![
                ("warning", Value::Int(cfg.memory_warn.clamp(30, 95))),
                ("critical", Value::Int(cfg.memory_crit.clamp(50, 100))),
            ]),
        );
        let fmt = if vertical {
            "ОЗУ\n{percentage}%".to_owned()
        } else if cfg.memory_style == "custom" && !cfg.memory_format.is_empty() {
            cfg.memory_format.clone()
        } else if short && cfg.memory_style == "label" {
            "󰍛 {percentage}%".to_owned()
        } else {
            match cfg.memory_style.as_str() {
                "icon" => "󰍛 {percentage}%",
                "percent" => "{percentage}%",
                "gib" => "{used:.1f}/{total:.1f} ГиБ",
                _ => "ОЗУ  {percentage}%",
            }
            .to_owned()
        };
        mem.insert("format", Value::Str(fmt));
    }

    if let Some(pa) = config.get_mut("pulseaudio") {
        pa.insert(
            "format",
            Value::Str(
                if short || cfg.audio_style == "icon" {
                    "{icon}"
                } else {
                    "{icon}  {volume}%"
                }
                .to_owned(),
            ),
        );
    }
    if let Some(net) = config.get_mut("network") {
        if !short && cfg.network_style == "full" {
            net.insert("format-wifi", Value::Str("󰤨  {essid}".to_owned()));
            net.insert("format-ethernet", Value::Str("󰈀  LAN".to_owned()));
            net.insert("format-disconnected", Value::Str("󰤭  Нет".to_owned()));
        } else {
            net.insert("format-wifi", Value::Str("󰤨".to_owned()));
            net.insert("format-ethernet", Value::Str("󰈀".to_owned()));
            net.insert("format-disconnected", Value::Str("󰤭".to_owned()));
        }
    }
    if let Some(clock) = config.get_mut("clock") {
        if let Some(loc) = system_time_locale() {
            clock.insert("locale", Value::Str(loc));
        } else {
            clock.remove("locale");
        }
        let fmt = if vertical {
            "{:%H\n%M}".to_owned()
        } else if short && cfg.clock_style == "default" {
            "{:%H:%M}".to_owned()
        } else {
            match cfg.clock_style.as_str() {
                "time" => "{:%H:%M}".to_owned(),
                "seconds" => "{:%H:%M:%S}".to_owned(),
                "date_time" => "{:L%d.%m  %H:%M}".to_owned(),
                "full" => "{:L%A, %e %B  %H:%M:%S}".to_owned(),
                "custom" if !cfg.clock_format.is_empty() => cfg.clock_format.clone(),
                _ => "{:L%a, %e %b  %H:%M}".to_owned(),
            }
        };
        clock.insert("format", Value::Str(fmt));
        let custom_secs = cfg.clock_style == "custom" && {
            let bytes = cfg.clock_format.as_bytes();
            let mut i = 0usize;
            let mut has = false;
            while i < bytes.len() {
                if bytes[i] == b'%' {
                    i += 1;
                    if i < bytes.len() && bytes[i] == b'%' {
                        i += 1;
                        continue;
                    }
                    while i < bytes.len()
                        && (bytes[i].is_ascii_digit()
                            || matches!(bytes[i], b'-' | b'_' | b'0' | b'^' | b'#' | b'E' | b'O'))
                    {
                        i += 1;
                    }
                    if i < bytes.len()
                        && matches!(bytes[i], b'S' | b's' | b'T' | b'X' | b'r' | b'c' | b'+')
                    {
                        has = true;
                        break;
                    }
                }
                i += 1;
            }
            has
        };
        if cfg.clock_style == "seconds" || cfg.clock_style == "full" || custom_secs {
            clock.insert("interval", Value::Int(1));
        } else {
            clock.insert("interval", Value::Int(60));
        }
    }
    if let Some(bat) = config.get_mut("battery") {
        let icon_only = short || cfg.battery_style == "icon";
        bat.insert(
            "format",
            Value::Str(if icon_only { "{icon}" } else { "{icon}  {capacity}%" }.to_owned()),
        );
        bat.insert(
            "format-charging",
            Value::Str(if icon_only { "󰂄" } else { "󰂄  {capacity}%" }.to_owned()),
        );
    }

    let cpu_fmt = if vertical {
        "ЦП\n{usage}%".to_owned()
    } else {
        match cfg.cpu_style.as_str() {
            "icon" => "󰻠 {usage}%",
            "percent" => "{usage}%",
            _ => "ЦП  {usage}%",
        }
        .to_owned()
    };
    config.insert(
        "cpu",
        Value::obj(vec![
            ("interval", Value::Int(cfg.cpu_interval.clamp(1, 30))),
            ("format", Value::Str(cpu_fmt)),
            ("states", Value::obj(vec![("warning", Value::Int(75)), ("critical", Value::Int(92))])),
            ("on-click", Value::Str("plume-monitor".to_owned())),
        ]),
    );
    config.insert(
        "temperature",
        Value::obj(vec![
            ("interval", Value::Int(3)),
            ("critical-threshold", Value::Int(82)),
            ("format", Value::Str("󰔏 {temperatureC}°".to_owned())),
            ("format-critical", Value::Str("󰸁 {temperatureC}°".to_owned())),
            ("on-click", Value::Str("plume-monitor".to_owned())),
        ]),
    );
    config.insert(
        "disk",
        Value::obj(vec![
            ("interval", Value::Int(30)),
            ("path", Value::Str(cfg.disk_path.clone())),
            ("format", Value::Str("󰋊 {percentage_used}%".to_owned())),
            (
                "tooltip-format",
                Value::Str("{path}\nЗанято {used} из {total}\nСвободно {free}".to_owned()),
            ),
            ("on-click", Value::Str("plume-files".to_owned())),
        ]),
    );
    config.insert(
        "backlight",
        Value::obj(vec![
            ("format", Value::Str("{icon} {percent}%".to_owned())),
            (
                "format-icons",
                Value::Array(vec![
                    Value::Str("󰃞".to_owned()),
                    Value::Str("󰃟".to_owned()),
                    Value::Str("󰃠".to_owned()),
                ]),
            ),
            ("on-scroll-up", Value::Str("plume-osd brightness up".to_owned())),
            ("on-scroll-down", Value::Str("plume-osd brightness down".to_owned())),
            ("tooltip-format", Value::Str("Яркость: {percent}%".to_owned())),
        ]),
    );
    config.insert(
        "privacy",
        Value::obj(vec![
            ("icon-spacing", Value::Int(4)),
            ("icon-size", Value::Int((16.0 * scale_f).round().max(12.0) as i64)),
            ("transition-duration", Value::Int(200)),
            (
                "modules",
                Value::Array(vec![
                    Value::obj(vec![("type", Value::Str("screenshare".to_owned())), ("tooltip", Value::Bool(true))]),
                    Value::obj(vec![("type", Value::Str("audio-in".to_owned())), ("tooltip", Value::Bool(true))]),
                ]),
            ),
        ]),
    );
    config.insert(
        "wlr/taskbar",
        Value::obj(vec![
            ("format", Value::Str(taskbar_format(cfg))),
            ("icon-size", Value::Int((18.0 * scale_f).round().max(12.0) as i64)),
            ("on-click", Value::Str("activate".to_owned())),
            ("on-click-middle", Value::Str("close".to_owned())),
            ("tooltip-format", Value::Str("{title}".to_owned())),
        ]),
    );
    let sep = {
        let g = separator_glyph(&cfg.separator_style);
        if g.is_empty() { "|" } else { g }
    };
    for s in ["custom/sep1", "custom/sep2"] {
        config.insert(
            s,
            Value::obj(vec![
                ("format", Value::Str(sep.to_owned())),
                ("tooltip", Value::Bool(false)),
            ]),
        );
    }

    if let Some(img) = config.get_mut("image#plume") {
        let base = if vertical { 22.0 } else { 24.0 };
        img.insert("size", Value::Int((base * scale_f).round() as i64));
    }
    if let Some(tray) = config.get_mut("tray") {
        tray.insert("icon-size", Value::Int((18.0 * scale_f).round() as i64));
    }

    let updated = config.to_pretty_string();
    write_changed(&path, &updated).unwrap_or(false) && updated != previous_normalized
}

fn write_gtk_themes(rt: &Path, p: &HashMap<String, String>) {
    let tdir = rt.join("share/themes/Plume");
    let _ = fs::create_dir_all(tdir.join("gtk-3.0"));
    let _ = fs::create_dir_all(tdir.join("gtk-4.0"));
    let style_id = pal(p, "style", "plume");
    let (ctrl_rad, close_hover, border_css) = match style_id {
        "liquid-glass" => ("9999px", "#ff453a", "transparent"),
        "apple-classic" => ("6px", "#ff453a", pal(p, "border", "#d6d6da")),
        "material-you" => ("9999px", pal(p, "danger", "#b3261e"), "transparent"),
        "one-ui" => ("9999px", "#d93e3e", "transparent"),
        "nothing" => ("9999px", "#d71921", pal(p, "border", "#2c2c2e")),
        "fluent" => ("4px", "#c42b1c", pal(p, "border", "#3d3d3d")),
        _ => ("6px", "#e04f3e", pal(p, "border", "#383c43")),
    };
    let entry_rad = match style_id {
        "liquid-glass" | "one-ui" | "nothing" => "9999px",
        "material-you" => "12px",
        "fluent" => "4px",
        _ => "6px",
    };
    let titlebtn_css = match style_id {
        "liquid-glass" | "apple-classic" => r#"
  border-radius: 9999px;
  min-width: 12px;
  min-height: 12px;
  margin: 0 4px;
  padding: 0;
  border: none;
  box-shadow: inset 0 0 0 1px rgba(0, 0, 0, 0.14);"#,
        "fluent" => r#"
  border-radius: 0;
  min-width: 44px;
  min-height: 32px;
  margin: 0;
  border: none;"#,
        "material-you" | "one-ui" | "nothing" => r#"
  border-radius: 9999px;
  border: 1px solid transparent;"#,
        _ => r#"
  border-radius: 5px;
  border: 1px solid transparent;"#,
    };
    let traffic_dots = if matches!(style_id, "liquid-glass" | "apple-classic") {
        r#"
headerbar button.titlebutton.close, .titlebar button.titlebutton.close,
headerbar windowcontrols > button.close, .titlebar windowcontrols > button.close { background-color: #ff5f57; color: transparent; }
headerbar button.titlebutton.minimize, .titlebar button.titlebutton.minimize,
headerbar windowcontrols > button.minimize, .titlebar windowcontrols > button.minimize { background-color: #febc2e; color: transparent; }
headerbar button.titlebutton.maximize, .titlebar button.titlebutton.maximize,
headerbar windowcontrols > button.maximize, .titlebar windowcontrols > button.maximize { background-color: #28c840; color: transparent; }
headerbar button.titlebutton.close:hover, .titlebar button.titlebutton.close:hover,
headerbar windowcontrols > button.close:hover, .titlebar windowcontrols > button.close:hover { background-color: #ff5f57; border-color: transparent; color: #4d0000; }
headerbar button.titlebutton.minimize:hover, .titlebar button.titlebutton.minimize:hover,
headerbar windowcontrols > button.minimize:hover, .titlebar windowcontrols > button.minimize:hover { background-color: #febc2e; border-color: transparent; color: #995700; }
headerbar button.titlebutton.maximize:hover, .titlebar button.titlebutton.maximize:hover,
headerbar windowcontrols > button.maximize:hover, .titlebar windowcontrols > button.maximize:hover { background-color: #28c840; border-color: transparent; color: #006500; }
window:backdrop headerbar button.titlebutton, window:backdrop .titlebar button.titlebutton,
window:backdrop headerbar windowcontrols > button, window:backdrop .titlebar windowcontrols > button { background-color: rgba(142, 142, 147, 0.45); box-shadow: none; color: transparent; }
window:backdrop headerbar button.titlebutton.close:hover, window:backdrop .titlebar button.titlebutton.close:hover,
window:backdrop headerbar windowcontrols > button.close:hover, window:backdrop .titlebar windowcontrols > button.close:hover { background-color: #ff5f57; color: #4d0000; }
window:backdrop headerbar button.titlebutton.minimize:hover, window:backdrop .titlebar button.titlebutton.minimize:hover,
window:backdrop headerbar windowcontrols > button.minimize:hover, window:backdrop .titlebar windowcontrols > button.minimize:hover { background-color: #febc2e; color: #995700; }
window:backdrop headerbar button.titlebutton.maximize:hover, window:backdrop .titlebar button.titlebutton.maximize:hover,
window:backdrop headerbar windowcontrols > button.maximize:hover, window:backdrop .titlebar windowcontrols > button.maximize:hover { background-color: #28c840; color: #006500; }
"#
    } else {
        ""
    };
    let header_sep = if matches!(style_id, "material-you" | "one-ui") {
        "none"
    } else if style_id == "nothing" {
        "1px dashed @borders"
    } else {
        "1px solid @borders"
    };
    let header_sep_gtk4 = if matches!(style_id, "material-you" | "one-ui") {
        "none".to_owned()
    } else if style_id == "nothing" {
        format!("1px dashed {}", pal(p, "border", "#2c2c2e"))
    } else {
        format!("1px solid {}", pal(p, "border", "#383c43"))
    };

    let gtk3 = format!(
        r#"@import url("{gtk3_base}");

@define-color theme_bg_color {bg};
@define-color theme_base_color {bg};
@define-color theme_fg_color {fg};
@define-color theme_text_color {fg};
@define-color theme_selected_bg_color {accent};
@define-color theme_selected_fg_color {on_accent};
@define-color borders {border};
@define-color insensitive_bg_color {base};
@define-color insensitive_fg_color {muted};

window, tooltip {{
  font-family: "{family}", sans-serif;
}}
window, .background {{
  background-color: {bg};
  color: {fg};
}}
window.csd, window.csd decoration, window.csd headerbar,
window.csd .titlebar, window.csd .background {{
  border-radius: 0;
}}
menubar, toolbar, headerbar, .titlebar {{
  background-color: {base};
  background-image: none;
  color: {fg};
  border-color: {border};
  border-bottom: {header_sep};
  box-shadow: none;
}}
.thunar .sidebar, .thunar .sidebar .view, .thunar treeview.sidebar {{
  background-color: {base};
  color: {fg};
}}
.thunar .standard-view .view, .thunar treeview.view, .thunar iconview.view {{
  background-color: {bg};
  color: {fg};
}}
.thunar treeview.view:selected:focus, .thunar .sidebar .view:selected:focus {{
  background-color: {accent};
  color: {on_accent};
}}
entry {{
  background-color: {hover};
  color: {fg};
  border: 1px solid {border};
  border-radius: {entry_rad};
  box-shadow: none;
}}
entry:focus {{
  border-color: {accent};
}}
button {{
  background-image: none;
  background-color: {hover};
  color: {fg};
  border: 1px solid {border_css};
  border-radius: {ctrl_rad};
  box-shadow: none;
}}
button:hover {{
  border-color: {accent};
}}
button.suggested-action, button.default {{
  background-color: {accent};
  color: {on_accent};
  border-color: transparent;
}}
headerbar button.titlebutton, .titlebar button.titlebutton {{
  background-image: none;
  background-color: transparent;
  box-shadow: none;
  color: {fg};{titlebtn_css}
}}
headerbar button.titlebutton:hover, .titlebar button.titlebutton:hover {{
  background-color: {hover};
  border-color: {border};
}}
headerbar button.titlebutton.close:hover, .titlebar button.titlebutton.close:hover {{
  background-color: {close_hover};
  border-color: {close_hover};
  color: #ffffff;
}}{traffic_dots}
notebook > header {{
  background-color: {base};
  border-color: {border};
}}
notebook > header tab:checked {{
  background-color: {bg};
  color: {fg};
  box-shadow: inset 0 -2px {accent};
}}
menu, .menu {{
  background-color: {bg};
  color: {fg};
  border: 1px solid {border};
}}
menu menuitem:hover, .menu menuitem:hover {{
  background-color: {accent};
  color: {on_accent};
}}
"#,
        gtk3_base = pal(p, "gtk3_base", "resource:///org/gtk/libgtk/theme/Adwaita/gtk-contained-dark.css"),
        bg = pal(p, "bg", "#1c1e22"),
        fg = pal(p, "fg", "#f1f2f4"),
        accent = pal(p, "accent", "#2f7fe6"),
        on_accent = pal(p, "on_accent", "#ffffff"),
        border = pal(p, "border", "#383c43"),
        base = pal(p, "base", "#16181c"),
        muted = pal(p, "muted", "#9da4b0"),
        family = pal(p, "family", "Adwaita Sans"),
        hover = pal(p, "hover", "#26292e"),
    );
    let _ = write_changed(&tdir.join("gtk-3.0/gtk.css"), &gtk3);

    let gtk4 = format!(
        r#"@import url("{gtk4_base}");

@define-color window_bg_color {bg};
@define-color window_fg_color {fg};
@define-color view_bg_color {base};
@define-color view_fg_color {fg};
@define-color headerbar_bg_color {base};
@define-color headerbar_fg_color {fg};
@define-color headerbar_border_color {border};
@define-color card_bg_color {card};
@define-color card_fg_color {fg};
@define-color popover_bg_color {bg};
@define-color popover_fg_color {fg};
@define-color dialog_bg_color {bg};
@define-color dialog_fg_color {fg};
@define-color accent_bg_color {accent};
@define-color accent_fg_color {on_accent};
@define-color accent_color {accent};

window, tooltip {{
  font-family: "{family}", sans-serif;
}}
window, window.background {{
  background-color: {bg};
  color: {fg};
}}
window.csd, window.csd headerbar, window.csd .titlebar {{
  border-radius: 0;
}}
headerbar, .titlebar {{
  background-color: {base};
  background-image: none;
  color: {fg};
  border-bottom: {header_sep_gtk4};
  box-shadow: none;
}}
notebook > header {{
  background-color: {base};
  border-color: {border};
}}
notebook > stack {{
  background-color: {bg};
}}
popover > contents {{
  background-color: {bg};
  color: {fg};
  border: 1px solid {border};
}}
button, window.dialog button {{
  background-image: none;
  background-color: {hover};
  color: {fg};
  border: 1px solid {border_css};
  border-radius: {ctrl_rad};
  box-shadow: none;
}}
button:hover, window.dialog button:hover {{
  border-color: {accent};
}}
button.suggested-action, button.default,
window.dialog button.suggested-action, window.dialog button.default {{
  background-color: {accent};
  color: {on_accent};
  border-color: transparent;
}}
checkbutton > check {{
  border-radius: {check_rad};
}}
checkbutton > check:checked {{
  background-color: {accent};
  border-color: {accent};
  color: {on_accent};
}}
headerbar windowcontrols > button, .titlebar windowcontrols > button {{
  background-image: none;
  background-color: transparent;
  box-shadow: none;
  color: {fg};{titlebtn_css}
}}
headerbar windowcontrols > button:hover, .titlebar windowcontrols > button:hover {{
  background-color: {hover};
  border-color: {border};
}}
headerbar windowcontrols > button.close:hover, .titlebar windowcontrols > button.close:hover {{
  background-color: {close_hover};
  border-color: {close_hover};
  color: #ffffff;
}}{traffic_dots}
entry {{
  background-color: {base};
  color: {fg};
  border: 1px solid {border};
  border-radius: {entry_rad};
}}
entry:focus-within {{
  border-color: {accent};
}}
"#,
        gtk4_base = pal(p, "gtk4_base", "resource:///org/gtk/libgtk/theme/Default/Default-dark.css"),
        bg = pal(p, "bg", "#1c1e22"),
        card = pal(p, "card", "#26292e"),
        fg = pal(p, "fg", "#f1f2f4"),
        base = pal(p, "base", "#16181c"),
        border = pal(p, "border", "#383c43"),
        accent = pal(p, "accent", "#2f7fe6"),
        on_accent = pal(p, "on_accent", "#ffffff"),
        family = pal(p, "family", "Adwaita Sans"),
        hover = pal(p, "hover", "#26292e"),
        check_rad = if matches!(style_id, "material-you" | "one-ui") { "9999px" } else { "4px" },
    );
    let _ = write_changed(&tdir.join("gtk-4.0/gtk.css"), &gtk4);
}

fn mako_hex_alpha(hex: &str, opacity_pct: i64) -> String {
    let alpha = ((255.0 * opacity_pct.clamp(50, 100) as f64) / 100.0).round() as u8;
    if alpha == 255 {
        hex.to_owned()
    } else {
        format!("{hex}{alpha:02x}")
    }
}

fn write_mako(rt: &Path, p: &HashMap<String, String>) -> bool {
    let dir = rt.join("mako");
    let _ = fs::create_dir_all(&dir);
    let Ok(cfg) = fs::read_to_string(root_dir().join("config/mako/config")) else {
        return false;
    };
    let prefs = preferences("notifications.ini");
    let anchor = prefs
        .get("anchor")
        .map(String::as_str)
        .filter(|v| matches!(*v, "top-right" | "top-left" | "bottom-right" | "bottom-left" | "top-center"))
        .unwrap_or("top-right");
    let spec = plume::style::style_spec(pal(p, "style", "plume"));
    let opacity = prefs
        .get("opacity")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(spec.mako_opacity)
        .clamp(50, 100);
    let radius = prefs
        .get("radius")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(spec.mako_radius)
        .clamp(0, 28);
    let timeout_ms = prefs
        .get("timeout_secs")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(5)
        .clamp(2, 15)
        * 1000;
    let bg_val = mako_hex_alpha(pal(p, "bg", "#1c1e22"), opacity);
    let radius_val = radius.to_string();
    let border_size_val = spec.mako_border_size.to_string();
    let timeout_val = timeout_ms.to_string();
    let font_val = format!("{} {}", pal(p, "family", "Adwaita Sans"), pal(p, "size", "10.5"));
    let fields = [
        ("font=", font_val.as_str()),
        ("background-color=", bg_val.as_str()),
        ("text-color=", pal(p, "fg", "#f1f2f4")),
        ("border-color=", pal(p, "border", "#383c43")),
        ("border-size=", border_size_val.as_str()),
        ("border-radius=", radius_val.as_str()),
        ("default-timeout=", timeout_val.as_str()),
    ];
    let mut out = String::with_capacity(cfg.len() + 96);
    let mut has_anchor = false;
    for line in cfg.split_inclusive('\n') {
        let stripped = line.trim_end_matches('\n');
        if stripped.starts_with("anchor=") {
            out.push_str(&format!("anchor={anchor}\n"));
            has_anchor = true;
        } else if let Some((prefix, val)) = fields.iter().find(|(pre, _)| stripped.starts_with(pre)) {
            out.push_str(prefix);
            out.push_str(val);
            if line.ends_with('\n') {
                out.push('\n');
            }
        } else {
            out.push_str(line);
        }
    }
    if !has_anchor {
        if let Some(pos) = out.find("\n[") {
            out.insert_str(pos, &format!("\nanchor={anchor}"));
        } else {
            out.push_str(&format!("\nanchor={anchor}\n"));
        }
    }
    write_changed(&dir.join("config"), &out).unwrap_or(false)
}

fn write_logo(rt: &Path, mode: &str, panel: &PanelCfg) -> (PathBuf, bool) {
    let dir = rt.join("waybar");
    let _ = fs::create_dir_all(&dir);
    let direct_src = if panel.cfg.logo == "custom" {
        panel.cfg.logo_file.clone()
    } else {
        builtin_raster_logo_path(&panel.cfg.logo)
    };
    if let Some(src) = direct_src.as_deref()
        && let Some(ext) = safe_logo_extension(src)
        && let Ok(bytes) = fs::read(src)
    {
        let target = dir.join(format!("plume-logo.{ext}"));
        let changed = write_bytes_changed(&target, &bytes).unwrap_or(false);
        return (target, changed);
    }
    let fallback_style = if matches!(panel.cfg.logo.as_str(), "custom" | "ouvert") {
        "mono"
    } else {
        panel.cfg.logo.as_str()
    };
    let target = dir.join("plume-logo.svg");
    let Some(svg) = render_logo_svg(fallback_style, mode) else {
        return (target, false);
    };
    let changed = write_changed(&target, &svg).unwrap_or(false);
    (target, changed)
}

fn apply_theme(rt: &Path, no_reload: bool, panel_only: bool, update_typography: bool) -> std::io::Result<()> {
    let (style, mode, accent, tint) = load_theme();
    let spec = plume::style::style_spec(&style);
    let mut panel = load_panel();
    let p = build_palette(&style, &mode, &accent, &tint);
    let pixels: i64 = pal(&p, "pixels", "14").parse().unwrap_or(14);
    panel.compact = compact_panel(&panel, pixels);

    let legacy_waybar = rt.join("waybar/config.jsonc").is_file();
    if legacy_waybar {
        let logo_mode = if p.get("mode").is_some_and(|m| m == "light") {
            "light"
        } else {
            mode.as_str()
        };
        let (logo_path, logo_changed) = write_logo(rt, logo_mode, &panel);
        let css_changed = write_waybar_css(rt, &p, &panel);
        let config_changed = write_waybar_config(rt, &panel, &logo_path);
        if !no_reload && (config_changed || css_changed || logo_changed) {
            request(if config_changed { "panel" } else { "theme" }, Vec::new());
        }
    } else if !no_reload {
        request("panel", Vec::new());
    }
    if panel_only {
        return Ok(());
    }

    let is_light = p.get("mode").is_some_and(|m| m == "light");
    let mut gset = Command::new("gsettings");
    gset.args([
        "set",
        "org.gnome.desktop.interface",
        "color-scheme",
        if is_light {
            "prefer-light"
        } else {
            "prefer-dark"
        },
    ]);
    let _ = run_with_timeout(&mut gset, 3);

    let mut wm_gset = Command::new("gsettings");
    wm_gset.args([
        "set",
        "org.gnome.desktop.wm.preferences",
        "button-layout",
        plume::style::gtk_button_layout(spec),
    ]);
    let _ = run_with_timeout(&mut wm_gset, 3);

    let icon_theme = plume::style::effective_icon_theme(spec, is_light);
    let mut ic_gset = Command::new("gsettings");
    ic_gset.args([
        "set",
        "org.gnome.desktop.interface",
        "icon-theme",
        &icon_theme,
    ]);
    let _ = run_with_timeout(&mut ic_gset, 3);

    write_gtk_themes(rt, &p);
    let mako_changed = write_mako(rt, &p);
    configure_wayfire(rt, Some(&p), update_typography, true)?;

    if no_reload {
        return Ok(());
    }
    let control = rt.join("control");
    if mako_changed
        && fs::metadata(&control).is_ok_and(|m| m.file_type().is_socket())
    {
        let mut mako = Command::new("makoctl");
        mako.arg("reload");
        let _ = run_with_timeout(&mut mako, 3);
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let no_reload = args.iter().any(|a| a == "--no-reload");
    let input_only = args.iter().any(|a| a == "--input");
    let windows_only = args.iter().any(|a| a == "--windows");
    let keybindings_only = args.iter().any(|a| a == "--keybindings");
    let panel_only = args.iter().any(|a| a == "--panel");
    let typography = args.iter().any(|a| a == "--typography");

    let Ok(rt_env) = env::var("PLUME_RUNTIME") else {
        return ExitCode::SUCCESS;
    };
    if rt_env.is_empty() {
        return ExitCode::SUCCESS;
    }
    let rt = PathBuf::from(rt_env);
    let lock_path = rt.join("config.lock");
    let _lock_file = match plume::runtime::open_lock_file(&lock_path) {
        Ok(f) => f,
        Err(err) => {
            eprintln!(
                "plume-apply-theme: failed to acquire lock {}: {err}",
                lock_path.display()
            );
            return ExitCode::FAILURE;
        }
    };
    let result = if input_only {
        configure_wayfire(&rt, None, true, false)
    } else if keybindings_only {
        plume::runtime::apply_keybindings_live(&rt)
    } else if windows_only {
        configure_wayfire(&rt, None, false, true)
    } else {
        apply_theme(&rt, no_reload, panel_only, typography)
    };
    if let Err(err) = result {
        eprintln!("plume-apply-theme: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::{expand_module, taskbar_format};
    use plume::panel::PanelConfig;

    #[test]
    fn taskbar_format_supports_icons_titles_and_both() {
        let mut cfg = PanelConfig {
            taskbar_max_len: 16,
            taskbar_style: "icons".into(),
            ..PanelConfig::default()
        };
        assert_eq!(taskbar_format(&cfg), "{icon}");

        cfg.taskbar_style = "titles".into();
        assert_eq!(taskbar_format(&cfg), "{title:.16}");

        cfg.taskbar_style = "both".into();
        assert_eq!(taskbar_format(&cfg), "{icon} {title:.16}");

        assert_eq!(expand_module("taskbar", &cfg).len(), 1);
    }
}
