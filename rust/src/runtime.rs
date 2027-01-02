//! Shared session runtime, Wayfire IPC, and Wayfire INI generation
//! (pure Rust replacement for `plume_runtime.py` and `plume_wayfire.py`).

use crate::json::{self, Value};
use gtk::glib;
use std::{
    collections::HashMap,
    env,
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
        net::{UnixDatagram, UnixStream},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub fn config_dir() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
        && Path::new(&xdg).is_absolute()
    {
        return PathBuf::from(xdg).join("plume");
    }
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    home.join(".config/plume")
}

pub fn root_dir() -> PathBuf {
    if let Ok(root) = env::var("PLUME_ROOT")
        && !root.is_empty()
    {
        return PathBuf::from(root);
    }
    if let Ok(exe) = fs::read_link("/proc/self/exe")
        && let Some(dir) = exe.parent()
    {
        if dir.join("config").is_dir() {
            return dir.to_path_buf();
        }
        let installed = dir.join("../share/plume");
        if installed.is_dir() {
            return fs::canonicalize(&installed).unwrap_or(installed);
        }
    }
    PathBuf::from("/usr/share/plume")
}

pub fn runtime_dir() -> Result<PathBuf, String> {
    match env::var("PLUME_RUNTIME") {
        Ok(dir) if !dir.is_empty() => Ok(PathBuf::from(dir)),
        _ => Err("Команда доступна внутри сессии Plume".to_owned()),
    }
}

pub const PANEL_LOGO_IDS: &[&str] = &[
    "mono",
    "graphite-emerald",
    "classic-blue",
    "classic-graphite",
    "legacy",
    "ouvert",
    "custom",
];

pub const PANEL_LOGO_LABELS: &[&str] = &[
    "Монохром",
    "Graphite + Emerald",
    "Классика · синяя",
    "Классика · графит",
    "Классическое перо",
    "Ouvert Linux",
    "Своё изображение",
];

const MAX_CUSTOM_LOGO_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SHAPE_MASK_BYTES: u64 = 16 * 1024 * 1024;

pub fn normalize_window_shape(raw: Option<&str>) -> &'static str {
    match raw.map(str::trim) {
        Some("sharp") => "sharp",
        Some("custom") => "custom",
        _ => "rounded",
    }
}

pub fn valid_shape_mask_path(raw: Option<&str>) -> Option<PathBuf> {
    let text = raw?.trim();
    if text.is_empty() || text.contains(['\n', '\r', '\0']) {
        return None;
    }
    let path = PathBuf::from(text);
    if !path.is_absolute() {
        return None;
    }
    let ext = path.extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("png") {
        return None;
    }
    let meta = fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_SHAPE_MASK_BYTES {
        return None;
    }
    Some(path)
}

fn clamp_int_str(raw: Option<&str>, fallback: i64, low: i64, high: i64) -> i64 {
    raw.map(str::trim)
        .and_then(|s| s.parse::<i64>().ok())
        .map(|v| v.clamp(low, high))
        .unwrap_or(fallback)
}

pub fn window_options_from(values: &HashMap<String, String>) -> Vec<(String, String)> {
    let active_opacity = clamp_int_str(values.get("active_opacity").map(String::as_str), 100, 20, 100);
    let inactive_opacity =
        clamp_int_str(values.get("inactive_opacity").map(String::as_str), 100, 20, 100);
    let mut shape = normalize_window_shape(values.get("shape").map(String::as_str));
    let corner_radius = clamp_int_str(values.get("corner_radius").map(String::as_str), 12, 0, 48);
    let mask_path = valid_shape_mask_path(values.get("shape_mask").map(String::as_str));
    if shape == "custom" && mask_path.is_none() {
        shape = "rounded";
    }
    let mask_rev = clamp_int_str(
        values.get("shape_mask_rev").map(String::as_str),
        0,
        0,
        2_000_000_000,
    );
    vec![
        ("active_opacity".to_owned(), active_opacity.to_string()),
        ("inactive_opacity".to_owned(), inactive_opacity.to_string()),
        ("window_shape".to_owned(), shape.to_owned()),
        ("corner_radius".to_owned(), corner_radius.to_string()),
        (
            "shape_mask".to_owned(),
            mask_path
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ),
        ("shape_mask_rev".to_owned(), mask_rev.to_string()),
    ]
}

pub fn window_options() -> Vec<(String, String)> {
    window_options_from(&preferences("windows.ini"))
}

pub fn normalize_panel_logo(raw: Option<&str>) -> &'static str {
    let Some(val) = raw else {
        return PANEL_LOGO_IDS[0];
    };
    PANEL_LOGO_IDS
        .iter()
        .copied()
        .find(|id| *id == val)
        .unwrap_or(PANEL_LOGO_IDS[0])
}

pub fn safe_logo_extension(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?;
    match ext.to_ascii_lowercase().as_str() {
        "svg" => Some("svg"),
        "png" => Some("png"),
        "jpg" => Some("jpg"),
        "jpeg" => Some("jpeg"),
        "webp" => Some("webp"),
        _ => None,
    }
}

pub fn valid_custom_logo_path(raw: Option<&str>) -> Option<PathBuf> {
    let text = raw?.trim();
    if text.is_empty() || text.contains('\n') || text.contains('\r') {
        return None;
    }
    let path = PathBuf::from(text);
    if !path.is_absolute() || safe_logo_extension(&path).is_none() {
        return None;
    }
    let meta = fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_CUSTOM_LOGO_BYTES {
        return None;
    }
    Some(path)
}

fn sync_file_data(file: &fs::File) -> io::Result<()> {
    match file.sync_all() {
        Ok(()) => Ok(()),
        Err(err) if matches!(err.raw_os_error(), Some(22 | 30 | 95)) => Ok(()),
        Err(err) => Err(err),
    }
}

