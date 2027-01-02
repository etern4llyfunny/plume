//! Core GTK4/GLib UI helpers and preference storage (pure Rust replacement for `plume-ui.c`).

use crate::{PanelEdge, desktop};
use gtk::{
    gdk, gdk_pixbuf, gio,
    glib::{self, translate::*},
    pango,
    prelude::*,
};
use std::{
    ffi::{CStr, OsStr, c_int},
    fs,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    ptr,
};

unsafe extern "C" {
    fn pango_cairo_font_map_get_default() -> *mut pango::ffi::PangoFontMap;
    fn setsid() -> c_int;
    fn kill(pid: c_int, sig: c_int) -> c_int;
    fn gtk_list_box_set_tab_behavior(list: *mut gtk::ffi::GtkListBox, behavior: c_int);
}

const SIGTERM: c_int = 15;
const GTK_LIST_TAB_ITEM: c_int = 1;

#[derive(Clone, Debug)]
pub struct Theme {
    pub style: String,
    pub mode: String,
    pub tint: String,
    pub light: bool,
    pub accent: String,
    pub dynamic_wallpaper: bool,
}

pub fn atomic_write_0600(path: &Path, bytes: &[u8]) -> Result<(), glib::Error> {
    let c_path = path.to_glib_none();
    let mut err = ptr::null_mut();
    // SAFETY: g_file_set_contents_full writes atomically and applies mode 0600.
    let ok = unsafe {
        glib::ffi::g_file_set_contents_full(
            c_path.0,
            bytes.as_ptr(),
            bytes.len() as isize,
            glib::ffi::G_FILE_SET_CONTENTS_CONSISTENT,
            0o600,
            &mut err,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(unsafe { from_glib_full(err) })
    }
}

fn file_error_from_io(e: std::io::Error) -> glib::Error {
    let errno = e.raw_os_error().unwrap_or(0);
    let code: glib::FileError = unsafe { from_glib(glib::ffi::g_file_error_from_errno(errno)) };
    glib::Error::new(code, &e.to_string())
}

pub fn ensure_dir_0700(dir: &Path) -> Result<(), glib::Error> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder.create(dir).map_err(file_error_from_io)
}

pub fn pref_str(file: &str, key: &str, fallback: &str) -> String {
    let path = glib::user_config_dir().join("plume").join(file);
    let Ok(body) = fs::read_to_string(path) else {
        return fallback.to_owned();
    };
    let mut value = fallback.to_owned();
    for line in body.split('\n') {
        if let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            value = v.trim().to_owned();
        }
    }
    value
}

pub fn set_pref_str(file: &str, key: &str, value: &str) -> Result<(), glib::Error> {
    if file.is_empty()
        || file == "."
        || file == ".."
        || file.contains(['/', '\\', '\0', '\n', '\r'])
        || key.is_empty()
        || key.contains(['\0', '\n', '\r', '='])
        || value.contains(['\0', '\n', '\r'])
    {
        return Err(glib::Error::new(
            gio::IOErrorEnum::InvalidArgument,
            "Недопустимые символы в параметре настройки",
        ));
    }
    let dir = glib::user_config_dir().join("plume");
    ensure_dir_0700(&dir)?;
    let path = dir.join(file);
    let lock_path = dir.join(format!(".{file}.lock"));
    let _lock_file = crate::runtime::open_lock_file(&lock_path).map_err(file_error_from_io)?;
    let old = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(file_error_from_io(e)),
    };
    let mut body = String::new();
    let lines: Vec<&str> = old.split('\n').collect();
    for (i, line) in lines.iter().enumerate() {
        if let Some((name, _)) = line.split_once('=')
            && name.trim() == key
        {
            continue;
        }
        if !line.is_empty() || i + 1 < lines.len() {
            body.push_str(line);
            body.push('\n');
        }
    }
    body.push_str(key);
    body.push('=');
    body.push_str(value);
    body.push('\n');
    atomic_write_0600(&path, body.as_bytes())
}

pub fn valid_color(hex: &str) -> bool {
    let bytes = hex.as_bytes();
    bytes.len() == 7
        && bytes[0] == b'#'
        && bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
}

