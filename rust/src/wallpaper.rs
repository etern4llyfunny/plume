//! Shared live wallpaper model, format detection, FFmpeg filter builder, and INI persistence.

use crate::{json::Value, runtime::{config_dir, write_changed}};
use gtk::glib;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

pub const STATIC_IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "bmp", "tiff", "tif", "jxl", "avif", "heic", "heif", "ico",
    "svg", "tga", "ppm", "pgm", "pbm", "pnm", "qoi", "exr", "hdr",
];

pub const ANIMATED_IMAGE_EXTS: &[&str] = &["gif", "apng"];

pub const VIDEO_EXTS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "mov", "avi", "wmv", "flv", "ogv", "ogg", "ts", "mts", "m2ts",
    "mpeg", "mpg", "vob", "3gp", "3g2", "mxf", "asf", "rm", "rmvb", "f4v", "divx", "nut", "y4m",
];

pub const HWACCEL_MODES: &[&str] = &["auto", "none", "vaapi", "cuda", "vulkan", "qsv", "vdpau"];
pub const HWACCEL_LABELS: &[&str] = &[
    "Авто (рекомендуется)",
    "Выключено (ЦП)",
    "VA-API (Intel / AMD)",
    "CUDA (NVIDIA)",
    "Vulkan",
    "Intel QuickSync",
    "VDPAU",
];

pub const FIT_MODES: &[&str] = &["cover", "contain", "fill", "none"];
pub const FIT_LABELS: &[&str] = &[
    "Заполнение (с обрезкой)",
    "Вписать целиком",
    "Растянуть",
    "Исходный размер",
];

pub const LOOP_MODES: &[&str] = &["loop", "once"];
pub const LOOP_LABELS: &[&str] = &["Бесшовный повтор", "Один раз (стоп-кадр)"];

pub const ROTATION_VALUES: &[i64] = &[0, 90, 180, 270];
pub const ROTATION_LABELS: &[&str] = &["0°", "90°", "180°", "270°"];

pub const MAX_RES_VALUES: &[i64] = &[720, 1080, 1440, 2160, 0];
pub const MAX_RES_LABELS: &[&str] = &["720p (HD)", "1080p (Full HD)", "1440p (2K)", "2160p (4K)", "Оригинал"];

pub const FPS_VALUES: &[i64] = &[0, 10, 15, 24, 30, 60, 120];
pub const FPS_LABELS: &[&str] = &["Исходный", "10 к/с", "15 к/с", "24 к/с", "30 к/с", "60 к/с", "120 к/с"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WallpaperKind {
    StaticImage,
    AnimatedImage,
    Video,
}

impl WallpaperKind {
    pub fn is_animated(self) -> bool {
        !matches!(self, Self::StaticImage)
    }

    pub fn label_ru(self) -> &'static str {
        match self {
            Self::StaticImage => "Изображение",
            Self::AnimatedImage => "Анимация",
            Self::Video => "Видео",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MediaInfo {
    pub width: u32,
    pub height: u32,
    pub duration_secs: f64,
    pub fps: f64,
    pub has_audio: bool,
    pub nb_frames: u64,
    pub codec: String,
}

impl MediaInfo {
    pub fn summary(&self, path: &Path, kind: WallpaperKind) -> String {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_uppercase)
            .unwrap_or_default();
        let mut parts = vec![kind.label_ru().to_owned()];
        if !ext.is_empty() {
            parts.push(ext);
        }
        if self.width > 0 && self.height > 0 {
            parts.push(format!("{}×{}", self.width, self.height));
        }
        if kind.is_animated() && self.fps > 0.1 {
            parts.push(format!("{:.0} к/с", self.fps.round()));
        }
        if kind == WallpaperKind::Video && self.duration_secs > 0.5 {
            let total = self.duration_secs.round() as u64;
            parts.push(format!("{}:{:02}", total / 60, total % 60));
        }
        parts.join(" · ")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WallpaperConfig {
    // Playback
    pub enabled: bool,
    pub paused: bool,
    pub speed: f64,
    pub loop_mode: String,
    pub fps_limit: i64,
    pub hwaccel: String,
    pub max_resolution: i64,
    pub start_offset_secs: f64,
    pub end_offset_secs: f64,
    // Audio
    pub muted: bool,
    pub volume: i64,
    // Smart pause
    pub pause_on_battery: bool,
    pub pause_on_fullscreen: bool,
    pub pause_on_maximized: bool,
    // Framing & transform
    pub fit: String,
    pub scale_pct: i64,
    pub offset_x: i64,
    pub offset_y: i64,
    pub rotation: i64,
    pub flip_h: bool,
    pub flip_v: bool,
    pub bg_color: String,
    // Effects & color grading
    pub brightness: i64,
    pub contrast: i64,
    pub saturation: i64,
    pub gamma: i64,
    pub hue: i64,
    pub blur: i64,
    pub sharpen: i64,
    pub vignette: i64,
    pub dim_opacity: i64,
    pub tint_color: String,
    pub tint_opacity: i64,
    pub grayscale: bool,
    pub sepia: bool,
    pub invert: bool,
    // Playlist
    pub playlist_enabled: bool,
    pub playlist_interval_secs: i64,
    pub playlist_shuffle: bool,
    pub playlist: Vec<String>,
}

impl Default for WallpaperConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            paused: false,
            speed: 1.0,
            loop_mode: "loop".into(),
            fps_limit: 30,
            hwaccel: "auto".into(),
            max_resolution: 1080,
            start_offset_secs: 0.0,
            end_offset_secs: 0.0,
            muted: true,
            volume: 0,
            pause_on_battery: false,
            pause_on_fullscreen: true,
            pause_on_maximized: false,
            fit: "cover".into(),
            scale_pct: 100,
            offset_x: 0,
            offset_y: 0,
            rotation: 0,
            flip_h: false,
            flip_v: false,
            bg_color: "#000000".into(),
            brightness: 0,
            contrast: 0,
            saturation: 0,
            gamma: 100,
            hue: 0,
            blur: 0,
            sharpen: 0,
            vignette: 0,
            dim_opacity: 0,
            tint_color: "#000000".into(),
            tint_opacity: 0,
            grayscale: false,
            sepia: false,
            invert: false,
            playlist_enabled: false,
            playlist_interval_secs: 300,
            playlist_shuffle: false,
            playlist: Vec::new(),
        }
    }
}

pub fn valid_hex(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 7 && b[0] == b'#' && b[1..].iter().all(u8::is_ascii_hexdigit)
}

fn sanitize_hex(raw: Option<&str>, fallback: &str) -> String {
    raw.map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| valid_hex(s))
        .unwrap_or_else(|| fallback.to_owned())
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
    raw.and_then(|s| s.trim().parse::<i64>().ok())
        .map(|v| v.clamp(low, high))
        .unwrap_or(fallback)
}