fn sync_parent_dir(path: &Path) -> io::Result<()> {
    let dir = match fs::File::open(path) {
        Ok(dir) => dir,
        Err(err) if matches!(err.raw_os_error(), Some(22 | 30 | 95)) => return Ok(()),
        Err(err) => return Err(err),
    };
    sync_file_data(&dir)
}

pub fn open_lock_file(path: &Path) -> io::Result<fs::File> {
    if let Some(parent) = path.parent() {
        ensure_dir_0700(parent)?;
    }
    let flags = (rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::CLOEXEC).bits() as i32;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(flags)
        .open(path)?;
    loop {
        match rustix::fs::flock(&file, rustix::fs::FlockOperation::LockExclusive) {
            Ok(()) => return Ok(file),
            Err(rustix::io::Errno::INTR) => continue,
            Err(err) => return Err(io::Error::from_raw_os_error(err.raw_os_error())),
        }
    }
}

pub fn write_bytes_changed(path: &Path, content: &[u8]) -> io::Result<bool> {
    if let Ok(existing) = fs::read(path)
        && existing == content
    {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        ensure_dir_0700(parent)?;
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let tmp_name = format!(
        ".plume-tmp-{}-{}",
        std::process::id(),
        glib::uuid_string_random()
    );
    let tmp_path = parent.join(tmp_name);
    let res = (|| -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp_path)?;
        file.write_all(content)?;
        sync_file_data(&file)?;
        drop(file);
        fs::rename(&tmp_path, path)?;
        sync_parent_dir(parent)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    res.map(|()| true)
}

fn kill_child_group(child: &mut std::process::Child) {
    let raw_pid = child.id() as i32;
    if raw_pid > 1
        && let Some(pgid) = rustix::process::Pid::from_raw(raw_pid)
    {
        let _ = rustix::process::kill_process_group(pgid, rustix::process::Signal::KILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Spawn `cmd`, drain stdout (and optionally stderr) concurrently so pipes never
/// deadlock, and enforce `timeout` by killing and reaping the child process group.
pub fn run_command_timeout(
    cmd: &mut Command,
    timeout: Duration,
    capture_stderr: bool,
) -> Result<std::process::Output, String> {
    let mut child = cmd
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(if capture_stderr {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .spawn()
        .map_err(|e| e.to_string())?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let out_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stdout_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let err_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if Instant::now() >= deadline => {
                kill_child_group(&mut child);
                let _ = out_thread.join();
                let _ = err_thread.join();
                return Err("Превышено время ожидания команды".to_owned());
            }
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(e) => {
                kill_child_group(&mut child);
                let _ = out_thread.join();
                let _ = err_thread.join();
                return Err(e.to_string());
            }
        }
    };
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

pub fn replace_svg_hex_colors(svg: &str, replacement: &str) -> String {
    let bytes = svg.as_bytes();
    let mut out = String::with_capacity(svg.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let prev = (i > 0).then(|| bytes[i - 1]);
            let is_fragment = prev == Some(b'&')
                || (prev == Some(b'(') && svg[..i].ends_with("url("))
                || (prev == Some(b'"')
                    && (svg[..i].ends_with("href=\"") || svg[..i].ends_with("src=\"")))
                || (prev == Some(b'\'')
                    && (svg[..i].ends_with("href='") || svg[..i].ends_with("src='")));
            let mut end = i + 1;
            while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
                end += 1;
            }
            let hex_len = end - (i + 1);
            let boundary = end == bytes.len()
                || !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_');
            if !is_fragment && (hex_len == 6 || hex_len == 3) && boundary {
                out.push_str(replacement);
                i = end;
                continue;
            }
        }
        let ch = svg[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn set_svg_element_fill(svg: &str, id: &str, color: &str) -> String {
    let needle = format!("id=\"{id}\"");
    let Some(id_pos) = svg.find(&needle) else {
        return svg.to_owned();
    };
    let Some(tag_start) = svg[..id_pos].rfind('<') else {
        return svg.to_owned();
    };
    let Some(rel_end) = svg[id_pos..].find('>') else {
        return svg.to_owned();
    };
    let tag_end = id_pos + rel_end;
    let tag = &svg[tag_start..tag_end];
    let Some(fill_rel) = tag.find("fill=\"") else {
        return svg.to_owned();
    };
    let val_start = tag_start + fill_rel + 6;
    let Some(val_rel_end) = svg[val_start..tag_end].find('"') else {
        return svg.to_owned();
    };
    let val_end = val_start + val_rel_end;
    let mut out = String::with_capacity(svg.len() + color.len());
    out.push_str(&svg[..val_start]);
    out.push_str(color);
    out.push_str(&svg[val_end..]);
    out
}

pub fn render_logo_svg_from(root: &Path, style: &str, mode: &str) -> Option<String> {
    let style = normalize_panel_logo(Some(style));
    let assets = root.join("assets");
    if style == "legacy" {
        let legacy = assets.join("plume-logo-legacy.svg");
        let path = if legacy.is_file() {
            legacy
        } else {
            assets.join("plume-logo-clean.svg")
        };
        let mut svg = fs::read_to_string(path).ok()?;
        if mode == "light" {
            svg = replace_svg_hex_colors(&svg, "#1c212b");
        }
        return Some(svg);
    }
    let svg = fs::read_to_string(assets.join("plume-logo-clean.svg")).ok()?;
    let rendered = match style {
        "graphite-emerald" => {
            let s = set_svg_element_fill(&svg, "stem", "#2f7fe6");
            set_svg_element_fill(&s, "bowl", "#22b573")
        }
        "classic-blue" => {
            let s = set_svg_element_fill(&svg, "stem", "#496b9e");
            set_svg_element_fill(&s, "bowl", "#a1b9dc")
        }
        "classic-graphite" => {
            let s = set_svg_element_fill(&svg, "stem", "#536075");
            set_svg_element_fill(&s, "bowl", "#b4bfcf")
        }
        _ => {
            let color = if mode == "light" { "#1c212b" } else { "#f1f2f4" };
            replace_svg_hex_colors(&svg, color)
        }
    };
    Some(rendered)
}

pub fn builtin_raster_logo_path_from(root: &Path, style: &str) -> Option<PathBuf> {
    let file = match style {
        "ouvert" => "ouvert-logo.png",
        _ => return None,
    };
    let path = root.join("assets").join(file);
    path.is_file().then_some(path)
}

pub fn builtin_raster_logo_path(style: &str) -> Option<PathBuf> {
    builtin_raster_logo_path_from(&root_dir(), style)
}

pub fn render_logo_svg(style: &str, mode: &str) -> Option<String> {
    render_logo_svg_from(&root_dir(), style, mode)
}

pub fn ensure_dir_0700(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(path)
}

pub fn write_changed(path: &Path, text: &str) -> io::Result<bool> {
    write_bytes_changed(path, text.as_bytes())
}

pub fn preferences(filename: &str) -> HashMap<String, String> {
    let path = config_dir().join(filename);
    let Ok(content) = fs::read_to_string(path) else {
        return HashMap::new();
    };
    let mut values = HashMap::new();
    for line in content.lines() {
        if let Some((key, value)) = line.split_once('=') {
            let trimmed_start = key.trim_start();
            if !trimmed_start.starts_with('#') && !trimmed_start.starts_with(';') {
                values.insert(key.trim().to_owned(), value.trim().to_owned());
            }
        }
    }
    values
}

pub fn request(action: &str, mut extra: Vec<(&str, Value)>) -> bool {
    let Ok(rt) = runtime_dir() else {
        return false;
    };
    let Ok(client) = UnixDatagram::unbound() else {
        return false;
    };
    let _ = client.set_write_timeout(Some(Duration::from_secs(1)));
    let mut entries = Vec::with_capacity(extra.len() + 1);
    entries.push(("action", Value::Str(action.to_owned())));
    entries.append(&mut extra);
    let payload = Value::obj(entries).to_compact_string();
    client.send_to(payload.as_bytes(), rt.join("control")).is_ok()
}

pub fn wayfire_socket() -> io::Result<UnixStream> {
    let path = env::var("WAYFIRE_SOCKET")
        .ok()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Нет подключения к Wayfire"))?;
    for delay_ms in [10u64, 20, 40, 80, 160] {
        match UnixStream::connect(&path) {
            Ok(stream) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
                return Ok(stream);
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(delay_ms));
            }
            Err(e) => return Err(e),
        }
    }
    let stream = UnixStream::connect(&path)?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    Ok(stream)
}

pub fn send_message(stream: &mut impl Write, method: &str, data: Value) -> io::Result<()> {
    let body = Value::obj(vec![
        ("method", Value::Str(method.to_owned())),
        ("data", data),
    ])
    .to_compact_string();
    let bytes = body.as_bytes();
    let len = (bytes.len() as u32).to_le_bytes();
    stream.write_all(&len)?;
    stream.write_all(bytes)?;
    Ok(())
}

pub fn receive_message(stream: &mut impl Read) -> Result<Value, String> {
    let mut header = [0u8; 4];
    stream
        .read_exact(&mut header)
        .map_err(|_| "Соединение с Wayfire прервано".to_owned())?;
    let size = u32::from_le_bytes(header) as usize;
    if size > 8 * 1024 * 1024 {
        return Err("Слишком большой ответ Wayfire".to_owned());
    }
    let mut body = vec![0u8; size];
    stream
        .read_exact(&mut body)
        .map_err(|_| "Соединение с Wayfire прервано".to_owned())?;
    let text = String::from_utf8(body).map_err(|_| "Некорректный UTF-8 от Wayfire".to_owned())?;
    json::parse(&text)
}

/// Like `receive_message`, but returns `Ok(None)` when the socket hits its read timeout
/// before a frame header starts so event watchers can check their stop flag cleanly.
pub fn receive_event(stream: &mut impl Read) -> Result<Option<Value>, String> {
    let mut header = [0u8; 4];
    let mut got = 0usize;
    while got < header.len() {
        match stream.read(&mut header[got..]) {
            Ok(0) => return Err("Соединение с Wayfire прервано".to_owned()),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e)
                if got == 0
                    && matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) =>
            {
                return Ok(None);
            }
            Err(_) => return Err("Соединение с Wayfire прервано".to_owned()),
        }
    }
    let size = u32::from_le_bytes(header) as usize;
    if size > 8 * 1024 * 1024 {
        return Err("Слишком большой ответ Wayfire".to_owned());
    }
    let mut body = vec![0u8; size];
    stream
        .read_exact(&mut body)
        .map_err(|_| "Соединение с Wayfire прервано".to_owned())?;
    let text = String::from_utf8(body).map_err(|_| "Некорректный UTF-8 от Wayfire".to_owned())?;
    json::parse(&text).map(Some)
}

pub fn call(method: &str, data: Option<Value>) -> Result<Value, String> {
    let mut stream = wayfire_socket().map_err(|e| e.to_string())?;
    send_message(&mut stream, method, data.unwrap_or_else(|| Value::Object(Vec::new())))
        .map_err(|e| e.to_string())?;
    receive_message(&mut stream)
}

// --- Wayfire INI configuration (replaces plume_wayfire.py) ---

#[derive(Clone, Debug)]
pub struct IniDoc {
    sections: Vec<(String, Vec<(String, String)>)>,
}

impl IniDoc {
    pub fn parse(text: &str) -> Self {
        let mut sections: Vec<(String, Vec<(String, String)>)> = Vec::new();
        let mut current: Option<usize> = None;
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                let name = line[1..line.len() - 1].trim().to_owned();
                if let Some(idx) = sections.iter().position(|(s, _)| s == &name) {
                    current = Some(idx);
                } else {
                    sections.push((name, Vec::new()));
                    current = Some(sections.len() - 1);
                }
            } else if let Some((k, v)) = raw_line.split_once('=')
                && let Some(idx) = current
            {
                let entries = &mut sections[idx].1;
                let key = k.trim().to_owned();
                let val = v.trim().to_owned();
                if let Some((_, slot)) = entries.iter_mut().find(|(ek, _)| ek == &key) {
                    *slot = val;
                } else {
                    entries.push((key, val));
                }
            }
        }
        Self { sections }
    }

    pub fn has_section(&self, name: &str) -> bool {
        self.sections.iter().any(|(s, _)| s == name)
    }

    pub fn remove_section(&mut self, name: &str) {
        self.sections.retain(|(s, _)| s != name);
    }

    pub fn remove_sections_with_prefix(&mut self, prefix: &str) {
        self.sections.retain(|(s, _)| !s.starts_with(prefix));
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.sections
            .iter()
            .find(|(s, _)| s == section)?
            .1
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn set(&mut self, section: &str, key: &str, value: impl Into<String>) {
        let value = value.into();
        if let Some((_, entries)) = self.sections.iter_mut().find(|(s, _)| s == section) {
            if let Some((_, slot)) = entries.iter_mut().find(|(k, _)| k == key) {
                *slot = value;
            } else {
                entries.push((key.to_owned(), value));
            }
        } else {
            self.sections
                .push((section.to_owned(), vec![(key.to_owned(), value)]));
        }
    }

    pub fn section_items(&self, section: &str) -> &[(String, String)] {
        self.sections
            .iter()
            .find(|(s, _)| s == section)
            .map(|(_, items)| items.as_slice())
            .unwrap_or(&[])
    }

    pub fn serialize(&self) -> String {
        let mut out = String::new();
        for (i, (section, entries)) in self.sections.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push('[');
            out.push_str(section);
            out.push_str("]\n");
            for (k, v) in entries {
                out.push_str(k);
                out.push_str(" = ");
                out.push_str(v);
                out.push('\n');
            }
        }
        out
    }
}

