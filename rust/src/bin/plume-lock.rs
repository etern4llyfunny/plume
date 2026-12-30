//! Screen lock wrapper around `swaylock` (replaces `plume-lock`).

use plume::runtime::{config_dir, preferences, root_dir};
use std::{
    fs::{self, File},
    os::unix::process::{CommandExt, ExitStatusExt},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::{Duration, Instant},
};

fn main() -> ExitCode {
    let root = root_dir();
    let cfg = config_dir();
    let wall_file = cfg.join("wallpaper");

    let mut mode = "dark";
    let mut accent = "2f7fe6".to_owned();
    let mut font = "Adwaita Sans".to_owned();

    if let Some(family) = preferences("typography.ini").get("family")
        && !family.is_empty()
        && let Ok(fonts_list) = fs::read_to_string(root.join("config/gtk/fonts.list"))
        && fonts_list.lines().any(|line| line.trim() == family.as_str())
    {
        font = family.clone();
    }

    let theme = preferences("theme.ini");
    match theme.get("mode").map(String::as_str) {
        Some("light") => mode = "light",
        Some("purple") => mode = "purple",
        Some("custom") => mode = "custom",
        _ => {}
    }
    let tint = theme
        .get("tint")
        .filter(|s| plume::valid_color(s))
        .map(String::as_str)
        .unwrap_or("#6d28d9");
    if let Some(raw) = theme.get("accent")
        && let Some(hex) = raw.strip_prefix('#')
        && hex.len() == 6
        && hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        accent = hex.to_owned();
    }

    let mut wall = plume::wallpaper::current_wallpaper_state_path()
        .and_then(|p| {
            fs::read_to_string(p)
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| fs::read_to_string(&wall_file).ok().map(|s| s.trim().to_owned()))
        .unwrap_or_default();
    if !wall.is_empty() && Path::new(&wall).is_absolute() && PathBuf::from(&wall).is_file() {
        let wp = PathBuf::from(&wall);
        if plume::wallpaper::classify_by_extension(&wp)
            .is_some_and(plume::wallpaper::WallpaperKind::is_animated)
        {
            // Only reuse an already-cached poster; never block swaylock on ffprobe/ffmpeg.
            let wcfg = plume::wallpaper::WallpaperConfig::load();
            wall = plume::wallpaper::cached_poster_for_source(&wp, &wcfg)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
        }
    }
    if wall.is_empty() || !Path::new(&wall).is_absolute() || !PathBuf::from(&wall).is_file() {
        let assets = root.join("assets");
        let chosen = if mode == "light" {
            assets.join("flight-light.png")
        } else if mode == "purple" && assets.join("flight-purple.png").is_file() {
            assets.join("flight-purple.png")
        } else if accent.eq_ignore_ascii_case("22b573")
            && assets.join("flight-emerald.png").is_file()
        {
            assets.join("flight-emerald.png")
        } else {
            assets.join("flight-dark.png")
        };
        wall = chosen.to_string_lossy().into_owned();
    }

    let (bg_s, inside_s, inside_clear_s, inside_wrong_s, text_s, layout_bg_s, layout_border_s): (String, String, String, String, String, String, String) =
        match mode {
            "light" => (
                "edeff2".into(), "f6f7f9e6".into(), "e3e7ede6".into(), "f8d8d5e6".into(),
                "21242a".into(), "f6f7f9e6".into(), "d9dde3".into(),
            ),
            "purple" => (
                "2a1847".into(), "351e59e6".into(), "42266ee6".into(), "4b1d45e6".into(),
                "faf5ff".into(), "351e59e6".into(), "6941a8".into(),
            ),
            "custom" => {
                let t = plume::palette::custom_tokens(tint);
                let s = |k: &str| t[k].trim_start_matches('#').to_owned();
                let wrong = if plume::palette::is_light_tint(tint) { "f8d8d5e6" } else { "4b1d35e6" };
                (
                    s("base"), format!("{}e6", s("bg")), format!("{}e6", s("card")),
                    wrong.into(), s("fg"), format!("{}e6", s("bg")), s("border"),
                )
            }
            _ => (
                "16181c".into(), "1c1e22e6".into(), "26292ee6".into(), "2a1b1ee6".into(),
                "f1f2f4".into(), "1c1e22e6".into(), "383c43".into(),
            ),
        };
    let (bg, inside, inside_clear, inside_wrong, text, layout_bg, layout_border) = (
        bg_s.as_str(), inside_s.as_str(), inside_clear_s.as_str(), inside_wrong_s.as_str(),
        text_s.as_str(), layout_bg_s.as_str(), layout_border_s.as_str(),
    );

    let base_args: Vec<&str> = vec![
        "-f",
        "-c",
        bg,
        "--indicator-idle-visible",
        "--indicator-radius",
        "58",
        "--indicator-thickness",
        "5",
        "--show-failed-attempts",
        "--show-keyboard-layout",
        "--indicator-caps-lock",
        "--font",
        &font,
        "--inside-color",
        inside,
        "--inside-clear-color",
        inside_clear,
        "--inside-ver-color",
        inside,
        "--inside-wrong-color",
        inside_wrong,
        "--inside-caps-lock-color",
        inside,
        "--ring-color",
        &accent,
        "--ring-clear-color",
        &accent,
        "--ring-ver-color",
        &accent,
        "--ring-wrong-color",
        "e04f3e",
        "--ring-caps-lock-color",
        &accent,
        "--key-hl-color",
        &accent,
        "--bs-hl-color",
        "e04f3e",
        "--text-color",
        text,
        "--text-clear-color",
        text,
        "--text-ver-color",
        text,
        "--text-wrong-color",
        text,
        "--text-caps-lock-color",
        text,
        "--layout-bg-color",
        layout_bg,
        "--layout-border-color",
        layout_border,
        "--layout-text-color",
        text,
        "--line-color",
        "00000000",
        "--separator-color",
        "00000000",
    ];

    if !wall.is_empty()
        && !wall.contains(':')
        && Path::new(&wall).is_absolute()
        && PathBuf::from(&wall).is_file()
        && File::open(&wall).is_ok()
    {
        let started = Instant::now();
        let status = Command::new("swaylock")
            .args(&base_args)
            .args(["-i", &wall, "-s", "fill"])
            .status();
        match status {
            Ok(s) if s.success() => return ExitCode::SUCCESS,
            // Only retry without `-i` when swaylock failed immediately (e.g. unreadable
            // image format); never re-lock if it ran and was terminated later.
            Ok(s) if s.signal().is_some() || started.elapsed() >= Duration::from_millis(1500) => {
                return ExitCode::from(s.code().unwrap_or(1) as u8);
            }
            Err(err) => {
                eprintln!("plume-lock: swaylock: {err}");
                return ExitCode::from(1);
            }
            _ => {}
        }
    }

    let err = Command::new("swaylock").args(&base_args).exec();
    eprintln!("plume-lock: swaylock: {err}");
    ExitCode::from(1)
}
