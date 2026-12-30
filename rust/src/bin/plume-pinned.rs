//! Pinned desktop applications helper (replaces `plume-pinned`).

use plume::{
    json::{self, Value},
    runtime::{config_dir, ensure_dir_0700, request, write_changed},
};
use std::{
    env,
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::ExitCode,
};

const DEFAULT_PINS: &str =
    "plume-files.desktop\nplume-terminal.desktop\nplume-text.desktop\nplume-settings.desktop\n";

fn pin_file() -> PathBuf {
    config_dir().join("pinned")
}

fn valid_desktop_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && id.ends_with(".desktop")
        && !id.contains(['/', '\\', '\n', '\r', '\0'])
}

fn init_pins() {
    let path = pin_file();
    if let Some(parent) = path.parent() {
        let _ = ensure_dir_0700(parent);
    }
    if let Ok(mut file) = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
    {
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
        if valid_desktop_id(s) && !lines.iter().any(|x| x == s) {
            lines.push(s.to_owned());
        }
    }
    lines
}

fn write_pins(pins: &[String]) -> Result<(), String> {
    let mut text = pins.join("\n");
    if !pins.is_empty() {
        text.push('\n');
    }
    write_changed(&pin_file(), &text)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn resolve_icon_path(icon_name: &str) -> String {
    if icon_name.is_empty() {
        return String::new();
    }
    let direct = Path::new(icon_name);
    if direct.is_absolute() && direct.is_file() {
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
            let has_ext = !icon_name.contains('/')
                && (icon_name.ends_with(".svg") || icon_name.ends_with(".png"));
            if has_ext {
                let cand = dir.join(icon_name);
                if cand.is_file() {
                    return cand.to_string_lossy().into_owned();
                }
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
    let data_home = env::var_os("XDG_DATA_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"));
    let mut search_dirs = vec![
        plume_root.join("share/applications"),
        data_home.join("applications"),
    ];
    if let Some(data_dirs) = env::var_os("XDG_DATA_DIRS").filter(|s| !s.is_empty()) {
        for dir in env::split_paths(&data_dirs) {
            if dir.is_absolute() {
                search_dirs.push(dir.join("applications"));
            }
        }
    } else {
        search_dirs.push(PathBuf::from("/usr/local/share/applications"));
        search_dirs.push(PathBuf::from("/usr/share/applications"));
    }
    if !valid_desktop_id(desktop_id) {
        return (String::new(), String::new(), String::new());
    }
    let fallback_name = desktop_id
        .strip_suffix(".desktop")
        .unwrap_or(desktop_id)
        .to_owned();
    let Some(path) = search_dirs
        .iter()
        .map(|d| d.join(desktop_id))
        .find(|p| p.is_file())
    else {
        return (String::new(), String::new(), fallback_name);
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
            if let Some((k, val)) = s.split_once('=') {
                let key = k.trim();
                let val = val.trim();
                if key == "Icon" && icon.is_empty() {
                    icon = val.to_owned();
                } else if key == "Name" && name == fallback_name {
                    name = val.to_owned();
                }
            }
        }
    }
    let cmd = format!("gio launch {}", shell_quote(&path.to_string_lossy()));
    (resolve_icon_path(&icon), cmd, name)
}

fn strip_jsonc(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut no_comments = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let mut in_str = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            no_comments.push(b);
            if b == b'\\' && i + 1 < bytes.len() {
                no_comments.push(bytes[i + 1]);
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            i += 1;
        } else if b == b'"' {
            in_str = true;
            no_comments.push(b);
            i += 1;
        } else if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            no_comments.push(b);
            i += 1;
        }
    }
    let mut out = Vec::with_capacity(no_comments.len());
    let mut j = 0;
    let mut in_str = false;
    while j < no_comments.len() {
        let b = no_comments[j];
        if in_str {
            out.push(b);
            if b == b'\\' && j + 1 < no_comments.len() {
                out.push(no_comments[j + 1]);
                j += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            j += 1;
        } else if b == b'"' {
            in_str = true;
            out.push(b);
            j += 1;
        } else if b == b',' {
            let mut k = j + 1;
            while k < no_comments.len() && no_comments[k].is_ascii_whitespace() {
                k += 1;
            }
            if !matches!(no_comments.get(k), Some(b']' | b'}')) {
                out.push(b);
            }
            j += 1;
        } else {
            out.push(b);
            j += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| raw.to_owned())
}

fn apply_to_runtime(rt: &Path) -> bool {
    let cfg_path = rt.join("waybar/config.jsonc");
    let Ok(raw) = fs::read_to_string(&cfg_path) else {
        return false;
    };
    let clean = strip_jsonc(&raw);
    let Ok(mut data) = json::parse(&clean) else {
        return false;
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
        if cmd.is_empty() {
            continue;
        }
        if !icon_path.is_empty() {
            let mod_name = format!("image#pin_{idx}");
            let escaped_name = name
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('{', "{{")
                .replace('}', "}}");
            data.insert(
                mod_name.clone(),
                Value::obj(vec![
                    ("path", Value::Str(icon_path)),
                    ("size", Value::Int(18)),
                    ("on-click", Value::Str(cmd)),
                    ("tooltip", Value::Bool(true)),
                    ("tooltip-format", Value::Str(escaped_name)),
                ]),
            );
            pin_names.push(Value::Str(mod_name));
        } else {
            let mod_name = format!("custom/pin_{idx}");
            let abbr: String = name
                .chars()
                .take(2)
                .collect::<String>()
                .to_uppercase()
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('{', "{{")
                .replace('}', "}}");
            let escaped_name = name
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('{', "{{")
                .replace('}', "}}");
            data.insert(
                mod_name.clone(),
                Value::obj(vec![
                    ("format", Value::Str(abbr)),
                    ("on-click", Value::Str(cmd)),
                    ("tooltip-format", Value::Str(escaped_name)),
                ]),
            );
            pin_names.push(Value::Str(mod_name));
        }
    }

    let mut new_left = Vec::new();
    let mut inserted = false;
    for m in left {
        let is_ws = m.as_str() == Some("wayfire/workspaces") || m.as_str() == Some("custom/ws5");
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
    write_changed(&cfg_path, &format!("{}\n", data.to_pretty_string())).is_ok()
}

fn toggle(desktop_id: &str) -> Result<(), String> {
    if !valid_desktop_id(desktop_id) {
        return Err("Некорректный идентификатор приложения".to_owned());
    }
    let dir = config_dir();
    let _lock = plume::runtime::open_lock_file(&dir.join(".pinned.lock"))
        .map_err(|e| e.to_string())?;
    let mut pins = read_pins();
    if let Some(pos) = pins.iter().position(|x| x == desktop_id) {
        pins.remove(pos);
    } else {
        pins.push(desktop_id.to_owned());
    }
    write_pins(&pins)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd] if cmd == "init" => {
            init_pins();
            ExitCode::SUCCESS
        }
        [cmd, id] if cmd == "toggle" => match toggle(id) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("plume-pinned: {err}");
                ExitCode::from(1)
            }
        },
        [cmd, rt] if cmd == "apply-runtime" => {
            if apply_to_runtime(Path::new(rt)) {
                if plume::runtime::runtime_dir().ok().as_deref() == Some(Path::new(rt)) {
                    let _ = request("panel", Vec::new());
                }
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        _ => ExitCode::from(2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_desktop_ids() {
        assert!(valid_desktop_id("plume-files.desktop"));
        assert!(!valid_desktop_id(""));
        assert!(!valid_desktop_id("../evil.desktop"));
        assert!(!valid_desktop_id("/etc/passwd.desktop"));
        assert!(!valid_desktop_id("a\nb.desktop"));
        assert!(!valid_desktop_id("not-desktop"));
    }

    #[test]
    fn strip_jsonc_handles_comments_and_trailing_commas() {
        let raw = r#"{
  // line comment
  "url": "https://example.com//not-a-comment", /* block */
  "modules-left": ["a", "b",],
}"#;
        let parsed = json::parse(&strip_jsonc(raw)).unwrap();
        assert_eq!(
            parsed.get("url").and_then(Value::as_str),
            Some("https://example.com//not-a-comment")
        );
        assert_eq!(
            parsed.get("modules-left").and_then(Value::as_array).map(|a| a.len()),
            Some(2)
        );
    }
}