fn format_number(value: Option<&str>, default: f64, low: f64, high: f64) -> String {
    let parsed = value
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite());
    let num = match parsed {
        Some(v) => (v.clamp(low, high) * 10000.0).round() / 10000.0,
        None => default,
    };
    let s = format!("{num}");
    if s.contains('.') {
        s
    } else {
        format!("{s}.0")
    }
}

fn is_ascii_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn valid_layouts(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() > 4 {
        return false;
    }
    parts
        .iter()
        .all(|p| !p.is_empty() && p.bytes().all(|b| is_ascii_word(b) || b == b'-'))
}

fn valid_options(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    s.split(',')
        .all(|p| !p.is_empty() && p.bytes().all(|b| is_ascii_word(b) || b == b':' || b == b'-'))
}

fn valid_cursor_theme(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '+' | ' ' | '-'))
}

pub fn parse_env_text(content: &str) -> HashMap<String, String> {
    let mut values = HashMap::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let line = line.strip_prefix("export ").map(str::trim_start).unwrap_or(line);
        let Some((key, rest)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let rest = rest.trim();
        let val = if let Some(after_q) = rest.strip_prefix('"') {
            after_q.split('"').next().unwrap_or("")
        } else if let Some(after_q) = rest.strip_prefix('\'') {
            after_q.split('\'').next().unwrap_or("")
        } else {
            rest.split('#').next().unwrap_or("").trim()
        };
        values.insert(key.to_owned(), val.to_owned());
    }
    values
}