pub fn theme() -> Theme {
    let style = crate::style::normalize_style(Some(pref_str("theme.ini", "style", "plume").as_str())).to_owned();
    let spec = crate::style::style_spec(&style);
    let raw_mode = pref_str("theme.ini", "mode", "dark");
    let raw_tint = pref_str("theme.ini", "tint", "#6d28d9");
    let tint = if valid_color(&raw_tint) {
        raw_tint.to_ascii_lowercase()
    } else {
        "#6d28d9".to_owned()
    };
    let mode = match raw_mode.as_str() {
        "light" => "light",
        "purple" => "purple",
        "custom" => "custom",
        _ => "dark",
    }
    .to_owned();
    let light = mode == "light" || (mode == "custom" && crate::palette::is_light_tint(&tint));
    let dynamic_wallpaper = pref_str("theme.ini", "dynamic_wallpaper", "true") != "false";
    let accent = pref_str("theme.ini", "accent", "");
    let fallback_accent = if light {
        spec.accent_light
    } else {
        spec.accent_dark
    };
    Theme {
        style,
        light,
        mode,
        tint,
        accent: if valid_color(&accent) {
            accent
        } else {
            fallback_accent.to_owned()
        },
        dynamic_wallpaper,
    }
}

pub fn wallpaper_seed_for(t: &Theme) -> Option<String> {
    let spec = crate::style::style_spec(&t.style);
    if !spec.dynamic_from_wallpaper || !t.dynamic_wallpaper || t.mode == "custom" {
        return None;
    }
    let pref = glib::user_config_dir().join("plume/wallpaper");
    let mut chosen = fs::read_to_string(&pref)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && Path::new(s).is_file())
        .map(PathBuf::from)
        .unwrap_or_else(|| default_wallpaper_for_mode(&t.mode, &t.accent));
    let is_anim = crate::wallpaper::classify_by_extension(&chosen)
        .is_some_and(crate::wallpaper::WallpaperKind::is_animated);
    let is_webp = crate::wallpaper::extension_lower(&chosen).as_deref() == Some("webp");
    if is_anim || is_webp {
        let wcfg = crate::wallpaper::WallpaperConfig::load();
        if let Some(poster) = crate::wallpaper::cached_poster_for_source(&chosen, &wcfg) {
            chosen = poster;
        }
    }
    let mtime = fs::metadata(&chosen)
        .ok()
        .and_then(|m| m.modified().ok());
    use std::cell::RefCell;
    type SeedCacheEntry = (PathBuf, Option<std::time::SystemTime>, Option<String>);
    thread_local! {
        static SEED_CACHE: RefCell<Option<SeedCacheEntry>> = const { RefCell::new(None) };
    }
    SEED_CACHE.with(|cell| {
        if let Some((ref path, cached_mtime, ref seed)) = *cell.borrow()
            && path == &chosen
            && cached_mtime == mtime
        {
            return seed.clone();
        }
        let seed = crate::palette::extract_seed_from_file(&chosen);
        cell.replace(Some((chosen, mtime, seed.clone())));
        seed
    })
}

pub fn effective_ui_font(style_id: &str) -> String {
    let family = pref_str("typography.ini", "family", "");
    let fonts = ui_fonts();
    if !family.is_empty() && fonts.iter().any(|f| f == &family) {
        return family;
    }
    let spec = crate::style::style_spec(style_id);
    let map = default_font_map();
    for &cand in spec.ui_fonts {
        if map.family(cand).is_some() {
            return cand.to_owned();
        }
    }
    fonts.into_iter().next().unwrap_or_else(|| "Sans".to_owned())
}

pub fn root_dir() -> PathBuf {
    if let Ok(root) = std::env::var("PLUME_ROOT")
        && !root.is_empty()
    {
        return PathBuf::from(root);
    }
    if let Ok(exe) = fs::read_link("/proc/self/exe")
        && let Some(dir) = exe.parent()
    {
        if dir.join("config/gtk/shell.css").is_file() {
            return dir.to_path_buf();
        }
        let installed = dir.join("../share/plume");
        if let Ok(canon) = fs::canonicalize(&installed)
            && canon.is_dir()
        {
            return canon;
        }
    }
    PathBuf::from("/usr/share/plume")
}

pub fn default_font_map() -> pango::FontMap {
    // SAFETY: returns a singleton PangoFontMap owned by PangoCairo.
    unsafe { from_glib_none(pango_cairo_font_map_get_default()) }
}

pub fn ui_fonts() -> Vec<String> {
    let path = root_dir().join("config/gtk/fonts.list");
    let names = fs::read_to_string(path).unwrap_or_else(|_| "Adwaita Sans".to_owned());
    let map = default_font_map();
    let mut fonts = Vec::new();
    for line in names.split('\n') {
        let name = line.trim();
        if !name.is_empty() && map.family(name).is_some() {
            fonts.push(name.to_owned());
        }
    }
    fonts
}

pub fn ui_font() -> String {
    let family = pref_str("typography.ini", "family", "");
    let fonts = ui_fonts();
    if !family.is_empty() && fonts.iter().any(|f| f == &family) {
        return family;
    }
    fonts.into_iter().next().unwrap_or_else(|| "Sans".to_owned())
}