fn sanitize_f64(raw: Option<&str>, fallback: f64, low: f64, high: f64) -> f64 {
    raw.and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(low, high))
        .unwrap_or(fallback)
}

fn sanitize_bool(raw: Option<&str>, fallback: bool) -> bool {
    match raw.map(str::trim) {
        Some("true") | Some("1") | Some("yes") => true,
        Some("false") | Some("0") | Some("no") => false,
        _ => fallback,
    }
}

pub fn wallpaper_ini_path() -> PathBuf {
    config_dir().join("wallpaper.ini")
}

pub fn poster_path() -> PathBuf {
    glib::user_cache_dir()
        .join("plume")
        .join("wallpaper-poster.png")
}

pub fn poster_key_path() -> PathBuf {
    glib::user_cache_dir()
        .join("plume")
        .join("wallpaper-poster.key")
}

fn poster_cache_key(src: &Path, cfg: &WallpaperConfig) -> String {
    let (size, mtime) = fs::metadata(src)
        .ok()
        .map(|m| {
            let secs = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            (m.len(), secs)
        })
        .unwrap_or((0, 0));
    format!(
        "{}|{size}|{mtime}|{:.2}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        src.display(),
        cfg.start_offset_secs,
        cfg.rotation,
        cfg.flip_h as u8,
        cfg.flip_v as u8,
        cfg.brightness,
        cfg.contrast,
        cfg.saturation,
        cfg.gamma,
        cfg.hue,
        cfg.grayscale as u8,
        cfg.sepia as u8,
        cfg.invert as u8,
        cfg.blur,
        cfg.sharpen,
        cfg.vignette,
    )
}

fn ffmpeg_input_arg(src: &Path) -> std::ffi::OsString {
    use std::os::unix::ffi::OsStrExt;
    let bytes = src.as_os_str().as_bytes();
    if bytes.contains(&b':') || bytes.starts_with(b"-") {
        let mut prefixed = std::ffi::OsString::from("file:");
        prefixed.push(src.as_os_str());
        prefixed
    } else {
        src.as_os_str().to_os_string()
    }
}

fn poster_lock_path() -> PathBuf {
    glib::user_cache_dir()
        .join("plume")
        .join(".wallpaper-poster.lock")
}

/// Return an already-cached poster frame matching `(src, cfg)` without invoking `ffmpeg`/`ffprobe`.
pub fn cached_poster_for_source(src: &Path, cfg: &WallpaperConfig) -> Option<PathBuf> {
    let _lock = crate::runtime::open_lock_file(&poster_lock_path()).ok()?;
    let dest = poster_path();
    let expected = poster_cache_key(src, cfg);
    if dest.is_file()
        && fs::read_to_string(poster_key_path()).ok().as_deref() == Some(expected.as_str())
    {
        Some(dest)
    } else {
        None
    }
}