fn parse_env_file(path: &Path) -> HashMap<String, String> {
    let Ok(content) = fs::read_to_string(path) else {
        return HashMap::new();
    };
    parse_env_text(&content)
}

pub fn keyboard_settings() -> (String, String) {
    let defaults = parse_env_file(Path::new("/etc/environment"));
    let custom = parse_env_file(&config_dir().join("keyboard.env"));
    let get = |name: &str| -> String {
        let raw = custom
            .get(name)
            .filter(|v| !v.is_empty())
            .or_else(|| defaults.get(name))
            .map(String::as_str)
            .unwrap_or("");
        raw.trim_matches(['"', '\'']).replace(' ', "")
    };
    let mut layouts = get("XKB_DEFAULT_LAYOUT");
    let mut options = get("XKB_DEFAULT_OPTIONS");
    if !valid_layouts(&layouts) {
        layouts = "us,ru".to_owned();
    }
    if !valid_options(&options) {
        options = "grp:alt_shift_toggle".to_owned();
    }
    (layouts, options)
}

fn input_options() -> (Vec<(String, String)>, bool) {
    let mouse = preferences("mouse.ini");
    let access = preferences("accessibility.ini");
    let (layouts, options) = keyboard_settings();
    let mut theme = env::var("XCURSOR_THEME").unwrap_or_else(|_| "default".to_owned());
    if !valid_cursor_theme(&theme) {
        theme = "default".to_owned();
    }
    let cursor = access
        .get("cursor_size")
        .filter(|s| {
            s.len() == 2
                && s.bytes().all(|b| b.is_ascii_digit())
                && s.parse::<u32>().is_ok_and(|n| (16..=64).contains(&n))
        })
        .cloned()
        .unwrap_or_else(|| "24".to_owned());

    let mut values = vec![
        ("xkb_layout".to_owned(), layouts),
        ("xkb_options".to_owned(), options),
        ("cursor_theme".to_owned(), theme),
        ("cursor_size".to_owned(), cursor),
    ];
    for device in ["mouse", "touchpad"] {
        let speed_key = format!("{device}_cursor_speed");
        let speed = format_number(mouse.get(&speed_key).map(String::as_str), 0.0, -1.0, 1.0);
        values.push((speed_key, speed));
        let scroll_key = format!("{device}_scroll_speed");
        let scroll = format_number(mouse.get(&scroll_key).map(String::as_str), 1.0, 0.1, 3.0);
        values.push((scroll_key, scroll));
    }
    for (key, default) in [
        ("natural_scroll", "false"),
        ("tap_to_click", "true"),
        ("disable_touchpad_while_typing", "true"),
    ] {
        let val = mouse
            .get(key)
            .filter(|v| *v == "true" || *v == "false")
            .map(String::as_str)
            .unwrap_or(default);
        values.push((key.to_owned(), val.to_owned()));
    }
    let reduced = access.get("reduce_motion").is_some_and(|v| v == "true");
    (values, reduced)
}

