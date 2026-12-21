//! Pinned desktop applications helper (replaces `plume-pinned`).

use plume::{
    json::{self, Value},
    runtime::{config_dir, ensure_dir_0700, request},
};
use std::{
    env,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};

const DEFAULT_PINS: &str =
    "plume-files.desktop\nplume-terminal.desktop\nplume-text.desktop\nplume-settings.desktop\n";

fn pin_file() -> PathBuf {
    config_dir().join("pinned")
}

fn init_pins() {
    let path = pin_file();
    if let Some(parent) = path.parent() {
        let _ = ensure_dir_0700(parent);
    }
    if let Ok(mut file) = OpenOptions::new().write(true).create_new(true).open(&path) {
        let _ = file.write_all(DEFAULT_PINS.as_bytes());
    }
}

fn read_pins() -> Vec<String> {
    let path = pin_file();
    let Ok(content) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    for raw in content.lines() {
        let s = raw.trim();
        if !s.is_empty() && !lines.iter().any(|x| x == s) {
            lines.push(s.to_owned());
        }
    }
    lines
}

fn write_pins(pins: &[String]) {
    let path = pin_file();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut text = pins.join("\n");
    if !pins.is_empty() {
        text.push('\n');
    }
    let _ = fs::write(path, text);
}

fn resolve_icon_path(icon_name: &str) -> String {
    if icon_name.is_empty() {
        return String::new();
    }
    let direct = Path::new(icon_name);
    if direct.is_file() {
        return icon_name.to_owned();
    }
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    let roots = [
        home.join(".local/share/icons"),
        PathBuf::from("/usr/share/icons/Papirus-Dark"),
        PathBuf::from("/usr/share/icons/Papirus"),
        PathBuf::from("/usr/share/icons/Adwaita"),
        PathBuf::from("/usr/share/icons/hicolor"),
        PathBuf::from("/usr/share/pixmaps"),
    ];
    let subdirs = [
        "scalable/apps",
        "48x48/apps",
        "32x32/apps",
        "24x24/apps",
        "22x22/apps",
        "64x64/apps",
        "128x128/apps",
        "256x256/apps",
        "scalable/categories",
        "48x48/categories",
        "",
    ];
    for root in &roots {
        if !root.is_dir() {
            continue;
        }
        for sub in subdirs {
            let dir = if sub.is_empty() {
                root.clone()
            } else {
                root.join(sub)
            };
            if !dir.is_dir() {
                continue;
            }
            for ext in [".svg", ".png"] {
                let cand = dir.join(format!("{icon_name}{ext}"));
                if cand.is_file() {
                    return cand.to_string_lossy().into_owned();
                }
            }
        }
    }
    String::new()
}

fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'@' | b'%' | b'+' | b'=' | b':' | b',' | b'.' | b'/' | b'-' | b'_'))
    {
        return s.to_owned();
    }
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

fn find_icon_and_exec(desktop_id: &str) -> (String, String, String) {
    let plume_root = env::var_os("PLUME_ROOT")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/usr/share/plume"));
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    let search_dirs = [
        plume_root.join("share/applications"),
        home.join(".local/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/usr/share/applications"),
    ];
    let fallback_name = desktop_id
        .strip_suffix(".desktop")
        .unwrap_or(desktop_id)
        .to_owned();
    let Some(path) = search_dirs
        .iter()
        .map(|d| d.join(desktop_id))
        .find(|p| p.is_file())
    else {
        return (String::new(), desktop_id.to_owned(), fallback_name);
    };

    let mut icon = String::new();
    let mut name = fallback_name.clone();
    let mut in_entry = false;
    if let Ok(content) = fs::read_to_string(&path) {
        for line in content.lines() {
            let s = line.trim();
            if s.starts_with('[') {
                in_entry = s == "[Desktop Entry]";
                continue;
            }
            if !in_entry {
                continue;
            }
            if let Some(val) = s.strip_prefix("Icon=")
                && icon.is_empty()
            {
                icon = val.trim().to_owned();
            } else if let Some(val) = s.strip_prefix("Name=")
                && name == fallback_name
            {
                name = val.trim().to_owned();
            }
        }
    }
    let cmd = format!("gio launch {}", shell_quote(&path.to_string_lossy()));
    (resolve_icon_path(&icon), cmd, name)
}

fn apply_to_runtime(rt: &Path) {
    let cfg_path = rt.join("waybar/config.jsonc");
    let Ok(raw) = fs::read_to_string(&cfg_path) else {
        return;
    };
    let Ok(mut data) = json::parse(&raw) else {
        return;
    };
    let pins = read_pins();
    let left: Vec<Value> = data
        .get("modules-left")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter(|v| {
                    v.as_str()
                        .is_none_or(|s| !s.starts_with("custom/pin_") && !s.starts_with("image#pin_"))
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();

    if let Some(entries) = data.as_object_mut() {
        entries.retain(|(k, _)| !k.starts_with("custom/pin_") && !k.starts_with("image#pin_"));
    }

    let mut pin_names = Vec::new();
    for (idx, did) in pins.iter().enumerate() {
        let (icon_path, cmd, name) = find_icon_and_exec(did);
        if !icon_path.is_empty() {
            let mod_name = format!("image#pin_{idx}");
            data.insert(
                mod_name.clone(),
                Value::obj(vec![
                    ("path", Value::Str(icon_path)),
                    ("size", Value::Int(18)),
                    ("on-click", Value::Str(cmd)),
                    ("tooltip", Value::Bool(true)),
                    ("tooltip-format", Value::Str(name)),
                ]),
            );
            pin_names.push(Value::Str(mod_name));
        } else {
            let mod_name = format!("custom/pin_{idx}");
            let abbr: String = name.chars().take(2).collect::<String>().to_uppercase();
            data.insert(
                mod_name.clone(),
                Value::obj(vec![
                    ("format", Value::Str(abbr)),
                    ("on-click", Value::Str(cmd)),
                    ("tooltip-format", Value::Str(name)),
                ]),
            );
            pin_names.push(Value::Str(mod_name));
        }
    }

    let mut new_left = Vec::new();
    let mut inserted = false;
    for m in left {
        let is_ws = m.as_str() == Some("wayfire/workspaces");
        new_left.push(m);
        if is_ws && !inserted {
            new_left.extend(pin_names.iter().cloned());
            inserted = true;
        }
    }
    if !inserted {
        new_left.extend(pin_names);
    }
    data.insert("modules-left", Value::Array(new_left));
    let _ = fs::write(cfg_path, format!("{}\n", data.to_pretty_string()));
}

fn toggle(desktop_id: &str) {
    let mut pins = read_pins();
    if let Some(pos) = pins.iter().position(|x| x == desktop_id) {
        pins.remove(pos);
    } else {
        pins.push(desktop_id.to_owned());
    }
    write_pins(&pins);
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd] if cmd == "init" => init_pins(),
        [cmd, id, ..] if cmd == "toggle" => toggle(id),
        [cmd, rt, ..] if cmd == "apply-runtime" => {
            apply_to_runtime(Path::new(rt));
            request("panel", Vec::new());
        }
        _ => {}
    }
    ExitCode::SUCCESS
}