const EMERALD_ACCENT: &str = "#22b573";

pub fn default_wallpaper_for_mode(mode: &str, accent: &str) -> PathBuf {
    let style_id = crate::style::normalize_style(Some(pref_str("theme.ini", "style", "plume").as_str()));
    let spec = crate::style::style_spec(style_id);
    let assets = root_dir().join("assets");
    let is_light = mode == "light"
        || (mode == "custom"
            && crate::palette::is_light_tint(&pref_str("theme.ini", "tint", "#6d28d9")));
    if style_id != "plume" {
        let cand = assets.join(if is_light { spec.wallpaper_light } else { spec.wallpaper_dark });
        if cand.is_file() {
            return cand;
        }
    }
    if is_light {
        return assets.join("flight-light.png");
    }
    if mode == "purple" {
        let purple = assets.join("flight-purple.png");
        if purple.is_file() {
            return purple;
        }
    }
    if accent.eq_ignore_ascii_case(EMERALD_ACCENT) {
        let emerald = assets.join("flight-emerald.png");
        if emerald.is_file() {
            return emerald;
        }
    }
    assets.join("flight-dark.png")
}

pub fn default_wallpaper_for(light: bool, accent: &str) -> PathBuf {
    default_wallpaper_for_mode(if light { "light" } else { "dark" }, accent)
}

pub fn default_wallpaper(light: bool) -> PathBuf {
    let t = theme();
    if light {
        default_wallpaper_for_mode("light", &t.accent)
    } else {
        default_wallpaper_for_mode(&t.mode, &t.accent)
    }
}

pub fn theme_wallpaper() -> PathBuf {
    let t = theme();
    default_wallpaper_for_mode(&t.mode, &t.accent)
}

pub fn is_builtin_flight_wallpaper(path: &str) -> bool {
    let assets = root_dir().join("assets");
    if [
        "flight-dark.png",
        "flight-light.png",
        "flight-emerald.png",
        "flight-purple.png",
    ]
    .iter()
    .any(|name| assets.join(name) == Path::new(path))
    {
        return true;
    }
    crate::style::STYLES.iter().any(|spec| {
        assets.join(spec.wallpaper_dark) == Path::new(path)
            || assets.join(spec.wallpaper_light) == Path::new(path)
    })
}

/// When switching between dark and light mode, update built-in wallpaper pairs
/// while keeping user-selected custom files untouched.
pub fn sync_wallpaper_for_mode(light: bool) -> Result<(), glib::Error> {
    let pref = glib::user_config_dir().join("plume/wallpaper");
    let chosen = fs::read_to_string(&pref)
        .ok()
        .map(|s| s.trim().to_owned())
        .unwrap_or_default();
    if chosen.is_empty() {
        return Ok(());
    }
    if is_builtin_flight_wallpaper(&chosen) {
        return set_wallpaper("");
    }
    let assets = root_dir().join("assets");
    let classic_dark = assets.join("wallpaper.png");
    let classic_light = assets.join("wallpaper-light.png");
    let chosen_path = Path::new(&chosen);
    if chosen_path == classic_dark || chosen_path == classic_light {
        let target = if light { classic_light } else { classic_dark };
        if target.is_file() {
            return set_wallpaper(&target.to_string_lossy());
        }
        return set_wallpaper("");
    }
    Ok(())
}

pub fn set_wallpaper(path: &str) -> Result<(), glib::Error> {
    if !path.is_empty() {
        let p = Path::new(path);
        if !p.is_absolute() || path.contains(['\n', '\r', '\0']) || !p.is_file() {
            return Err(glib::Error::new(
                gio::IOErrorEnum::InvalidData,
                "Не удалось прочитать файл для обоев",
            ));
        }
        let (valid_media, animated) = match crate::wallpaper::classify_by_extension(p) {
            Some(crate::wallpaper::WallpaperKind::Video)
            | Some(crate::wallpaper::WallpaperKind::AnimatedImage) => (true, true),
            Some(crate::wallpaper::WallpaperKind::StaticImage) => {
                let is_anim_webp =
                    crate::wallpaper::extension_lower(p).as_deref() == Some("webp")
                        && crate::wallpaper::probe_media(p)
                            .is_some_and(|info| info.nb_frames > 1 || info.duration_secs > 0.1);
                (true, is_anim_webp)
            }
            None => {
                if let Some(info) = crate::wallpaper::probe_media(p)
                    && info.width > 0
                    && info.height > 0
                {
                    (true, info.duration_secs > 0.5 || info.nb_frames > 1)
                } else {
                    (gdk_pixbuf::Pixbuf::file_info(p).is_some(), false)
                }
            }
        };
        if !valid_media {
            return Err(glib::Error::new(
                gio::IOErrorEnum::InvalidData,
                "Не удалось прочитать файл для обоев",
            ));
        }
        if animated {
            let src = p.to_path_buf();
            let cfg = crate::wallpaper::WallpaperConfig::load();
            std::thread::spawn(move || {
                let _ = crate::wallpaper::extract_poster(&src, &cfg);
            });
        }
    }
    let dir = glib::user_config_dir().join("plume");
    ensure_dir_0700(&dir)?;
    atomic_write_0600(&dir.join("wallpaper"), path.as_bytes())?;
    let mut wall_cfg = crate::wallpaper::WallpaperConfig::load();
    if wall_cfg.playlist_enabled && (path.is_empty() || !wall_cfg.playlist.iter().any(|p| p == path)) {
        wall_cfg.playlist_enabled = false;
        let _ = wall_cfg.save();
    }
    Ok(())
}