fn has_plumedecor(config: &IniDoc) -> bool {
    config
        .get("core", "plugins")
        .is_some_and(|p| p.split_whitespace().any(|tok| tok == "plumedecor"))
}

fn set_animation_options(config: &mut IniDoc, spec: &crate::style::StyleSpec, reduced: bool) {
    let plumedecor = has_plumedecor(config);
    for (section, key, val) in crate::style::wayfire_animation_options(spec, reduced) {
        let effective = if !plumedecor && val.starts_with("plume-") {
            if reduced { "none" } else { "zoom" }
        } else {
            val
        };
        config.set(section, key, effective);
    }
}

fn wayfire_color(hex: &str, section: &str) -> String {
    let bytes = hex.as_bytes();
    let valid = bytes.len() == 7
        && bytes[0] == b'#'
        && bytes[1..].iter().all(u8::is_ascii_hexdigit);
    let safe_hex = if valid { hex } else { "#16181c" };
    if section == "gtkdecor" {
        return format!("{safe_hex}ff");
    }
    let comp = |idx: usize| -> f64 {
        u8::from_str_radix(&safe_hex[idx..idx + 2], 16).unwrap_or(0) as f64 / 255.0
    };
    format!(
        "{:.3} {:.3} {:.3} 1.000",
        comp(1),
        comp(3),
        comp(5)
    )
}

fn set_appearance(config: &mut IniDoc, palette: &HashMap<String, String>) {
    let base = palette.get("base").map(String::as_str).unwrap_or("#16181c");
    let bg = palette.get("bg").map(String::as_str).unwrap_or("#1c1e22");
    let fg = palette.get("fg").map(String::as_str).unwrap_or("#f1f2f4");
    let border = palette.get("border").map(String::as_str).unwrap_or("#383c43");
    let family = palette
        .get("family")
        .map(String::as_str)
        .unwrap_or("Adwaita Sans");
    let pixels = palette.get("pixels").map(String::as_str).unwrap_or("14");
    let style_id = crate::style::normalize_style(palette.get("style").map(String::as_str));
    let spec = crate::style::style_spec(style_id);

    config.set("core", "background_color", wayfire_color(base, "core"));
    config.set("scale", "title_font_size", pixels);

    // Toggle Wayfire blur plugin dynamically based on active design language.
    if let Some(plugins_raw) = config.get("core", "plugins").map(str::to_owned) {
        let mut plugins: Vec<&str> = plugins_raw
            .split_whitespace()
            .filter(|p| *p != "blur")
            .collect();
        if spec.blur_enabled {
            let insert_at = plugins
                .iter()
                .position(|p| *p == "plumedecor" || *p == "decoration" || *p == "gtkdecor")
                .map_or(plugins.len(), |i| i + 1);
            plugins.insert(insert_at, "blur");
        }
        config.set("core", "plugins", plugins.join(" "));
    }
    if spec.blur_enabled {
        for (k, v) in crate::style::wayfire_blur_options(spec) {
            config.set("blur", k, v);
        }
    }

    for section in ["plumedecor", "decoration", "gtkdecor"] {
        if !config.has_section(section) {
            continue;
        }
        config.set(section, "font", family);
        config.set(section, "font_color", wayfire_color(fg, section));
        config.set(section, "active_color", wayfire_color(bg, section));
        config.set(section, "inactive_color", wayfire_color(base, section));
        if section == "plumedecor" {
            config.set(section, "font_size", pixels);
            config.set(section, "border_color", wayfire_color(border, section));
            for (k, v) in crate::style::wayfire_decor_style_options(spec) {
                config.set(section, k, v);
            }
        }
    }

    // Apply style-specific Wayfire motion language (honoring reduce_motion accessibility setting).
    let reduced = preferences("accessibility.ini")
        .get("reduce_motion")
        .is_some_and(|v| v == "true");
    set_animation_options(config, spec, reduced);
}

fn format_output_scale(scale: f64) -> String {
    let rounded = (scale * 10000.0).round() / 10000.0;
    let s = format!("{rounded}");
    if s.contains('.') {
        s
    } else {
        format!("{s}.0")
    }
}

type RandrOutput = (String, Vec<(String, String)>);