pub fn poster_for_source(src: &Path, cfg: &WallpaperConfig) -> Option<PathBuf> {
    if let Some(cached) = cached_poster_for_source(src, cfg) {
        return Some(cached);
    }
    extract_poster(src, cfg)
}

pub fn current_wallpaper_state_path() -> Option<PathBuf> {
    std::env::var_os("PLUME_RUNTIME")
        .filter(|s| !s.is_empty())
        .map(|rt| PathBuf::from(rt).join("current-wallpaper"))
}

pub fn extension_lower(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
}

pub fn classify_by_extension(path: &Path) -> Option<WallpaperKind> {
    let ext = extension_lower(path)?;
    if VIDEO_EXTS.contains(&ext.as_str()) {
        Some(WallpaperKind::Video)
    } else if ANIMATED_IMAGE_EXTS.contains(&ext.as_str()) {
        Some(WallpaperKind::AnimatedImage)
    } else if STATIC_IMAGE_EXTS.contains(&ext.as_str()) {
        Some(WallpaperKind::StaticImage)
    } else {
        None
    }
}

pub fn classify_wallpaper(path: &Path) -> WallpaperKind {
    match classify_by_extension(path) {
        Some(WallpaperKind::Video) => WallpaperKind::Video,
        Some(WallpaperKind::AnimatedImage) => WallpaperKind::AnimatedImage,
        Some(WallpaperKind::StaticImage) => {
            if extension_lower(path).as_deref() == Some("webp")
                && let Some(info) = probe_media(path)
                && (info.nb_frames > 1 || info.duration_secs > 0.1)
            {
                return WallpaperKind::AnimatedImage;
            }
            WallpaperKind::StaticImage
        }
        None => {
            if let Some(info) = probe_media(path) {
                if info.duration_secs > 0.5 || info.nb_frames > 1 {
                    WallpaperKind::Video
                } else {
                    WallpaperKind::StaticImage
                }
            } else {
                WallpaperKind::StaticImage
            }
        }
    }
}

pub fn is_supported_wallpaper(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    if classify_by_extension(path).is_some() {
        return true;
    }
    probe_media(path).is_some_and(|m| m.width > 0 && m.height > 0)
}

pub fn all_supported_globs() -> Vec<String> {
    let mut out = Vec::new();
    for ext in STATIC_IMAGE_EXTS
        .iter()
        .chain(ANIMATED_IMAGE_EXTS.iter())
        .chain(VIDEO_EXTS.iter())
    {
        out.push(format!("*.{ext}"));
        out.push(format!("*.{}", ext.to_ascii_uppercase()));
    }
    out
}