pub fn load_image(path: &str) -> Result<gdk_pixbuf::Pixbuf, glib::Error> {
    let raw = gdk_pixbuf::Pixbuf::from_file(path)?;
    raw.apply_embedded_orientation().ok_or_else(|| {
        glib::Error::new(
            gio::IOErrorEnum::Failed,
            "Не удалось повернуть изображение",
        )
    })
}

pub fn texture_from_pixbuf(pixbuf: &gdk_pixbuf::Pixbuf) -> gdk::Texture {
    let bytes = pixbuf.read_pixel_bytes();
    let format = if pixbuf.has_alpha() {
        gdk::MemoryFormat::R8g8b8a8
    } else {
        gdk::MemoryFormat::R8g8b8
    };
    gdk::MemoryTexture::new(
        pixbuf.width(),
        pixbuf.height(),
        format,
        &bytes,
        pixbuf.rowstride() as usize,
    )
    .upcast()
}

pub fn thumbnail_texture(path: &str, size: i32) -> Option<gdk::Texture> {
    let (_, w, h) = gdk_pixbuf::Pixbuf::file_info(path)?;
    if w <= 0 || h <= 0 || (w as u64).saturating_mul(h as u64) > 100_000_000 {
        return None;
    }
    let raw = gdk_pixbuf::Pixbuf::from_file_at_scale(path, size, size, true).ok()?;
    let oriented = raw.apply_embedded_orientation().unwrap_or(raw);
    Some(texture_from_pixbuf(&oriented))
}

pub fn svg_texture(svg: &str, size: i32) -> Option<gdk::Texture> {
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from(svg.as_bytes()));
    let pixbuf =
        gdk_pixbuf::Pixbuf::from_stream_at_scale(&stream, size, size, true, gio::Cancellable::NONE)
            .ok()?;
    Some(texture_from_pixbuf(&pixbuf))
}

struct DecodedImage {
    width: i32,
    height: i32,
    has_alpha: bool,
    rowstride: usize,
    pixels: Vec<u8>,
}

pub fn load_texture_async<F>(path: &str, callback: F)
where
    F: FnOnce(Result<gdk::Texture, glib::Error>) + 'static,
{
    assert!(gtk::is_initialized_main_thread());
    let path = path.to_owned();
    glib::MainContext::default().spawn_local(async move {
        let decoded = gio::spawn_blocking(move || -> Result<DecodedImage, glib::Error> {
            let image = load_image(&path)?;
            let bytes = image.read_pixel_bytes();
            Ok(DecodedImage {
                width: image.width(),
                height: image.height(),
                has_alpha: image.has_alpha(),
                rowstride: image.rowstride() as usize,
                pixels: bytes.to_vec(),
            })
        })
        .await;
        let outcome = match decoded {
            Ok(Ok(img)) => {
                let format = if img.has_alpha {
                    gdk::MemoryFormat::R8g8b8a8
                } else {
                    gdk::MemoryFormat::R8g8b8
                };
                let bytes = glib::Bytes::from_owned(img.pixels);
                let texture: gdk::Texture = gdk::MemoryTexture::new(
                    img.width,
                    img.height,
                    format,
                    &bytes,
                    img.rowstride,
                )
                .upcast();
                Ok(texture)
            }
            Ok(Err(err)) => Err(err),
            Err(_) => Err(glib::Error::new(
                gio::IOErrorEnum::Failed,
                "Не удалось декодировать изображение",
            )),
        };
        callback(outcome);
    });
}

