//! Screen lock wrapper around `swaylock` (replaces `plume-lock`).

use plume::runtime::{config_dir, root_dir};
use std::{
    fs::{self, File},
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, ExitCode},
};

fn last_value(path: &PathBuf, prefix: &str) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    let mut found = None;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix(prefix) {
            found = Some(rest.to_owned());
        }
    }
    found
}

fn main() -> ExitCode {
    let root = root_dir();
    let cfg = config_dir();
    let theme_file = cfg.join("theme.ini");
    let wall_file = cfg.join("wallpaper");

    let mut mode = "dark";
    let mut accent = "2f7fe6".to_owned();
    let mut font = "Adwaita Sans".to_owned();

    if let Some(family) = last_value(&cfg.join("typography.ini"), "family=")
        && !family.is_empty()
        && let Ok(fonts_list) = fs::read_to_string(root.join("config/gtk/fonts.list"))
        && fonts_list.lines().any(|line| line == family)
    {
        font = family;
    }

    if let Some(m) = last_value(&theme_file, "mode=")
        && m.replace(' ', "") == "light"
    {
        mode = "light";
    }
    if let Some(a) = last_value(&theme_file, "accent=#") {
        let trimmed = a.replace(' ', "");
        if trimmed.len() == 6 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
            accent = trimmed;
        }
    }

    let mut wall = fs::read_to_string(&wall_file)
        .ok()
        .map(|s| s.trim_end_matches(['\r', '\n']).to_owned())
        .unwrap_or_default();
    if wall.is_empty() || !PathBuf::from(&wall).is_file() {
        let assets = root.join("assets");
        let chosen = if mode == "light" {
            assets.join("flight-light.png")
        } else if accent.eq_ignore_ascii_case("22b573")
            && assets.join("flight-emerald.png").is_file()
        {
            assets.join("flight-emerald.png")
        } else {
            assets.join("flight-dark.png")
        };
        wall = chosen.to_string_lossy().into_owned();
    }

    let (bg, inside, inside_clear, inside_wrong, text, layout_bg, layout_border) = if mode == "light" {
        (
            "edeff2",
            "f6f7f9e6",
            "e3e7ede6",
            "f8d8d5e6",
            "21242a",
            "f6f7f9e6",
            "d9dde3",
        )
    } else {
        (
            "16181c",
            "1c1e22e6",
            "26292ee6",
            "2a1b1ee6",
            "f1f2f4",
            "1c1e22e6",
            "383c43",
        )
    };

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

    if !wall.is_empty() && PathBuf::from(&wall).is_file() && File::open(&wall).is_ok() {
        let status = Command::new("swaylock")
            .args(&base_args)
            .args(["-i", &wall, "-s", "fill"])
            .status();
        if status.is_ok_and(|s| s.success()) {
            return ExitCode::SUCCESS;
        }
    }

    let err = Command::new("swaylock").args(&base_args).exec();
    eprintln!("plume-lock: swaylock: {err}");
    ExitCode::from(1)
}