pub fn parse_wallpaper_ini(text: &str) -> WallpaperConfig {
    let mut map = HashMap::new();
    let mut playlist: Vec<String> = Vec::new();
    let mut section = "";
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = sec.trim();
            continue;
        }
        let Some((k, v)) = raw.split_once('=') else {
            continue;
        };
        let key = k.trim();
        if section == "Playlist" {
            if key.starts_with("item") && !v.is_empty() && !v.contains(['\0', '\n', '\r']) {
                playlist.push(v.to_owned());
            }
        } else if section == "Wallpaper" || section.is_empty() {
            map.insert(key.to_owned(), v.trim().to_owned());
        }
    }
    let get = |k: &str| map.get(k).map(String::as_str);
    let rot_raw = sanitize_int(get("rotation"), 0, 0, 270);
    let rotation = if ROTATION_VALUES.contains(&rot_raw) {
        rot_raw
    } else {
        0
    };
    let max_res_raw = sanitize_int(get("max_resolution"), 1080, 0, 4320);
    let max_resolution = if MAX_RES_VALUES.contains(&max_res_raw) {
        max_res_raw
    } else {
        1080
    };
    let start_offset_secs = sanitize_f64(get("start_offset_secs"), 0.0, 0.0, 86_400.0);
    let mut end_offset_secs = sanitize_f64(get("end_offset_secs"), 0.0, 0.0, 86_400.0);
    if end_offset_secs > 0.0 && end_offset_secs <= start_offset_secs {
        end_offset_secs = 0.0;
    }

    WallpaperConfig {
        enabled: sanitize_bool(get("enabled"), true),
        paused: sanitize_bool(get("paused"), false),
        speed: sanitize_f64(get("speed"), 1.0, 0.1, 4.0),
        loop_mode: sanitize_choice(get("loop_mode"), LOOP_MODES, "loop"),
        fps_limit: sanitize_int(get("fps_limit"), 30, 0, 120),
        hwaccel: sanitize_choice(get("hwaccel"), HWACCEL_MODES, "auto"),
        max_resolution,
        start_offset_secs,
        end_offset_secs,
        muted: sanitize_bool(get("muted"), true),
        volume: sanitize_int(get("volume"), 0, 0, 100),
        pause_on_battery: sanitize_bool(get("pause_on_battery"), false),
        pause_on_fullscreen: sanitize_bool(get("pause_on_fullscreen"), true),
        pause_on_maximized: sanitize_bool(get("pause_on_maximized"), false),
        fit: sanitize_choice(get("fit"), FIT_MODES, "cover"),
        scale_pct: sanitize_int(get("scale_pct"), 100, 50, 200),
        offset_x: sanitize_int(get("offset_x"), 0, -50, 50),
        offset_y: sanitize_int(get("offset_y"), 0, -50, 50),
        rotation,
        flip_h: sanitize_bool(get("flip_h"), false),
        flip_v: sanitize_bool(get("flip_v"), false),
        bg_color: sanitize_hex(get("bg_color"), "#000000"),
        brightness: sanitize_int(get("brightness"), 0, -100, 100),
        contrast: sanitize_int(get("contrast"), 0, -100, 100),
        saturation: sanitize_int(get("saturation"), 0, -100, 100),
        gamma: sanitize_int(get("gamma"), 100, 50, 200),
        hue: sanitize_int(get("hue"), 0, -180, 180),
        blur: sanitize_int(get("blur"), 0, 0, 40),
        sharpen: sanitize_int(get("sharpen"), 0, 0, 100),
        vignette: sanitize_int(get("vignette"), 0, 0, 100),
        dim_opacity: sanitize_int(get("dim_opacity"), 0, 0, 90),
        tint_color: sanitize_hex(get("tint_color"), "#000000"),
        tint_opacity: sanitize_int(get("tint_opacity"), 0, 0, 80),
        grayscale: sanitize_bool(get("grayscale"), false),
        sepia: sanitize_bool(get("sepia"), false),
        invert: sanitize_bool(get("invert"), false),
        playlist_enabled: sanitize_bool(get("playlist_enabled"), false),
        playlist_interval_secs: sanitize_int(get("playlist_interval_secs"), 300, 10, 3600),
        playlist_shuffle: sanitize_bool(get("playlist_shuffle"), false),
        playlist,
    }
}

impl WallpaperConfig {
    pub fn load() -> Self {
        fs::read_to_string(wallpaper_ini_path())
            .map(|text| parse_wallpaper_ini(&text))
            .unwrap_or_default()
    }

    pub fn to_ini(&self) -> String {
        let mut out = format!(
            "[Wallpaper]\n\
             enabled={}\npaused={}\nspeed={:.2}\nloop_mode={}\nfps_limit={}\n\
             hwaccel={}\nmax_resolution={}\nstart_offset_secs={:.2}\nend_offset_secs={:.2}\n\
             muted={}\nvolume={}\n\
             pause_on_battery={}\npause_on_fullscreen={}\npause_on_maximized={}\n\
             fit={}\nscale_pct={}\noffset_x={}\noffset_y={}\nrotation={}\n\
             flip_h={}\nflip_v={}\nbg_color={}\n\
             brightness={}\ncontrast={}\nsaturation={}\ngamma={}\nhue={}\n\
             blur={}\nsharpen={}\nvignette={}\ndim_opacity={}\n\
             tint_color={}\ntint_opacity={}\ngrayscale={}\nsepia={}\ninvert={}\n\
             playlist_enabled={}\nplaylist_interval_secs={}\nplaylist_shuffle={}\n",
            self.enabled,
            self.paused,
            self.speed.clamp(0.1, 4.0),
            self.loop_mode,
            self.fps_limit.clamp(0, 120),
            self.hwaccel,
            self.max_resolution,
            self.start_offset_secs.clamp(0.0, 86_400.0),
            self.end_offset_secs.clamp(0.0, 86_400.0),
            self.muted,
            self.volume.clamp(0, 100),
            self.pause_on_battery,
            self.pause_on_fullscreen,
            self.pause_on_maximized,
            self.fit,
            self.scale_pct.clamp(50, 200),
            self.offset_x.clamp(-50, 50),
            self.offset_y.clamp(-50, 50),
            self.rotation,
            self.flip_h,
            self.flip_v,
            self.bg_color,
            self.brightness.clamp(-100, 100),
            self.contrast.clamp(-100, 100),
            self.saturation.clamp(-100, 100),
            self.gamma.clamp(50, 200),
            self.hue.clamp(-180, 180),
            self.blur.clamp(0, 40),
            self.sharpen.clamp(0, 100),
            self.vignette.clamp(0, 100),
            self.dim_opacity.clamp(0, 90),
            self.tint_color,
            self.tint_opacity.clamp(0, 80),
            self.grayscale,
            self.sepia,
            self.invert,
            self.playlist_enabled,
            self.playlist_interval_secs.clamp(10, 3600),
            self.playlist_shuffle,
        );
        if !self.playlist.is_empty() {
            out.push_str("\n[Playlist]\n");
            let mut idx = 0usize;
            for item in &self.playlist {
                if item.is_empty() || item.contains(['\0', '\n', '\r']) {
                    continue;
                }
                out.push_str(&format!("item{idx}={item}\n"));
                idx += 1;
            }
        }
        out
    }