fn linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(c: gdk::RGBA) -> f64 {
    0.2126 * linear(f64::from(c.red()))
        + 0.7152 * linear(f64::from(c.green()))
        + 0.0722 * linear(f64::from(c.blue()))
}

const DARK_INK: &str = "#070b12";

fn control_color(mut color: gdk::RGBA, light: bool) -> (String, bool) {
    let y = luminance(color);
    let bright = y >= 0.28;
    let low = if light { 0.0 } else { 0.17 };
    let high = if bright {
        if light { 0.27 } else { 1.0 }
    } else {
        0.18
    };
    if y < low || y > high {
        let target = if y < low { low } else { high };
        let end = if y < low { 1.0f32 } else { 0.0f32 };
        let start = color;
        for i in 1..=100 {
            let t = i as f32 / 100.0;
            color = gdk::RGBA::new(
                start.red() + (end - start.red()) * t,
                start.green() + (end - start.green()) * t,
                start.blue() + (end - start.blue()) * t,
                start.alpha(),
            );
            let lum = luminance(color);
            if if end > 0.0 { lum >= target } else { lum <= target } {
                break;
            }
        }
    }
    (color.to_str().to_string(), bright)
}

pub fn panel_edge() -> PanelEdge {
    match pref_str("panel.ini", "position", "top").as_str() {
        "bottom" => PanelEdge::Bottom,
        "left" => PanelEdge::Left,
        "right" => PanelEdge::Right,
        _ => PanelEdge::Top,
    }
}

fn refresh_palette(provider: &gtk::CssProvider) {
    let t = theme();
    let seed = wallpaper_seed_for(&t);
    let p = crate::style::build_style_palette(
        &root_dir(),
        &t.style,
        &t.mode,
        &t.accent,
        &t.tint,
        seed.as_deref(),
    );
    let base = crate::style::extended_css_defines(&p, &t.style);
    let eff_accent = p
        .get("accent")
        .map(String::as_str)
        .unwrap_or(t.accent.as_str());
    let swatch = gdk::RGBA::parse(eff_accent).unwrap_or(gdk::RGBA::BLACK);
    let (fill, bright) = if t.style == "material-you" || t.style == "nothing" {
        (eff_accent.to_owned(), luminance(swatch) >= 0.28)
    } else {
        control_color(swatch, t.light)
    };
    let on_swatch = if luminance(swatch) > 0.179 {
        "black"
    } else {
        "white"
    };
    let on_accent = p
        .get("on_accent")
        .map(String::as_str)
        .filter(|_| t.style == "material-you" || t.style == "nothing")
        .unwrap_or(if bright { DARK_INK } else { "#ffffff" });
    let hover_mix = if bright { "white" } else { "black" };
    let highlight_mix = if bright == t.light { "0.36" } else { "0.24" };
    let selection_mix = if t.light { "0.12" } else { "0.18" };
    let palette = format!(
        "{base}\n\
         @define-color plume_swatch {eff_accent};\n\
         @define-color plume_on_swatch {on_swatch};\n\
         @define-color plume_accent {fill};\n\
         @define-color plume_on_accent {on_accent};\n\
         @define-color plume_accent_hover mix(@plume_accent, {hover_mix}, 0.08);\n\
         @define-color plume_highlight mix(@plume_accent, @plume_fg, {highlight_mix});\n\
         @define-color plume_selection mix(@plume_base, @plume_highlight, {selection_mix});\n\
         @define-color plume_secondary mix(@plume_fg, @plume_muted, 0.55);\n\
         @define-color plume_line alpha(@plume_fg, 0.085);\n\
         @define-color plume_control alpha(@plume_fg, 0.075);\n"
    );
    provider.load_from_string(&palette);
}

fn refresh_style_overlay(provider: &gtk::CssProvider) {
    let t = theme();
    let spec = crate::style::style_spec(&t.style);
    if let Some(css_rel) = spec.css_file {
        let path = root_dir().join("config/gtk").join(css_rel);
        if let Ok(body) = fs::read_to_string(&path) {
            provider.load_from_string(&body);
            return;
        }
    }
    provider.load_from_string("");
}

fn refresh_accessibility(provider: &gtk::CssProvider) {
    let t = theme();
    let family = effective_ui_font(&t.style);
    let large = pref_str("accessibility.ini", "large_text", "false") == "true";
    let css = format!(
        "window, tooltip {{ font-family: \"{family}\", sans-serif; font-size: {}px; }}",
        if large { "17.5" } else { "14" }
    );
    provider.load_from_string(&css);
    let motion = pref_str("accessibility.ini", "reduce_motion", "false") == "true";
    let cursor: i32 = pref_str("accessibility.ini", "cursor_size", "24")
        .parse::<u64>()
        .ok()
        .filter(|&v| (16..=64).contains(&v))
        .map(|v| v as i32)
        .unwrap_or(24);
    let spec = crate::style::style_spec(&t.style);
    let icon_theme = crate::style::effective_icon_theme(spec, t.light);
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(!motion);
        settings.set_gtk_cursor_theme_size(cursor);
        settings.set_gtk_icon_theme_name(Some(&icon_theme));
    }
}