fn parse_randr_outputs(raw: &str) -> Option<Vec<RandrOutput>> {
    const TRANSFORMS: &[&str] = &[
        "normal",
        "90",
        "180",
        "270",
        "flipped",
        "flipped-90",
        "flipped-180",
        "flipped-270",
    ];
    let parsed = json::parse(raw).ok()?;
    let list = parsed.as_array()?;
    let mut out = Vec::new();
    for item in list {
        let Some(name) = item.get("name").and_then(Value::as_str) else {
            continue;
        };
        if name.is_empty() || name.contains(['\r', '\n', '[', ']']) {
            continue;
        }
        let section = format!("output:{name}");
        let enabled = item
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !enabled {
            out.push((section, vec![("mode".to_owned(), "off".to_owned())]));
            continue;
        }
        let mut entries = Vec::new();
        if let Some(modes) = item.get("modes").and_then(Value::as_array)
            && let Some(cur) = modes
                .iter()
                .find(|m| m.get("current").and_then(Value::as_bool) == Some(true))
            && let (Some(w), Some(h)) = (
                cur.get("width")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite() && *v > 0.0 && *v <= 65535.0),
                cur.get("height")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite() && *v > 0.0 && *v <= 65535.0),
            )
        {
            let refresh = cur
                .get("refresh")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite() && *v >= 0.0 && *v <= 1000.0)
                .unwrap_or(0.0);
            let mhz = (refresh * 1000.0).round() as i64;
            let mode = if mhz > 0 {
                format!("{}x{}@{mhz}", w.round() as i64, h.round() as i64)
            } else {
                format!("{}x{}", w.round() as i64, h.round() as i64)
            };
            entries.push(("mode".to_owned(), mode));
        }
        if let Some(pos) = item.get("position")
            && let (Some(x), Some(y)) = (
                pos.get("x").and_then(Value::as_f64).filter(|v| v.is_finite()),
                pos.get("y").and_then(Value::as_f64).filter(|v| v.is_finite()),
            )
        {
            entries.push((
                "position".to_owned(),
                format!("{},{}", x.round() as i64, y.round() as i64),
            ));
        }
        if let Some(scale) = item
            .get("scale")
            .and_then(Value::as_f64)
            .filter(|s| s.is_finite() && *s > 0.0)
        {
            entries.push(("scale".to_owned(), format_output_scale(scale)));
        }
        if let Some(transform) = item
            .get("transform")
            .and_then(Value::as_str)
            .filter(|t| TRANSFORMS.contains(t))
        {
            entries.push(("transform".to_owned(), transform.to_owned()));
        }
        if let Some(vrr) = item.get("adaptive_sync").and_then(Value::as_bool) {
            entries.push(("vrr".to_owned(), if vrr { "true" } else { "false" }.to_owned()));
        }
        if !entries.is_empty() {
            out.push((section, entries));
        }
    }
    (!out.is_empty()).then_some(out)
}

