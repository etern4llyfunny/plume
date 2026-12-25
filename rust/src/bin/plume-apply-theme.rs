//! Theme, Waybar, GTK, Mako, and Wayfire config generator (replaces `plume-apply-theme`).

use plume::{
    json::{self, Value},
    runtime::{
        builtin_raster_logo_path, call, configure_wayfire, normalize_panel_logo, preferences,
        render_logo_svg, request, root_dir, safe_logo_extension, valid_custom_logo_path,
        write_bytes_changed, write_changed,
    },
};
use rustix::fs::{FlockOperation, flock};
use std::{
    collections::{HashMap, HashSet},
    env,
    ffi::{CStr, c_char, c_int},
    fs::{self, OpenOptions},
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::{Duration, Instant},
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

fn load_theme() -> (String, String) {
    let values = preferences("theme.ini");
    let mode = if values.get("mode").map(String::as_str) == Some("light") {
        "light".to_owned()
    } else {
        "dark".to_owned()
    };
    let accent = values
        .get("accent")
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| valid_hex_color(s))
        .unwrap_or_else(|| "#2f7fe6".to_owned());
    (mode, accent)
}

struct PanelCfg {
    position: String,
    scale: i64,
    show_memory: bool,
    opacity: i64,
    logo: String,
    logo_file: Option<PathBuf>,
    compact: bool,
}

fn load_panel() -> PanelCfg {
    let panel = preferences("panel.ini");
    let position = match panel.get("position").map(String::as_str) {
        Some(p @ ("top" | "bottom" | "left" | "right")) => p.to_owned(),
        _ => "top".to_owned(),
    };
    let percent = |key: &str, low: i64, high: i64| -> i64 {
        let Some(val) = panel.get(key) else {
            return 100;
        };
        if val.is_empty() || val.len() > 9 || !val.bytes().all(|b| b.is_ascii_digit()) {
            return 100;
        }
        val.parse::<i64>().unwrap_or(100).clamp(low, high)
    };
    PanelCfg {
        position,
        scale: percent("scale", 75, 150),
        show_memory: panel.get("show_memory").map(String::as_str) != Some("false"),
        opacity: percent("opacity", 20, 100),
        logo: normalize_panel_logo(panel.get("logo").map(String::as_str)).to_owned(),
        logo_file: valid_custom_logo_path(panel.get("logo_file").map(String::as_str)),
        compact: false,
    }
}