fn refresh_window_shape(provider: &gtk::CssProvider) {
    let shape = pref_str("windows.ini", "shape", "rounded");
    let radius = pref_str("windows.ini", "corner_radius", "12")
        .parse::<i32>()
        .ok()
        .filter(|&v| (0..=48).contains(&v))
        .unwrap_or(12);
    let css = if shape == "rounded" && radius > 0 {
        format!(
            "window.plume-app, window.pf-dialog, window.dialog, \
             window.plume-app.csd, window.pf-dialog.csd, window.dialog.csd \
             {{ border-radius: {radius}px; border: none; outline: none; box-shadow: none; }}\n\
             window.plume-app headerbar, window.pf-dialog headerbar, window.dialog headerbar \
             {{ border-radius: {radius}px {radius}px 0 0; }}\n\
             window.plume-app.maximized, window.plume-app.tiled, window.plume-app.fullscreen, \
             window.plume-app.maximized headerbar, window.plume-app.tiled headerbar, window.plume-app.fullscreen headerbar \
             {{ border-radius: 0; }}"
        )
    } else {
        "window.plume-app, window.pf-dialog, window.dialog, \
         window.plume-app.csd, window.pf-dialog.csd, window.dialog.csd \
         { border-radius: 0; border: none; outline: none; box-shadow: none; }\n\
         window.plume-app headerbar, window.pf-dialog headerbar, window.dialog headerbar \
         { border-radius: 0; }".to_owned()
    };
    provider.load_from_string(&css);
}

pub fn install_style(app: &gtk::Application) {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: private key only set by this function with a bool marker.
    if unsafe { app.data::<bool>("plume-colors") }.is_some() {
        return;
    }
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let colors = gtk::CssProvider::new();
    refresh_palette(&colors);
    gtk::style_context_add_provider_for_display(
        &display,
        &colors,
        gtk::STYLE_PROVIDER_PRIORITY_USER + 2,
    );
    // SAFETY: store marker and keep providers alive for the app's lifetime.
    unsafe { app.set_data("plume-colors", true) };
    let colors_watch = colors.clone();
    let style_css = gtk::CssProvider::new();
    refresh_style_overlay(&style_css);
    gtk::style_context_add_provider_for_display(
        &display,
        &style_css,
        gtk::STYLE_PROVIDER_PRIORITY_USER + 4,
    );
    let style_watch = style_css.clone();

    let type_css = gtk::CssProvider::new();
    refresh_accessibility(&type_css);
    gtk::style_context_add_provider_for_display(
        &display,
        &type_css,
        gtk::STYLE_PROVIDER_PRIORITY_USER + 2,
    );
    let type_theme = type_css.clone();
    desktop::watch(app, "theme.ini", move || {
        refresh_palette(&colors_watch);
        refresh_style_overlay(&style_watch);
        refresh_accessibility(&type_theme);
    });
    let colors_wall = colors.clone();
    desktop::watch(app, "wallpaper", move || {
        let t = theme();
        if crate::style::style_spec(&t.style).dynamic_from_wallpaper && t.dynamic_wallpaper {
            refresh_palette(&colors_wall);
        }
    });
    let type_a = type_css.clone();
    desktop::watch(app, "accessibility.ini", move || {
        refresh_accessibility(&type_a);
    });
    let type_b = type_css.clone();
    desktop::watch(app, "typography.ini", move || {
        refresh_accessibility(&type_b);
    });
    let shape_css = gtk::CssProvider::new();
    refresh_window_shape(&shape_css);
    gtk::style_context_add_provider_for_display(
        &display,
        &shape_css,
        gtk::STYLE_PROVIDER_PRIORITY_USER + 5,
    );
    let shape_watch = shape_css.clone();
    desktop::watch(app, "windows.ini", move || {
        refresh_window_shape(&shape_watch);
    });
    unsafe { app.set_data("plume-providers", (colors, style_css, type_css, shape_css)) };
    stylesheet_str("shell.css");
}