fn read_randr_json() -> Option<String> {
    let mut cmd = Command::new("wlr-randr");
    cmd.arg("--json").env("LC_ALL", "C");
    let output = run_command_timeout(&mut cmd, Duration::from_secs(2), false).ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

/// Preserve live monitor settings when rewriting `wayfire.ini`, because
/// Wayfire re-applies `[output:*]` defaults on every config reload.
fn sync_outputs_from_randr(config: &mut IniDoc) {
    let has_session = env::var("WAYFIRE_SOCKET").is_ok_and(|s| !s.is_empty())
        && env::var("WAYLAND_DISPLAY").is_ok_and(|s| !s.is_empty());
    if !has_session {
        return;
    }
    let Some(raw) = read_randr_json() else {
        return;
    };
    let Some(outputs) = parse_randr_outputs(&raw) else {
        return;
    };
    config.remove_sections_with_prefix("output:");
    for (section, entries) in outputs {
        for (key, value) in entries {
            config.set(&section, &key, value);
        }
    }
}

fn proc_is_alive_gammastep(pid: u32, uid: u32) -> bool {
    let dir = PathBuf::from(format!("/proc/{pid}"));
    if fs::metadata(&dir).ok().is_none_or(|m| m.uid() != uid) {
        return false;
    }
    let Ok(comm) = fs::read_to_string(dir.join("comm")) else {
        return false;
    };
    if comm.trim() != "gammastep" {
        return false;
    }
    if let Ok(stat) = fs::read_to_string(dir.join("stat"))
        && let Some((_, rest)) = stat.rsplit_once(')')
        && rest.trim_start().starts_with('Z')
    {
        return false;
    }
    true
}

/// Stop all running `gammastep` processes owned by the current user.
/// On Wayland, both `gammastep -P -O <temp>` and `gammastep -x` stay resident;
/// terminating the client lets the compositor release `zwlr_gamma_control_v1`
/// and restore the neutral 6500K gamma ramp.
pub fn stop_gammastep() {
    let my_uid = rustix::process::getuid().as_raw();
    let self_pid = std::process::id();
    let Ok(entries) = fs::read_dir("/proc") else {
        return;
    };
    let mut pids = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(text) = name.to_str() else {
            continue;
        };
        if !text.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(pid) = text.parse::<u32>() else {
            continue;
        };
        if pid <= 1 || pid == self_pid || !proc_is_alive_gammastep(pid, my_uid) {
            continue;
        }
        if let Some(rpid) = rustix::process::Pid::from_raw(pid as i32) {
            let _ = rustix::process::kill_process(rpid, rustix::process::Signal::TERM);
            pids.push(pid);
        }
    }
    if pids.is_empty() {
        return;
    }
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline {
        pids.retain(|&pid| proc_is_alive_gammastep(pid, my_uid));
        if pids.is_empty() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    for &pid in &pids {
        if let Some(rpid) = rustix::process::Pid::from_raw(pid as i32) {
            let _ = rustix::process::kill_process(rpid, rustix::process::Signal::KILL);
        }
    }
    let kill_deadline = Instant::now() + Duration::from_millis(200);
    while Instant::now() < kill_deadline {
        pids.retain(|&pid| proc_is_alive_gammastep(pid, my_uid));
        if pids.is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

pub fn configure_wayfire(
    rt: &Path,
    appearance: Option<&HashMap<String, String>>,
    update_input: bool,
    update_windows: bool,
) -> io::Result<()> {
    let path = rt.join("wayfire/wayfire.ini");
    let template_raw = fs::read_to_string(root_dir().join("config/wayfire/wayfire.ini"))?;
    let template = IniDoc::parse(&template_raw);
    let initial = !path.exists();
    let mut config = if initial {
        let mut cfg = template.clone();
        let decorator = env::var("PLUME_DECORATOR").unwrap_or_else(|_| "plumedecor".to_owned());
        if (decorator == "decoration" || decorator == "gtkdecor")
            && let Some(plugins) = cfg.get("core", "plugins").map(str::to_owned)
        {
            cfg.set("core", "plugins", plugins.replace("plumedecor", &decorator));
        }
        if decorator == "decoration" {
            cfg.set("core", "preferred_decoration_mode", "client");
        }
        if decorator != "gtkdecor" {
            cfg.remove_section("gtkdecor");
        }
        cfg
    } else {
        IniDoc::parse(&fs::read_to_string(&path)?)
    };

    if initial || update_input {
        let (inputs, reduced) = input_options();
        for (k, v) in inputs {
            config.set("input", &k, v);
        }
        let theme_style = preferences("theme.ini")
            .get("style")
            .cloned()
            .unwrap_or_default();
        let spec = crate::style::style_spec(&theme_style);
        set_animation_options(&mut config, spec, reduced);
    }

    if let Some(palette) = appearance {
        set_appearance(&mut config, palette);
    }

    if (initial || update_windows) && config.has_section("plumedecor") {
        for (k, v) in window_options() {
            config.set("plumedecor", &k, v);
        }
    }
    if initial || update_windows {
        let grid_prefs = preferences("grid.ini");
        let grid_type = match grid_prefs.get("type").map(String::as_str) {
            Some("none") => "none",
            _ => "crossfade",
        };
        config.set("grid", "type", grid_type);
    }

    if !initial {
        sync_outputs_from_randr(&mut config);
    }

    let overrides = crate::keybindings::load_overrides();
    for def in crate::keybindings::SHORTCUTS {
        let binding = overrides
            .get(def.id)
            .map(String::as_str)
            .unwrap_or(def.default_binding);
        config.set(def.section, def.key, binding);
    }

    let _ = write_changed(&path, &config.serialize())?;
    Ok(())
}

/// Apply `~/.config/plume/keybindings.ini` (and defaults for removed entries) to live `wayfire.ini`.
pub fn apply_keybindings_live(rt: &Path) -> io::Result<()> {
    let path = rt.join("wayfire/wayfire.ini");
    if !path.is_file() {
        return Ok(());
    }
    let mut config = IniDoc::parse(&fs::read_to_string(&path)?);
    sync_outputs_from_randr(&mut config);
    let overrides = crate::keybindings::load_overrides();
    for def in crate::keybindings::SHORTCUTS {
        let binding = overrides
            .get(def.id)
            .map(String::as_str)
            .unwrap_or(def.default_binding);
        config.set(def.section, def.key, binding);
    }
    let _ = write_changed(&path, &config.serialize())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct ChunkedReader<'a> {
        data: &'a [u8],
        pos: usize,
    }

    impl<'a> Read for ChunkedReader<'a> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let rem = &self.data[self.pos..];
            let n = rem.len().min(buf.len()).min(2);
            buf[..n].copy_from_slice(&rem[..n]);
            self.pos += n;
            Ok(n)
        }
    }

    #[test]
    fn fragmented_and_invalid_frames() {
        let body = br#"{"event":"wset-workspace-changed"}"#;
        let mut wire = Vec::new();
        wire.extend_from_slice(&(body.len() as u32).to_le_bytes());
        wire.extend_from_slice(body);
        let mut r = ChunkedReader {
            data: &wire,
            pos: 0,
        };
        let msg = receive_message(&mut r).unwrap();
        assert_eq!(
            msg.get("event").and_then(Value::as_str),
            Some("wset-workspace-changed")
        );

        let mut short = Vec::new();
        short.extend_from_slice(&10u32.to_le_bytes());
        short.extend_from_slice(b"{}");
        assert!(receive_message(&mut Cursor::new(short)).is_err());

        let huge = (1u32 << 31).to_le_bytes();
        assert!(receive_message(&mut Cursor::new(huge)).is_err());
    }

    #[test]
    fn parse_randr_outputs_maps_active_and_disabled_outputs() {
        let sample = r#"[
          {"name":"DP-1","enabled":true,"scale":1.5,"position":{"x":0,"y":0},
           "transform":"90","adaptive_sync":true,
           "modes":[{"width":2560,"height":1440,"refresh":143.998,"current":true},
                    {"width":1920,"height":1080,"refresh":60.0,"current":false}]},
          {"name":"HDMI-A-1","enabled":false,"scale":1.0,"position":{"x":0,"y":0},
           "transform":"normal","modes":[]}
        ]"#;
        let parsed = parse_randr_outputs(sample).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0, "output:DP-1");
        assert!(parsed[0].1.contains(&("mode".into(), "2560x1440@143998".into())));
        assert!(parsed[0].1.contains(&("position".into(), "0,0".into())));
        assert!(parsed[0].1.contains(&("scale".into(), "1.5".into())));
        assert!(parsed[0].1.contains(&("transform".into(), "90".into())));
        assert!(parsed[0].1.contains(&("vrr".into(), "true".into())));
        assert_eq!(parsed[1], ("output:HDMI-A-1".into(), vec![("mode".into(), "off".into())]));

        let mut doc = IniDoc::parse("[core]\nvwidth = 5\n\n[output:OLD]\nmode = off\n");
        doc.remove_sections_with_prefix("output:");
        assert!(doc.has_section("core"));
        assert!(!doc.has_section("output:OLD"));
    }

    #[test]
    fn render_logo_variants_for_dark_and_light_modes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        assert_eq!(normalize_panel_logo(None), "mono");
        assert_eq!(normalize_panel_logo(Some("unknown")), "mono");
        assert_eq!(normalize_panel_logo(Some("graphite-emerald")), "graphite-emerald");

        let mono_dark = render_logo_svg_from(root, "mono", "dark").unwrap();
        assert!(mono_dark.contains("fill=\"#f1f2f4\""));
        assert!(!mono_dark.contains("#8f9fb5"));

        let mono_light = render_logo_svg_from(root, "mono", "light").unwrap();
        assert!(mono_light.contains("fill=\"#1c212b\""));
        assert!(!mono_light.contains("#f1f2f4"));

        for mode in ["dark", "light"] {
            let ge = render_logo_svg_from(root, "graphite-emerald", mode).unwrap();
            assert!(ge.contains("id=\"stem\" fill=\"#2f7fe6\""));
            assert!(ge.contains("id=\"bowl\" fill=\"#22b573\""));

            let cb = render_logo_svg_from(root, "classic-blue", mode).unwrap();
            assert!(cb.contains("id=\"stem\" fill=\"#496b9e\""));
            assert!(cb.contains("id=\"bowl\" fill=\"#a1b9dc\""));

            let cg = render_logo_svg_from(root, "classic-graphite", mode).unwrap();
            assert!(cg.contains("id=\"stem\" fill=\"#536075\""));
            assert!(cg.contains("id=\"bowl\" fill=\"#b4bfcf\""));
        }

        let legacy_dark = render_logo_svg_from(root, "legacy", "dark").unwrap();
        assert!(legacy_dark.contains("linearGradient"));
        assert!(legacy_dark.contains("#c6cdd8"));

        let legacy_light = render_logo_svg_from(root, "legacy", "light").unwrap();
        assert!(legacy_light.contains("linearGradient"));
        assert!(legacy_light.contains("#1c212b"));
        assert!(!legacy_light.contains("#c6cdd8"));

        assert_eq!(normalize_panel_logo(Some("ouvert")), "ouvert");
        assert_eq!(
            builtin_raster_logo_path_from(root, "ouvert"),
            Some(root.join("assets/ouvert-logo.png"))
        );
        assert!(builtin_raster_logo_path_from(root, "mono").is_none());

        assert_eq!(normalize_panel_logo(Some("custom")), "custom");
        assert!(valid_custom_logo_path(None).is_none());
        assert!(valid_custom_logo_path(Some("relative.png")).is_none());
        assert!(valid_custom_logo_path(Some("/tmp/nonexistent-plume-logo.png")).is_none());
        let svg_asset = root.join("assets/plume-logo-clean.svg");
        assert_eq!(
            valid_custom_logo_path(Some(&svg_asset.to_string_lossy())),
            Some(svg_asset)
        );
        let non_image = root.join("AGENTS.md");
        assert!(valid_custom_logo_path(Some(&non_image.to_string_lossy())).is_none());
    }

    #[test]
    fn window_options_validates_and_clamps() {
        let mut map = HashMap::new();
        map.insert("active_opacity".into(), "5".into());
        map.insert("inactive_opacity".into(), "150".into());
        map.insert("shape".into(), "custom".into());
        map.insert("corner_radius".into(), "99".into());
        map.insert("shape_mask".into(), "relative.png".into());
        map.insert("shape_mask_rev".into(), "-3".into());
        let opts: HashMap<String, String> = window_options_from(&map).into_iter().collect();
        assert_eq!(opts["active_opacity"], "20");
        assert_eq!(opts["inactive_opacity"], "100");
        assert_eq!(opts["window_shape"], "rounded");
        assert_eq!(opts["corner_radius"], "48");
        assert_eq!(opts["shape_mask"], "");
        assert_eq!(opts["shape_mask_rev"], "0");

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let png = root.join("assets/ouvert-logo.png");
        map.insert("shape".into(), "custom".into());
        map.insert("shape_mask".into(), png.to_string_lossy().into_owned());
        map.insert("shape_mask_rev".into(), "7".into());
        let opts2: HashMap<String, String> = window_options_from(&map).into_iter().collect();
        assert_eq!(opts2["window_shape"], "custom");
        assert_eq!(opts2["shape_mask"], png.to_string_lossy().as_ref());
        assert_eq!(opts2["shape_mask_rev"], "7");

        map.insert("shape".into(), "sharp".into());
        let opts3: HashMap<String, String> = window_options_from(&map).into_iter().collect();
        assert_eq!(opts3["window_shape"], "sharp");
    }

    #[test]
    fn replace_svg_hex_colors_preserves_entities_and_fragments() {
        let input = r##"<svg><text>&#123; &#x20;</text><use href="#abc" src='#def'/><path fill="url(#123)" stroke="#fff" color="#112233"/></svg>"##;
        let out = replace_svg_hex_colors(input, "#00ff00");
        assert!(out.contains("&#123;"));
        assert!(out.contains("&#x20;"));
        assert!(out.contains("href=\"#abc\""));
        assert!(out.contains("src='#def'"));
        assert!(out.contains("url(#123)"));
        assert!(out.contains("stroke=\"#00ff00\""));
        assert!(out.contains("color=\"#00ff00\""));
    }
}