    pub fn save(&self) -> Result<(), String> {
        write_changed(&wallpaper_ini_path(), &self.to_ini())
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn has_ffmpeg_effects(&self) -> bool {
        self.rotation != 0
            || self.flip_h
            || self.flip_v
            || self.brightness != 0
            || self.contrast != 0
            || self.saturation != 0
            || self.gamma != 100
            || self.hue != 0
            || self.blur > 0
            || self.sharpen > 0
            || self.vignette > 0
            || self.grayscale
            || self.sepia
            || self.invert
    }

    pub fn reset_effects(&mut self) {
        self.brightness = 0;
        self.contrast = 0;
        self.saturation = 0;
        self.gamma = 100;
        self.hue = 0;
        self.blur = 0;
        self.sharpen = 0;
        self.vignette = 0;
        self.dim_opacity = 0;
        self.tint_opacity = 0;
        self.grayscale = false;
        self.sepia = false;
        self.invert = false;
    }

    pub fn apply_effect_preset(&mut self, id: &str) {
        self.reset_effects();
        match id {
            "cinema" => {
                self.contrast = 18;
                self.saturation = -12;
                self.vignette = 45;
                self.dim_opacity = 12;
            }
            "blur" => {
                self.blur = 14;
                self.dim_opacity = 18;
                self.saturation = 8;
            }
            "night" => {
                self.brightness = -18;
                self.contrast = 10;
                self.saturation = -15;
                self.dim_opacity = 32;
                self.vignette = 35;
            }
            "neon" => {
                self.contrast = 22;
                self.saturation = 55;
                self.sharpen = 25;
                self.vignette = 25;
            }
            "bw" => {
                self.grayscale = true;
                self.contrast = 20;
                self.vignette = 30;
            }
            "sepia" => {
                self.sepia = true;
                self.contrast = 12;
                self.vignette = 35;
            }
            _ => {}
        }
    }

    /// Compute deterministic output `(width, height)` matching the aspect ratio and rotation.
    pub fn scaled_dimensions(&self, src_w: u32, src_h: u32) -> (u32, u32) {
        let (rw, rh) = if matches!(self.rotation, 90 | 270) {
            (src_h.max(2), src_w.max(2))
        } else {
            (src_w.max(2), src_h.max(2))
        };
        let max_h = if self.max_resolution > 0 {
            self.max_resolution as f64
        } else {
            4320.0
        };
        let max_w = (max_h * 16.0 / 9.0).round();
        let fw = rw as f64;
        let fh = rh as f64;
        let mut factor = (max_w / fw).min(max_h / fh).min(1.0);
        // Keep decoded RGBA frames within the 64 MiB player cap (e.g. 8K with max_resolution=0).
        const MAX_RGBA_PIXELS: f64 = (64 * 1024 * 1024 / 4) as f64;
        if fw * fh * factor * factor > MAX_RGBA_PIXELS {
            factor = (MAX_RGBA_PIXELS / (fw * fh)).sqrt();
        }
        let mut out_w = (((fw * factor).floor() as u32).max(2) / 2) * 2;
        let mut out_h = (((fh * factor).floor() as u32).max(2) / 2) * 2;
        while (out_w as usize).saturating_mul(out_h as usize).saturating_mul(4) > 64 * 1024 * 1024
            && out_w > 2
            && out_h > 2
        {
            out_w = (out_w - 2).max(2);
            out_h = (out_h - 2).max(2);
        }
        (out_w.max(2), out_h.max(2))
    }

    /// Build the FFmpeg `-vf` chain for video, animated image, or filtered static image.
    pub fn build_video_filters(&self, out_w: u32, out_h: u32, animated: bool) -> String {
        let mut filters: Vec<String> = Vec::new();
        if animated && (self.speed - 1.0).abs() > 0.01 {
            filters.push(format!("setpts=PTS/{:.3}", self.speed.clamp(0.1, 4.0)));
        }
        if animated && self.fps_limit > 0 {
            filters.push(format!("fps={}", self.fps_limit.clamp(5, 120)));
        }
        match self.rotation {
            90 => filters.push("transpose=1".into()),
            180 => {
                filters.push("hflip".into());
                filters.push("vflip".into());
            }
            270 => filters.push("transpose=2".into()),
            _ => {}
        }
        if self.flip_h {
            filters.push("hflip".into());
        }
        if self.flip_v {
            filters.push("vflip".into());
        }
        filters.push(format!("scale={out_w}:{out_h}:flags=bilinear"));
        if self.brightness != 0 || self.contrast != 0 || self.saturation != 0 || self.gamma != 100 {
            let b = (self.brightness as f64 / 100.0 * 0.6).clamp(-0.6, 0.6);
            let c = (1.0 + self.contrast as f64 / 100.0).clamp(0.1, 2.5);
            let s = (1.0 + self.saturation as f64 / 100.0).clamp(0.0, 3.0);
            let g = (self.gamma as f64 / 100.0).clamp(0.5, 2.0);
            filters.push(format!("eq=brightness={b:.3}:contrast={c:.3}:saturation={s:.3}:gamma={g:.3}"));
        }
        if self.hue != 0 {
            filters.push(format!("hue=h={}", self.hue.clamp(-180, 180)));
        }
        if self.grayscale {
            filters.push("hue=s=0".into());
        }
        if self.sepia {
            filters.push(
                "colorchannelmixer=.393:.769:.189:0:.349:.686:.168:0:.272:.534:.131:0".into(),
            );
        }
        if self.sharpen > 0 {
            let amt = (self.sharpen as f64 / 100.0 * 2.2).clamp(0.1, 2.5);
            filters.push(format!("unsharp=5:5:{amt:.2}:5:5:0.0"));
        }
        if self.blur > 0 {
            let sigma = (self.blur as f64 * 0.65).clamp(0.4, 26.0);
            filters.push(format!("gblur=sigma={sigma:.2}"));
        }
        if self.vignette > 0 {
            let angle = (self.vignette as f64 / 100.0 * 1.15).clamp(0.12, 1.25);
            filters.push(format!("vignette=angle={angle:.3}"));
        }
        if self.invert {
            filters.push("negate".into());
        }
        filters.push("format=rgba".into());
        filters.join(",")
    }

    pub fn build_audio_filter(&self) -> Option<String> {
        if self.muted || self.volume <= 0 || self.speed < 0.1 || self.speed > 4.0 {
            return None;
        }
        let mut parts: Vec<String> = Vec::new();
        let mut rem = self.speed;
        while rem < 0.5 {
            parts.push("atempo=0.5".into());
            rem *= 2.0;
        }
        while rem > 2.0 {
            parts.push("atempo=2.0".into());
            rem *= 0.5;
        }
        if (rem - 1.0).abs() > 0.01 {
            parts.push(format!("atempo={rem:.3}"));
        }
        let vol = (self.volume.clamp(0, 100) as f64 / 100.0).clamp(0.0, 1.0);
        parts.push(format!("volume={vol:.2}"));
        Some(parts.join(","))
    }
}

pub const EFFECT_PRESETS: &[(&str, &str)] = &[
    ("original", "Оригинал"),
    ("cinema", "Кино"),
    ("blur", "Размытие"),
    ("night", "Ночь"),
    ("neon", "Неон"),
    ("bw", "Ч/Б"),
    ("sepia", "Сепия"),
];

fn parse_ratio(raw: &str) -> f64 {
    if let Some((num, den)) = raw.split_once('/') {
        let n = num.parse::<f64>().unwrap_or(0.0);
        let d = den.parse::<f64>().unwrap_or(0.0);
        if d > 0.0 && n.is_finite() && d.is_finite() {
            return n / d;
        }
    }
    raw.parse::<f64>().unwrap_or(0.0)
}

pub fn probe_media(path: &Path) -> Option<MediaInfo> {
    let mut cmd = Command::new("ffprobe");
    cmd.args([
        "-v",
        "error",
        "-show_entries",
        "stream=codec_type,codec_name,width,height,r_frame_rate,nb_frames,duration:stream_disposition=attached_pic",
        "-show_entries",
        "format=duration",
        "-of",
        "json",
    ])
    .arg(ffmpeg_input_arg(path));
    let out = crate::runtime::run_command_timeout(&mut cmd, Duration::from_secs(3), false).ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let parsed = crate::json::parse(&text).ok()?;
    let mut info = MediaInfo::default();
    if let Some(streams) = parsed.get("streams").and_then(Value::as_array) {
        for st in streams {
            let is_attached_pic = st
                .get("disposition")
                .and_then(|d| d.get("attached_pic"))
                .and_then(Value::as_i64)
                == Some(1);
            match st.get("codec_type").and_then(Value::as_str) {
                Some("video") if info.width == 0 && !is_attached_pic => {
                    info.width = st
                        .get("width")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                        .clamp(0, u32::MAX as i64) as u32;
                    info.height = st
                        .get("height")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                        .clamp(0, u32::MAX as i64) as u32;
                    if let Some(fr) = st.get("r_frame_rate").and_then(Value::as_str) {
                        let fps = parse_ratio(fr);
                        info.fps = if fps.is_finite() {
                            fps.clamp(0.0, 240.0)
                        } else {
                            0.0
                        };
                    }
                    if let Some(nf) = st
                        .get("nb_frames")
                        .and_then(Value::as_str)
                        .and_then(|s| s.parse::<u64>().ok())
                    {
                        info.nb_frames = nf;
                    }
                    if let Some(d) = st
                        .get("duration")
                        .and_then(Value::as_str)
                        .and_then(|s| s.parse::<f64>().ok())
                        .filter(|v| v.is_finite() && *v > 0.0)
                    {
                        info.duration_secs = d;
                    }
                    if let Some(c) = st.get("codec_name").and_then(Value::as_str) {
                        info.codec = c.to_owned();
                    }
                }
                Some("audio") => {
                    info.has_audio = true;
                }
                _ => {}
            }
        }
    }
    if info.duration_secs <= 0.0
        && let Some(d) = parsed
            .get("format")
            .and_then(|f| f.get("duration"))
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
    {
        info.duration_secs = d;
    }
    (info.width > 0 && info.height > 0).then_some(info)
}

/// Extract a static PNG poster frame (used for `swaylock` and thumbnails).
pub fn extract_poster(src: &Path, cfg: &WallpaperConfig) -> Option<PathBuf> {
    let dest = poster_path();
    if let Some(parent) = dest.parent() {
        let _ = crate::runtime::ensure_dir_0700(parent);
    }
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    let tmp = parent.join(format!(
        ".wallpaper-poster-{}-{}.png",
        std::process::id(),
        glib::uuid_string_random()
    ));
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-y", "-v", "error"]);
    if cfg.start_offset_secs > 0.05 {
        cmd.args(["-ss", &format!("{:.2}", cfg.start_offset_secs)]);
    }
    cmd.arg("-i").arg(ffmpeg_input_arg(src));
    cmd.args(["-frames:v", "1"]);
    let mut vf_parts: Vec<String> = Vec::new();
    match cfg.rotation {
        90 => vf_parts.push("transpose=1".into()),
        180 => {
            vf_parts.push("hflip".into());
            vf_parts.push("vflip".into());
        }
        270 => vf_parts.push("transpose=2".into()),
        _ => {}
    }
    if cfg.flip_h {
        vf_parts.push("hflip".into());
    }
    if cfg.flip_v {
        vf_parts.push("vflip".into());
    }
    vf_parts.push("scale='min(1920,iw)':'min(1080,ih)':force_original_aspect_ratio=decrease".into());
    if cfg.brightness != 0 || cfg.contrast != 0 || cfg.saturation != 0 || cfg.gamma != 100 {
        let b = (cfg.brightness as f64 / 100.0 * 0.6).clamp(-0.6, 0.6);
        let c = (1.0 + cfg.contrast as f64 / 100.0).clamp(0.1, 2.5);
        let s = (1.0 + cfg.saturation as f64 / 100.0).clamp(0.0, 3.0);
        let g = (cfg.gamma as f64 / 100.0).clamp(0.5, 2.0);
        vf_parts.push(format!(
            "eq=brightness={b:.3}:contrast={c:.3}:saturation={s:.3}:gamma={g:.3}"
        ));
    }
    if cfg.hue != 0 {
        vf_parts.push(format!("hue=h={}", cfg.hue.clamp(-180, 180)));
    }
    if cfg.grayscale {
        vf_parts.push("hue=s=0".into());
    }
    if cfg.sepia {
        vf_parts.push(
            "colorchannelmixer=.393:.769:.189:0:.349:.686:.168:0:.272:.534:.131:0".into(),
        );
    }
    if cfg.sharpen > 0 {
        let amt = (cfg.sharpen as f64 / 100.0 * 2.2).clamp(0.1, 2.5);
        vf_parts.push(format!("unsharp=5:5:{amt:.2}:5:5:0.0"));
    }
    if cfg.blur > 0 {
        vf_parts.push(format!(
            "gblur=sigma={:.2}",
            (cfg.blur as f64 * 0.65).clamp(0.4, 26.0)
        ));
    }
    if cfg.vignette > 0 {
        vf_parts.push(format!(
            "vignette=angle={:.3}",
            (cfg.vignette as f64 / 100.0 * 1.15).clamp(0.12, 1.25)
        ));
    }
    if cfg.invert {
        vf_parts.push("negate".into());
    }
    let vf = vf_parts.join(",");
    cmd.args(["-vf", &vf, "-f", "image2"]).arg(&tmp);
    let ok = crate::runtime::run_command_timeout(&mut cmd, Duration::from_secs(10), false)
        .is_ok_and(|out| out.status.success());
    let _lock = crate::runtime::open_lock_file(&poster_lock_path()).ok();
    if ok && fs::rename(&tmp, &dest).is_ok() {
        let key = poster_cache_key(src, cfg);
        let _ = write_changed(&poster_key_path(), &key);
        Some(dest)
    } else {
        let _ = fs::remove_file(&tmp);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_images_animations_and_videos() {
        assert_eq!(classify_by_extension(Path::new("/a/b.png")), Some(WallpaperKind::StaticImage));
        assert_eq!(classify_by_extension(Path::new("/a/b.JXL")), Some(WallpaperKind::StaticImage));
        assert_eq!(classify_by_extension(Path::new("/a/b.avif")), Some(WallpaperKind::StaticImage));
        assert_eq!(classify_by_extension(Path::new("/a/b.gif")), Some(WallpaperKind::AnimatedImage));
        assert_eq!(classify_by_extension(Path::new("/a/b.apng")), Some(WallpaperKind::AnimatedImage));
        assert_eq!(classify_by_extension(Path::new("/a/b.mp4")), Some(WallpaperKind::Video));
        assert_eq!(classify_by_extension(Path::new("/a/b.MKV")), Some(WallpaperKind::Video));
        assert_eq!(classify_by_extension(Path::new("/a/b.webm")), Some(WallpaperKind::Video));
        assert_eq!(classify_by_extension(Path::new("/a/b.mov")), Some(WallpaperKind::Video));
        assert_eq!(classify_by_extension(Path::new("/a/b.txt")), None);
    }

    #[test]
    fn ini_roundtrip_validation_and_filter_generation() {
        let mut cfg = WallpaperConfig {
            speed: 1.5,
            loop_mode: "once".into(),
            fps_limit: 60,
            hwaccel: "vaapi".into(),
            max_resolution: 1440,
            rotation: 90,
            flip_h: true,
            blur: 10,
            vignette: 40,
            muted: false,
            volume: 55,
            tint_color: "#8b5cf6".into(),
            tint_opacity: 25,
            playlist_enabled: true,
            playlist_interval_secs: 120,
            playlist: vec!["/a/one.mp4".into(), "/b/two.gif".into()],
            ..WallpaperConfig::default()
        };
        let parsed = parse_wallpaper_ini(&cfg.to_ini());
        assert_eq!(parsed.speed, 1.5);
        assert_eq!(parsed.loop_mode, "once");
        assert_eq!(parsed.rotation, 90);
        assert_eq!(parsed.volume, 55);
        assert_eq!(parsed.playlist, vec!["/a/one.mp4", "/b/two.gif"]);

        assert_eq!(cfg.scaled_dimensions(3840, 2160), (810, 1440));
        let vf = cfg.build_video_filters(810, 1440, true);
        assert!(vf.contains("setpts=PTS/1.500"));
        assert!(vf.contains("fps=60"));
        assert!(vf.contains("transpose=1"));
        assert!(vf.contains("hflip"));
        assert!(vf.contains("gblur="));
        assert!(vf.contains("vignette="));
        assert!(vf.ends_with("format=rgba"));
        assert_eq!(
            cfg.build_audio_filter().as_deref(),
            Some("atempo=1.500,volume=0.55")
        );

        cfg.apply_effect_preset("bw");
        assert!(cfg.grayscale);
        assert_eq!(cfg.contrast, 20);
        cfg.reset_effects();
        assert!(!cfg.grayscale);
        assert_eq!(cfg.blur, 0);

        let hostile = parse_wallpaper_ini(
            "speed=99\nrotation=45\nmax_resolution=999\ntint_color=bad\n\
             start_offset_secs=30\nend_offset_secs=10\nhwaccel=evil\n",
        );
        assert_eq!(hostile.speed, 4.0);
        assert_eq!(hostile.rotation, 0);
        assert_eq!(hostile.max_resolution, 1080);
        assert_eq!(hostile.tint_color, "#000000");
        assert_eq!(hostile.end_offset_secs, 0.0);
        assert_eq!(hostile.hwaccel, "auto");

        let injected = parse_wallpaper_ini(
            "[Wallpaper]\nmuted=true\n[Playlist]\nitem0=/ok.mp4\nitem1=/bad\n[Wallpaper]\nmuted=false\n",
        );
        assert_eq!(injected.playlist, vec!["/ok.mp4", "/bad"]);
        let clean = WallpaperConfig {
            playlist: vec!["/good.mp4".into(), "/bad\n[Wallpaper]\nmuted=false".into()],
            ..WallpaperConfig::default()
        };
        let serialized = clean.to_ini();
        assert!(!serialized.contains("muted=false\n"));
        assert!(serialized.contains("item0=/good.mp4\n"));
    }
}