pub fn stylesheet_str(name: &str) {
    assert!(gtk::is_initialized_main_thread());
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\', '\0'])
        || name.contains("..")
    {
        return;
    }
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let marker = format!("plume-stylesheet:{name}");
    // SAFETY: private marker key on GdkDisplay preventing duplicate stylesheet registration.
    if unsafe { display.data::<bool>(&marker) }.is_some() {
        return;
    }
    let path = root_dir().join("config/gtk").join(name);
    let css = gtk::CssProvider::new();
    css.load_from_path(path);
    gtk::style_context_add_provider_for_display(
        &display,
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_USER + 3,
    );
    unsafe { display.set_data(&marker, true) };
}

pub fn app_window(app: &gtk::Application) -> gtk::ApplicationWindow {
    install_style(app);
    // SAFETY: private marker key for app stylesheet installation.
    if unsafe { app.data::<bool>("plume-app-styles") }.is_none() {
        stylesheet_str("applications.css");
        unsafe { app.set_data("plume-app-styles", true) };
    }
    let win = gtk::ApplicationWindow::new(app);
    win.add_css_class("plume-app");
    win
}

fn apply_header_controls_style(header: &gtk::HeaderBar, style_id: &str) {
    let spec = crate::style::style_spec(style_id);
    header.set_decoration_layout(Some(crate::style::gtk_button_layout(spec)));
    let is_traffic = spec.button_style == "traffic";
    let is_fluent = spec.button_style == "fluent";
    fn visit(widget: &gtk::Widget, is_traffic: bool, is_fluent: bool) {
        if let Some(wc) = widget.downcast_ref::<gtk::WindowControls>() {
            wc.set_valign(if is_traffic {
                gtk::Align::Center
            } else if is_fluent {
                gtk::Align::Fill
            } else {
                gtk::Align::Center
            });
            let mut btn_opt = wc.first_child();
            while let Some(b) = btn_opt {
                if is_traffic {
                    b.set_valign(gtk::Align::Center);
                    b.set_halign(gtk::Align::Center);
                    b.set_size_request(12, 12);
                    if let Some(img) = b.first_child().and_downcast::<gtk::Image>() {
                        img.set_pixel_size(8);
                    }
                } else if is_fluent {
                    b.set_valign(gtk::Align::Fill);
                    b.set_size_request(44, -1);
                    if let Some(img) = b.first_child().and_downcast::<gtk::Image>() {
                        img.set_pixel_size(12);
                    }
                } else {
                    b.set_valign(gtk::Align::Center);
                    b.set_size_request(-1, -1);
                    if let Some(img) = b.first_child().and_downcast::<gtk::Image>() {
                        img.set_pixel_size(-1);
                    }
                }
                btn_opt = b.next_sibling();
            }
            return;
        }
        let mut child = widget.first_child();
        while let Some(c) = child {
            visit(&c, is_traffic, is_fluent);
            child = c.next_sibling();
        }
    }
    visit(header.upcast_ref::<gtk::Widget>(), is_traffic, is_fluent);
}

pub fn header_bar() -> gtk::HeaderBar {
    assert!(gtk::is_initialized_main_thread());
    let header = gtk::HeaderBar::new();
    let apply_layout = |hb: &gtk::HeaderBar| {
        let t = theme();
        apply_header_controls_style(hb, &t.style);
    };
    apply_layout(&header);
    header.connect_map(move |hb| {
        let t = theme();
        apply_header_controls_style(hb, &t.style);
    });
    let weak = header.downgrade();
    desktop::watch(&header, "theme.ini", move || {
        if let Some(hb) = weak.upgrade() {
            apply_layout(&hb);
        }
    });
    header
}

pub fn dialog_window(
    parent: &impl IsA<gtk::Widget>,
    title: &str,
    width: i32,
    height: i32,
) -> gtk::Window {
    assert!(gtk::is_initialized_main_thread());
    let window = gtk::Window::new();
    window.add_css_class("plume-app");
    if let Some(parent_win) = parent.as_ref().downcast_ref::<gtk::Window>() {
        window.set_transient_for(Some(parent_win));
    } else if let Some(root) = parent.as_ref().root().and_downcast::<gtk::Window>() {
        window.set_transient_for(Some(&root));
    }
    window.set_destroy_with_parent(true);
    window.set_modal(true);
    window.set_title(Some(title));
    window.set_default_size(width, height);
    let header = gtk::HeaderBar::new();
    header.set_decoration_layout(Some(":close"));
    window.set_titlebar(Some(&header));
    window
}