fn run_with_timeout(cmd: &mut Command, secs: u64) -> Option<std::process::Output> {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        match child.try_wait().ok()? {
            Some(_) => return child.wait_with_output().ok(),
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

fn interface_font() -> String {
    let families: Vec<String> = fs::read_to_string(root_dir().join("config/gtk/fonts.list"))
        .unwrap_or_else(|_| "Adwaita Sans".to_owned())
        .lines()
        .map(str::to_owned)
        .collect();
    let selected = preferences("typography.ini").get("family").cloned();
    let mut cmd = Command::new("fc-list");
    cmd.args([":lang=ru", "-f", "%{family[0]}\\n"]);
    let Some(out) = run_with_timeout(&mut cmd, 2).filter(|o| o.status.success()) else {
        return families
            .first()
            .cloned()
            .unwrap_or_else(|| "Sans".to_owned());
    };
    let Ok(stdout) = String::from_utf8(out.stdout) else {
        return families
            .first()
            .cloned()
            .unwrap_or_else(|| "Sans".to_owned());
    };
    let installed: HashSet<&str> = stdout.lines().collect();
    if let Some(sel) = selected
        && families.iter().any(|f| f == &sel)
        && installed.contains(sel.as_str())
    {
        return sel;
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
    let vertical = matches!(panel.position.as_str(), "left" | "right");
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
    if panel.show_memory {
        normal += if vertical { 5 } else { 12 } * pixels;
    }
    length < (normal as f64) * (panel.scale as f64) / 100.0
}

fn selection_text(accent: &str) -> &'static str {
    let linear = |idx: usize| -> f64 {
        let c = u8::from_str_radix(&accent[idx..idx + 2], 16).unwrap_or(0) as f64 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let y = 0.2126 * linear(1) + 0.7152 * linear(3) + 0.0722 * linear(5);
    if y > 0.179 { "#000000" } else { "#ffffff" }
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
        if valid_hex_color(val) {
            colors.insert(name.to_owned(), val.to_owned());
        }
    }
    colors
}

fn build_palette(mode: &str, accent: &str) -> HashMap<String, String> {
    let css = fs::read_to_string(root_dir().join(format!("config/gtk/{mode}.css")))
        .unwrap_or_default();
    let mut p = parse_gtk_palette(&css);
    let large = preferences("accessibility.ini")
        .get("large_text")
        .is_some_and(|v| v == "true");
    let gtk = "resource:///org/gtk/libgtk/theme";
    let variant = if mode == "dark" { "-dark" } else { "" };
    p.insert("mode".into(), mode.into());
    p.insert("accent".into(), accent.into());
    p.insert("on_accent".into(), selection_text(accent).into());
    p.insert("family".into(), interface_font());
    p.insert("size".into(), if large { "13" } else { "10.5" }.into());
    p.insert("pixels".into(), if large { "18" } else { "14" }.into());
    p.insert(
        "gtk3_base".into(),
        format!("{gtk}/Adwaita/gtk-contained{variant}.css"),
    );
    p.insert(
        "gtk4_base".into(),
        format!("{gtk}/Default/Default-{mode}.css"),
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
            if bytes.get(i..i + 2) == Some(b"px") {
                let num: f64 = css[start..i].parse().unwrap_or(1.0);
                let scaled = (num * scale).round().max(1.0) as i64;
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

fn write_waybar_css(rt: &Path, p: &HashMap<String, String>, panel: &PanelCfg) -> bool {
    let dir = rt.join("waybar");
    let _ = fs::create_dir_all(&dir);
    let mut css = fs::read_to_string(root_dir().join("config/waybar/style.css")).unwrap_or_default();
    let alpha_byte = ((255.0 * (panel.opacity as f64) / 100.0).round() as i64).clamp(0, 255);
    let base_hex = &p["base"];
    let br = u8::from_str_radix(&base_hex[1..3], 16).unwrap_or(22);
    let bg = u8::from_str_radix(&base_hex[3..5], 16).unwrap_or(24);
    let bb = u8::from_str_radix(&base_hex[5..7], 16).unwrap_or(28);
    let alpha_css = format!("{:.3}", (alpha_byte as f64) / 255.0);
    let base_color = if alpha_byte >= 255 {
        base_hex.clone()
    } else {
        format!("rgba({br}, {bg}, {bb}, {alpha_css})")
    };
    let warning = if p["mode"] == "light" {
        "#925400"
    } else {
        "#f1bf6a"
    };
    for (name, color) in [
        ("base", base_color.as_str()),
        ("border", p["border"].as_str()),
        ("hover", p["hover"].as_str()),
        ("text", p["fg"].as_str()),
        ("muted", p["muted"].as_str()),
        ("accent", p["accent"].as_str()),
        ("danger", p["danger"].as_str()),
        ("warning", warning),
    ] {
        css = replace_define_color(&css, name, color);
    }
    let vertical = matches!(panel.position.as_str(), "left" | "right");
    if vertical {
        css = css.replace("window#waybar.vertical", "window#waybar");
    }
    if panel.compact {
        let orient = if vertical { "vertical" } else { "horizontal" };
        css = css.replace(&format!("window#waybar.compact.{orient}"), "window#waybar");
    }
    css = css.replace("\"Adwaita Sans\"", &format!("\"{}\"", p["family"]));
    css = css.replace("font-size: 14px;", &format!("font-size: {}px;", p["pixels"]));
    css = scale_px_values(&css, (panel.scale as f64) / 100.0);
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

fn write_waybar_config(rt: &Path, panel: &PanelCfg, logo_path: &Path) -> bool {
    let path = rt.join("waybar/config.jsonc");
    let Ok(previous_raw) = fs::read_to_string(&path) else {
        return false;
    };
    let Ok(mut config) = json::parse(&previous_raw) else {
        return false;
    };
    let previous_normalized = config.to_pretty_string();

    if let Some(img) = config.get_mut("image#plume") {
        img.insert("path", Value::Str(logo_path.to_string_lossy().into_owned()));
    }
    config.insert("position", Value::Str(panel.position.clone()));

    let vertical = matches!(panel.position.as_str(), "left" | "right");
    let mut left_modules: Vec<Value> = config
        .get("modules-left")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|v| v.as_str() != Some("tray"))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let mut right_modules: Vec<Value> = config
        .get("modules-right")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|v| !matches!(v.as_str(), Some("tray" | "memory")))
                .cloned()
                .collect()
        })
        .unwrap_or_default();

    if panel.show_memory {
        right_modules.insert(0, Value::Str("memory".to_owned()));
    }
    if vertical {
        left_modules.push(Value::Str("tray".to_owned()));
    } else {
        right_modules.insert(0, Value::Str("tray".to_owned()));
    }
    config.insert("modules-left", Value::Array(left_modules));
    config.insert("modules-right", Value::Array(right_modules));

    let scale_f = panel.scale as f64 / 100.0;
    if !vertical {
        config.remove("width");
        config.insert("height", Value::Int((40.0 * scale_f).round() as i64));
    } else {
        config.remove("height");
        config.insert("width", Value::Int((48.0 * scale_f).round() as i64));
    }

    let short = vertical || panel.compact;
    if let Some(mem) = config.get_mut("memory") {
        mem.insert(
            "format",
            Value::Str(
                if vertical {
                    "ОЗУ\n{percentage}%"
                } else if short {
                    "󰍛 {percentage}%"
                } else {
                    "ОЗУ  {percentage}%"
                }
                .to_owned(),
            ),
        );
    }
    if let Some(pa) = config.get_mut("pulseaudio") {
        pa.insert(
            "format",
            Value::Str(
                if short { "{icon}" } else { "{icon}  {volume}%" }.to_owned(),
            ),
        );
    }
    if let Some(clock) = config.get_mut("clock") {
        if let Some(loc) = system_time_locale() {
            clock.insert("locale", Value::Str(loc));
        } else {
            clock.remove("locale");
        }
        clock.insert(
            "format",
            Value::Str(
                if vertical {
                    "{:%H\n%M}"
                } else if short {
                    "{:%H:%M}"
                } else {
                    "{:L%a, %e %b  %H:%M}"
                }
                .to_owned(),
            ),
        );
    }
    if let Some(bat) = config.get_mut("battery") {
        bat.insert(
            "format",
            Value::Str(if short { "{icon}" } else { "{icon}  {capacity}%" }.to_owned()),
        );
        bat.insert(
            "format-charging",
            Value::Str(if short { "󰂄" } else { "󰂄  {capacity}%" }.to_owned()),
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
    let _ = write_changed(&path, &updated);
    updated != previous_normalized
}

fn write_gtk_themes(rt: &Path, p: &HashMap<String, String>) {
    let tdir = rt.join("share/themes/Plume");
    let _ = fs::create_dir_all(tdir.join("gtk-3.0"));
    let _ = fs::create_dir_all(tdir.join("gtk-4.0"));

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
  border-radius: 6px;
  box-shadow: none;
}}
entry:focus {{
  border-color: {accent};
}}
button {{
  background-image: none;
  background-color: {hover};
  color: {fg};
  border: 1px solid {border};
  border-radius: 6px;
  box-shadow: none;
}}
button:hover {{
  border-color: {accent};
}}
/* Flat Plume controls for client-decorated GTK3 windows. */
headerbar button.titlebutton, .titlebar button.titlebutton {{
  background-image: none;
  background-color: transparent;
  border: 1px solid transparent;
  border-radius: 5px;
  box-shadow: none;
  color: {fg};
}}
headerbar button.titlebutton:hover, .titlebar button.titlebutton:hover {{
  background-color: {hover};
  border-color: {border};
}}
headerbar button.titlebutton.close:hover, .titlebar button.titlebutton.close:hover {{
  background-color: #e04f3e;
  border-color: #e04f3e;
  color: #ffffff;
}}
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
        gtk3_base = p["gtk3_base"],
        bg = p["bg"],
        fg = p["fg"],
        accent = p["accent"],
        on_accent = p["on_accent"],
        border = p["border"],
        base = p["base"],
        muted = p["muted"],
        family = p["family"],
        hover = p["hover"],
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
@define-color card_bg_color {base};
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
  border-bottom: 1px solid {border};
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
button {{
  background-image: none;
  background-color: {hover};
  color: {fg};
  border: 1px solid {border};
  box-shadow: none;
}}
button:hover {{
  border-color: {accent};
}}
/* GTK4 controls: square corners and a restrained hover state. */
headerbar windowcontrols > button, .titlebar windowcontrols > button {{
  background-image: none;
  background-color: transparent;
  border: 1px solid transparent;
  border-radius: 5px;
  box-shadow: none;
  color: {fg};
}}
headerbar windowcontrols > button:hover, .titlebar windowcontrols > button:hover {{
  background-color: {hover};
  border-color: {border};
}}
headerbar windowcontrols > button.close:hover, .titlebar windowcontrols > button.close:hover {{
  background-color: #e04f3e;
  border-color: #e04f3e;
  color: #ffffff;
}}
entry {{
  background-color: {base};
  color: {fg};
  border: 1px solid {border};
}}
entry:focus-within {{
  border-color: {accent};
}}
"#,
        gtk4_base = p["gtk4_base"],
        bg = p["bg"],
        fg = p["fg"],
        base = p["base"],
        border = p["border"],
        accent = p["accent"],
        on_accent = p["on_accent"],
        family = p["family"],
        hover = p["hover"],
    );
    let _ = write_changed(&tdir.join("gtk-4.0/gtk.css"), &gtk4);
}

fn write_mako(rt: &Path, p: &HashMap<String, String>) -> bool {
    let dir = rt.join("mako");
    let _ = fs::create_dir_all(&dir);
    let cfg = fs::read_to_string(root_dir().join("config/mako/config")).unwrap_or_default();
    let font_val = format!("{} {}", p["family"], p["size"]);
    let fields = [
        ("font=", font_val.as_str()),
        ("background-color=", p["bg"].as_str()),
        ("text-color=", p["fg"].as_str()),
        ("border-color=", p["border"].as_str()),
    ];
    let mut out = String::with_capacity(cfg.len() + 64);
    for line in cfg.split_inclusive('\n') {
        let stripped = line.trim_end_matches('\n');
        if let Some((prefix, val)) = fields.iter().find(|(pre, _)| stripped.starts_with(pre)) {
            out.push_str(prefix);
            out.push_str(val);
            if line.ends_with('\n') {
                out.push('\n');
            }
        } else {
            out.push_str(line);
        }
    }
    write_changed(&dir.join("config"), &out).unwrap_or(false)
}

fn write_logo(rt: &Path, mode: &str, panel: &PanelCfg) -> (PathBuf, bool) {
    let dir = rt.join("waybar");
    let _ = fs::create_dir_all(&dir);
    let direct_src = if panel.logo == "custom" {
        panel.logo_file.clone()
    } else {
        builtin_raster_logo_path(&panel.logo)
    };
    if let Some(src) = direct_src.as_deref()
        && let Some(ext) = safe_logo_extension(src)
        && let Ok(bytes) = fs::read(src)
    {
        let target = dir.join(format!("plume-logo.{ext}"));
        let changed = write_bytes_changed(&target, &bytes).unwrap_or(false);
        return (target, changed);
    }
    let fallback_style = if matches!(panel.logo.as_str(), "custom" | "ouvert") {
        "mono"
    } else {
        panel.logo.as_str()
    };
    let target = dir.join("plume-logo.svg");
    let Some(svg) = render_logo_svg(fallback_style, mode) else {
        return (target, false);
    };
    let changed = write_changed(&target, &svg).unwrap_or(false);
    (target, changed)
}

fn apply_theme(rt: &Path, no_reload: bool, panel_only: bool, update_typography: bool) {
    let (mode, accent) = load_theme();
    let mut panel = load_panel();
    let p = build_palette(&mode, &accent);
    let pixels: i64 = p["pixels"].parse().unwrap_or(14);
    panel.compact = compact_panel(&panel, pixels);

    let (logo_path, logo_changed) = write_logo(rt, &mode, &panel);
    let css_changed = write_waybar_css(rt, &p, &panel);
    let config_changed = write_waybar_config(rt, &panel, &logo_path);
    if !no_reload && (config_changed || css_changed || logo_changed) {
        request(if config_changed { "panel" } else { "theme" }, Vec::new());
    }
    if panel_only {
        return;
    }

    let mut gset = Command::new("gsettings");
    gset.args([
        "set",
        "org.gnome.desktop.interface",
        "color-scheme",
        if mode == "light" {
            "prefer-light"
        } else {
            "prefer-dark"
        },
    ]);
    let _ = run_with_timeout(&mut gset, 3);

    write_gtk_themes(rt, &p);
    let mako_changed = write_mako(rt, &p);
    let _ = configure_wayfire(rt, Some(&p), update_typography);

    if no_reload {
        return;
    }
    let control = rt.join("control");
    if mako_changed
        && fs::metadata(&control).is_ok_and(|m| m.file_type().is_socket())
    {
        let mut mako = Command::new("makoctl");
        mako.arg("reload");
        let _ = run_with_timeout(&mut mako, 3);
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let no_reload = args.iter().any(|a| a == "--no-reload");
    let input_only = args.iter().any(|a| a == "--input");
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
    let lock_file = OpenOptions::new().create(true).append(true).open(&lock_path);
    if let Ok(ref f) = lock_file {
        let _ = flock(f, FlockOperation::LockExclusive);
    }
    if input_only {
        let _ = configure_wayfire(&rt, None, true);
    } else {
        apply_theme(&rt, no_reload, panel_only, typography);
    }
    ExitCode::SUCCESS
}