pub fn icon_button(icon: &str, label: &str) -> gtk::Button {
    assert!(gtk::is_initialized_main_thread());
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("plume-icon");
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

pub fn action_with_hint(icon: &str, title: &str, hint: Option<&str>) -> gtk::Button {
    assert!(gtk::is_initialized_main_thread());
    let button = gtk::Button::new();
    let bx = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    button.add_css_class("plume-action");
    bx.append(&gtk::Image::from_icon_name(icon));
    let label = crate::label(title, "");
    label.set_hexpand(true);
    bx.append(&label);
    if let Some(hint) = hint {
        bx.append(&crate::label(hint, "plume-muted"));
    }
    button.set_child(Some(&bx));
    button
}

pub fn start(program: &str, arg: Option<&str>) -> bool {
    let mut argv: Vec<&OsStr> = vec![OsStr::new(program)];
    if let Some(arg) = arg {
        argv.push(OsStr::new(arg));
    }
    match gio::Subprocess::newv(&argv, gio::SubprocessFlags::NONE) {
        Ok(_) => true,
        Err(err) => {
            glib::g_warning!("plume", "Не удалось запустить {program}: {err}");
            false
        }
    }
}

pub fn spawn_group(argv: &[&str]) -> Result<gio::Subprocess, glib::Error> {
    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE,
    );
    // SAFETY: setsid() is async-signal-safe between fork and exec.
    unsafe {
        launcher.set_child_setup(|| {
            setsid();
        });
    }
    let os_args: Vec<&OsStr> = argv.iter().map(OsStr::new).collect();
    launcher.spawn(&os_args)
}

pub fn kill_group(process: &gio::Subprocess) {
    if let Some(identifier) = process.identifier()
        && let Ok(pid) = identifier.as_str().parse::<c_int>()
        && pid > 1
    {
        // SAFETY: sends SIGTERM to the child's process group created via setsid().
        if unsafe { kill(-pid, SIGTERM) } != 0 {
            process.send_signal(SIGTERM);
        }
    }
}

pub fn cmdline_printerr(cmdline: &gio::ApplicationCommandLine, message: &CStr) {
    // SAFETY: passes "%s" format string so message cannot be interpreted as a format string.
    unsafe {
        gio::ffi::g_application_command_line_printerr(
            cmdline.to_glib_none().0,
            c"%s".as_ptr(),
            message.as_ptr(),
        );
    }
}

pub fn list_box_tab_item(list: &gtk::ListBox) {
    assert!(gtk::is_initialized_main_thread());
    if gtk::major_version() > 4 || (gtk::major_version() == 4 && gtk::minor_version() >= 18) {
        // SAFETY: GTK >= 4.18 provides gtk_list_box_set_tab_behavior.
        unsafe { gtk_list_box_set_tab_behavior(list.to_glib_none().0, GTK_LIST_TAB_ITEM) };
    }
}

pub fn device_row(
    icon: &str,
    name: &str,
    detail: Option<&str>,
    action: Option<&impl IsA<gtk::Widget>>,
) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("device-row");
    row.append(&gtk::Image::from_icon_name(icon));

    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    let title = crate::label(name, "plume-title");
    title.set_ellipsize(pango::EllipsizeMode::End);
    title.set_max_width_chars(42);
    title.set_tooltip_text(Some(name));
    text.append(&title);

    if let Some(detail) = detail
        && !detail.is_empty()
    {
        let hint = crate::label(detail, "plume-muted");
        hint.set_max_width_chars(45);
        hint.set_ellipsize(pango::EllipsizeMode::End);
        hint.set_tooltip_text(Some(detail));
        text.append(&hint);
    }
    row.append(&text);

    if let Some(action) = action {
        let widget = action.as_ref();
        if widget.is::<gtk::Button>() {
            widget.add_css_class("ps-btn");
        }
        widget.set_valign(gtk::Align::Center);
        row.append(widget);
    }
    row
}

#[cfg(test)]
mod palette_tests {
    use super::*;

    #[test]
    fn button_text_keeps_contrast_after_css_rounding() {
        let ink = luminance(gdk::RGBA::parse(DARK_INK).unwrap());
        let mut worst = (f64::INFINITY, String::new());
        for light in [false, true] {
            for r in (0..=255).step_by(5) {
                for g in (0..=255).step_by(5) {
                    for b in (0..=255).step_by(5) {
                        let swatch = gdk::RGBA::new(
                            r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0,
                        );
                        let (css, bright) = control_color(swatch, light);
                        let fill = luminance(gdk::RGBA::parse(&css).unwrap());
                        let ratio = if bright {
                            (fill + 0.05) / (ink + 0.05)
                        } else {
                            1.05 / (fill + 0.05)
                        };
                        if ratio < worst.0 {
                            worst = (ratio, format!("{swatch} → {css}, light={light}"));
                        }
                    }
                }
            }
        }
        assert!(worst.0 >= 4.5, "contrast {:.3} for {}", worst.0, worst.1);
    }
}
