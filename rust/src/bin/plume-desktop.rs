#![forbid(unsafe_code)]

use gtk::{Align, ContentFit, Orientation, gdk, gio, glib, pango, prelude::*};
use plume::{
    PanelEdge,
    json::Value,
    wallpaper::{WallpaperConfig, WallpaperKind},
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    ffi::{CStr, CString, OsString},
    fs,
    io::{Read, Write},
    os::unix::{ffi::OsStringExt, fs::{OpenOptionsExt, PermissionsExt}},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

const CELL_W: i32 = 112;
const CELL_H: i32 = 104;
const ICON_W: i32 = 104;
const ICON_H: i32 = 96;
const DRAG_THRESHOLD: f64 = 6.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
struct GridCell {
    col: i32,
    row: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct GridMetrics {
    left: i32,
    top: i32,
    cols: i32,
    rows: i32,
}

impl GridMetrics {
    fn from_bounds(width: i32, height: i32, top: i32, bottom: i32, left: i32) -> Self {
        let avail_w = (width - left - 12).max(CELL_W);
        let avail_h = (height - top - bottom).max(CELL_H);
        Self {
            left,
            top,
            cols: (avail_w / CELL_W).max(1),
            rows: (avail_h / CELL_H).max(1),
        }
    }

    fn cell_to_pixel(self, cell: GridCell) -> (f64, f64) {
        (
            f64::from(self.left + cell.col * CELL_W),
            f64::from(self.top + cell.row * CELL_H),
        )
    }

    fn pixel_to_cell(self, x: f64, y: f64) -> GridCell {
        let col = (((x - f64::from(self.left)) / f64::from(CELL_W)).round() as i32)
            .clamp(0, self.cols - 1);
        let row = (((y - f64::from(self.top)) / f64::from(CELL_H)).round() as i32)
            .clamp(0, self.rows - 1);
        GridCell { col, row }
    }

    fn nearest_free_cell(self, desired: GridCell, occupied: &HashSet<GridCell>) -> GridCell {
        let desired = GridCell {
            col: desired.col.clamp(0, self.cols - 1),
            row: desired.row.clamp(0, self.rows - 1),
        };
        if !occupied.contains(&desired) {
            return desired;
        }
        let mut best: Option<(i32, i32, i32, GridCell)> = None;
        for col in 0..self.cols {
            for row in 0..self.rows {
                let candidate = GridCell { col, row };
                if occupied.contains(&candidate) {
                    continue;
                }
                let dc = col - desired.col;
                let dr = row - desired.row;
                let key = (dc * dc + dr * dr, col, row, candidate);
                if best.is_none_or(|cur| key.0 < cur.0 || (key.0 == cur.0 && (key.1, key.2) < (cur.1, cur.2))) {
                    best = Some(key);
                }
            }
        }
        best.map_or(desired, |b| b.3)
    }

    fn first_free_cell(self, occupied: &HashSet<GridCell>) -> GridCell {
        for col in 0..self.cols {
            for row in 0..self.rows {
                let cell = GridCell { col, row };
                if !occupied.contains(&cell) {
                    return cell;
                }
            }
        }
        GridCell { col: 0, row: 0 }
    }
}

fn valid_entry_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\0')
        && !name.contains('\n')
        && !name.contains('\r')
}

#[derive(Debug, Default, Eq, PartialEq)]
struct DesktopEntryMeta {
    name: Option<String>,
    icon: Option<String>,
    url: Option<String>,
    is_link: bool,
}

fn preferred_locale_keys() -> Vec<String> {
    let raw = std::env::var("LC_ALL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("LC_MESSAGES").ok().filter(|s| !s.is_empty()))
        .or_else(|| std::env::var("LANG").ok().filter(|s| !s.is_empty()))
        .unwrap_or_default();
    let base = raw.split('.').next().unwrap_or("").split('@').next().unwrap_or("");
    let mut keys = Vec::new();
    if !base.is_empty() && base != "C" && base != "POSIX" {
        keys.push(format!("Name[{base}]"));
        if let Some((lang, _)) = base.split_once('_')
            && !lang.is_empty()
        {
            keys.push(format!("Name[{lang}]"));
        }
    }
    keys
}

fn parse_desktop_entry_meta(content: &str) -> DesktopEntryMeta {
    let locale_keys = preferred_locale_keys();
    parse_desktop_entry_meta_with_keys(content, &locale_keys)
}

fn parse_desktop_entry_meta_with_keys(content: &str, locale_keys: &[String]) -> DesktopEntryMeta {
    let mut meta = DesktopEntryMeta::default();
    let mut in_main = false;
    let mut best_loc: Option<(usize, String)> = None;
    let mut any_loc: Option<String> = None;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_main = trimmed == "[Desktop Entry]";
            continue;
        }
        if !in_main || trimmed.starts_with('#') {
            continue;
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if val.is_empty() {
            continue;
        }
        match key {
            "Type" => meta.is_link = val == "Link",
            "Name" => meta.name = Some(val.to_owned()),
            "Icon" => meta.icon = Some(val.to_owned()),
            "URL" => meta.url = Some(val.to_owned()),
            _ if key.starts_with("Name[") && key.ends_with(']') => {
                if let Some(rank) = locale_keys.iter().position(|lk| lk == key) {
                    if best_loc.as_ref().is_none_or(|(r, _)| rank < *r) {
                        best_loc = Some((rank, val.to_owned()));
                    }
                } else if any_loc.is_none() {
                    any_loc = Some(val.to_owned());
                }
            }
            _ => {}
        }
    }
    if let Some((_, loc)) = best_loc {
        meta.name = Some(loc);
    } else if meta.name.is_none() {
        meta.name = any_loc;
    }
    meta
}

fn update_desktop_entry_name(content: &str, new_name: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut in_main = false;
    let mut saw_main = false;
    let mut wrote_name = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_main && !wrote_name {
                out.push(format!("Name={new_name}"));
                wrote_name = true;
            }
            in_main = trimmed == "[Desktop Entry]";
            if in_main {
                saw_main = true;
            }
            out.push(line.to_owned());
            continue;
        }
        if in_main && let Some((k, _)) = trimmed.split_once('=') {
            let key = k.trim();
            if key == "Name" {
                if !wrote_name {
                    out.push(format!("Name={new_name}"));
                    wrote_name = true;
                }
                continue;
            }
            if key.starts_with("Name[") && key.ends_with(']') {
                continue;
            }
        }
        out.push(line.to_owned());
    }
    if !saw_main {
        return None;
    }
    if in_main && !wrote_name {
        out.push(format!("Name={new_name}"));
    }
    let mut text = out.join("\n");
    if content.ends_with('\n') || !text.is_empty() {
        text.push('\n');
    }
    Some(text)
}

fn unique_dest_path(dir: &Path, filename: &str) -> Option<PathBuf> {
    let candidate = dir.join(filename);
    if fs::symlink_metadata(&candidate).is_err() {
        return Some(candidate);
    }
    let path = Path::new(filename);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(filename);
    let ext = path.extension().and_then(|e| e.to_str());
    for i in 1..10000 {
        let name = match ext {
            Some(ext) => format!("{stem} ({i}).{ext}"),
            None => format!("{stem} ({i})"),
        };
        let next = dir.join(name);
        if fs::symlink_metadata(&next).is_err() {
            return Some(next);
        }
    }
    None
}

fn parse_clipboard_uris(text: &str, gnome_files: bool) -> (bool, Vec<gio::File>) {
    let mut lines = text.lines();
    let cut = if gnome_files {
        match lines.next().map(str::trim) {
            Some("cut") => true,
            Some("copy") => false,
            _ => return (false, Vec::new()),
        }
    } else {
        false
    };
    let files = lines
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#') && !line.contains('\0'))
        .map(gio::File::for_uri)
        .collect();
    (cut, files)
}

fn remove_entry_safely(path: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

fn is_desktop_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()) == Some("desktop")
        && fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode_bytes(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

fn trashinfo_original_path(content: &str) -> Option<PathBuf> {
    let mut in_section = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_section = trimmed == "[Trash Info]";
            continue;
        }
        if in_section
            && let Some(val) = trimmed.strip_prefix("Path=")
        {
            return Some(PathBuf::from(OsString::from_vec(percent_decode_bytes(val))));
        }
    }
    None
}

fn trash_dir() -> PathBuf {
    glib::user_data_dir().join("Trash")
}

fn snapshot_trash_info_names() -> HashSet<OsString> {
    let dir = trash_dir().join("info");
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name())
        .collect()
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct IconPlacement {
    monitor: Option<String>,
    cell: GridCell,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct OutputBounds {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl OutputBounds {
    fn from_rect(geom: gdk::Rectangle, canvas_w: i32, canvas_h: i32) -> Self {
        let w = if canvas_w > 0 {
            canvas_w
        } else {
            geom.width()
        };
        let h = if canvas_h > 0 {
            canvas_h
        } else {
            geom.height()
        };
        Self {
            x: f64::from(geom.x()),
            y: f64::from(geom.y()),
            w: f64::from(w.max(0)),
            h: f64::from(h.max(0)),
        }
    }

    fn contains(self, gx: f64, gy: f64) -> bool {
        self.w > 0.0
            && self.h > 0.0
            && gx >= self.x
            && gx < self.x + self.w
            && gy >= self.y
            && gy < self.y + self.h
    }

    fn distance_sq(self, gx: f64, gy: f64) -> f64 {
        let cx = gx.clamp(self.x, self.x + self.w);
        let cy = gy.clamp(self.y, self.y + self.h);
        let dx = gx - cx;
        let dy = gy - cy;
        dx * dx + dy * dy
    }

    fn intersects(self, rx: f64, ry: f64, rw: f64, rh: f64) -> bool {
        self.w > 0.0
            && self.h > 0.0
            && rx < self.x + self.w
            && rx + rw > self.x
            && ry < self.y + self.h
            && ry + rh > self.y
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ClippedMarquee {
    rect: SelectionRect,
    clip_left: bool,
    clip_right: bool,
    clip_top: bool,
    clip_bottom: bool,
}

fn clip_rect_to_output(global: SelectionRect, out: OutputBounds) -> Option<ClippedMarquee> {
    if out.w <= 0.0 || out.h <= 0.0 || global.w <= 0.0 || global.h <= 0.0 {
        return None;
    }
    let lx0 = global.x - out.x;
    let ly0 = global.y - out.y;
    let lx1 = lx0 + global.w;
    let ly1 = ly0 + global.h;
    if lx1 <= 0.0 || ly1 <= 0.0 || lx0 >= out.w || ly0 >= out.h {
        return None;
    }
    let x0 = lx0.max(0.0);
    let y0 = ly0.max(0.0);
    let x1 = lx1.min(out.w);
    let y1 = ly1.min(out.h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(ClippedMarquee {
        rect: SelectionRect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        },
        clip_left: lx0 < 0.0,
        clip_right: lx1 > out.w,
        clip_top: ly0 < 0.0,
        clip_bottom: ly1 > out.h,
    })
}

fn choose_target_output_idx(bounds: &[OutputBounds], gx: f64, gy: f64) -> Option<usize> {
    if bounds.is_empty() {
        return None;
    }
    if let Some(idx) = bounds.iter().position(|b| b.contains(gx, gy)) {
        return Some(idx);
    }
    bounds
        .iter()
        .enumerate()
        .filter(|(_, b)| b.w > 0.0 && b.h > 0.0)
        .min_by(|(_, a), (_, b)| a.distance_sq(gx, gy).total_cmp(&b.distance_sq(gx, gy)))
        .map(|(idx, _)| idx)
        .or(Some(0))
}

fn resolve_output_idx(
    outputs: &[(Option<String>, OutputBounds)],
    placement: Option<&IconPlacement>,
) -> usize {
    if let Some(conn) = placement.and_then(|p| p.monitor.as_deref())
        && let Some(idx) = outputs
            .iter()
            .position(|(c, _)| c.as_deref() == Some(conn))
    {
        return idx;
    }
    0
}

fn valid_monitor_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['\0', '\n', '\r', '='])
}

fn find_new_trash_item(
    before: &HashSet<OsString>,
    orig_path: &Path,
    key: String,
    placement: Option<IconPlacement>,
) -> Option<TrashedItem> {
    let base = trash_dir();
    let info_dir = base.join("info");
    let files_dir = base.join("files");
    for entry in fs::read_dir(&info_dir).ok()?.flatten() {
        let name = entry.file_name();
        if before.contains(&name) {
            continue;
        }
        let info_path = entry.path();
        let Ok(text) = fs::read_to_string(&info_path) else {
            continue;
        };
        if trashinfo_original_path(&text).as_deref() != Some(orig_path) {
            continue;
        }
        use std::os::unix::ffi::OsStrExt;
        let Some(stem) = name.as_bytes().strip_suffix(b".trashinfo") else {
            continue;
        };
        return Some(TrashedItem {
            trash_file: files_dir.join(std::ffi::OsStr::from_bytes(stem)),
            trash_info: info_path,
            orig_path: orig_path.to_path_buf(),
            key,
            placement,
        });
    }
    None
}

fn transfer_into_desktop(
    files: &[gio::File],
    is_move: bool,
) -> Result<Vec<(gio::File, gio::File)>, String> {
    let dir = desktop_dir().ok_or_else(|| "Папка рабочего стола не настроена.".to_owned())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let cancel = gio::Cancellable::new();
    let mut created = Vec::new();
    for source in files {
        let Some(base) = source.basename() else {
            continue;
        };
        let base_str = base.to_string_lossy();
        let src_path = source.path();
        let is_shortcut = src_path.as_deref().is_some_and(is_desktop_file);
        let dest_path = if is_move
            && source.parent().is_some_and(|p| {
                if p.equal(&gio::File::for_path(&dir)) {
                    return true;
                }
                if let (Some(pp), Ok(dc)) = (p.path(), fs::canonicalize(&dir))
                    && let Ok(pc) = fs::canonicalize(pp)
                {
                    return pc == dc;
                }
                false
            })
        {
            continue;
        } else {
            unique_dest_path(&dir, &base_str)
                .ok_or_else(|| "Не удалось подобрать свободное имя файла.".to_owned())?
        };
        let dest = gio::File::for_path(&dest_path);
        if is_shortcut && !is_move {
            let src = src_path.unwrap();
            let bytes = fs::read(&src).map_err(|e| e.to_string())?;
            let mut out = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o644)
                .open(&dest_path)
                .map_err(|e| e.to_string())?;
            out.write_all(&bytes).map_err(|e| e.to_string())?;
            let _ = out.sync_all();
        } else {
            plume::transfer_file(source, &dest, is_move, &cancel, |_, _| {})
                .map_err(|e| e.message().to_owned())?;
        }
        created.push((source.clone(), dest));
    }
    Ok(created)
}

fn drop_hint_path() -> PathBuf {
    glib::user_config_dir()
        .join("plume")
        .join("desktop-drop.ini")
}

fn parse_drop_hints(text: &str) -> Vec<(String, f64, f64, Option<String>)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((key, value)) = line.rsplit_once('=') else {
            continue;
        };
        let mut parts = value.splitn(3, ',');
        let (Some(xs), Some(ys)) = (parts.next(), parts.next()) else {
            continue;
        };
        let conn = parts
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if let (Ok(x), Ok(y)) = (xs.trim().parse::<f64>(), ys.trim().parse::<f64>())
            && x.is_finite()
            && y.is_finite()
            && x >= 0.0
            && y >= 0.0
        {
            out.push((key.to_owned(), x, y, conn));
        }
    }
    out
}

fn positions_path() -> PathBuf {
    glib::user_config_dir()
        .join("plume")
        .join("desktop-positions.ini")
}

fn parse_positions(text: &str) -> HashMap<String, IconPlacement> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((key, value)) = line.rsplit_once('=') else {
            continue;
        };
        let (coords, monitor) = match value.split_once('@') {
            Some((coords, mon)) => {
                let mon = mon.trim();
                let monitor = valid_monitor_name(mon).then(|| mon.to_owned());
                (coords, monitor)
            }
            None => (value, None),
        };
        let Some((c, r)) = coords.split_once(',') else {
            continue;
        };
        if let (Ok(col), Ok(row)) = (c.trim().parse::<i32>(), r.trim().parse::<i32>())
            && col >= 0
            && row >= 0
        {
            map.insert(
                key.to_owned(),
                IconPlacement {
                    monitor,
                    cell: GridCell { col, row },
                },
            );
        }
    }
    map
}

fn format_positions(map: &HashMap<String, IconPlacement>) -> String {
    let mut entries: Vec<(&String, &IconPlacement)> = map.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    let mut out = String::from("[Positions]\n");
    for (key, placement) in entries {
        match &placement.monitor {
            Some(conn) if valid_monitor_name(conn) => {
                out.push_str(&format!(
                    "{key}={},{}@{conn}\n",
                    placement.cell.col, placement.cell.row
                ));
            }
            _ => {
                out.push_str(&format!(
                    "{key}={},{}\n",
                    placement.cell.col, placement.cell.row
                ));
            }
        }
    }
    out
}

fn load_positions() -> HashMap<String, IconPlacement> {
    fs::read_to_string(positions_path())
        .map(|text| parse_positions(&text))
        .unwrap_or_default()
}

fn save_positions(map: &HashMap<String, IconPlacement>) {
    let path = positions_path();
    if let Err(err) = plume::runtime::write_changed(&path, &format_positions(map)) {
        eprintln!("plume-desktop: positions: {err}");
    }
}

fn desktop_dir() -> Option<PathBuf> {
    glib::user_special_dir(glib::UserDirectory::Desktop)
        .filter(|dir| dir != &glib::home_dir())
}

fn open_entry(file: &gio::File, directory: bool) {
    let uri = file.uri();
    if directory {
        if let Ok(arg) = CString::new(uri.as_str()) {
            plume::start(c"plume-files", Some(&arg));
        }
        return;
    }
    if let Some(path) = file.path()
        && is_desktop_file(&path)
    {
        if let Some(app_info) = plume::desktop_app_from_path(&path)
            && app_info.launch(&[], gio::AppLaunchContext::NONE).is_ok()
        {
            return;
        }
        if let Ok(text) = fs::read_to_string(&path) {
            let meta = parse_desktop_entry_meta(&text);
            if meta.is_link
                && let Some(target_uri) = meta.url
            {
                let target = gio::File::for_uri(&target_uri);
                if target.is_native() {
                    if target.query_file_type(gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE)
                        == gio::FileType::Directory
                    {
                        if let Ok(arg) = CString::new(target_uri.as_str()) {
                            plume::start(c"plume-files", Some(&arg));
                        }
                        return;
                    }
                    gio::AppInfo::launch_default_for_uri_async(
                        &target_uri,
                        gio::AppLaunchContext::NONE,
                        gio::Cancellable::NONE,
                        |_| {},
                    );
                } else {
                    target.query_info_async(
                        "standard::type",
                        gio::FileQueryInfoFlags::NONE,
                        glib::Priority::DEFAULT,
                        gio::Cancellable::NONE,
                        move |res| {
                            if res.is_ok_and(|info| info.file_type() == gio::FileType::Directory) {
                                if let Ok(arg) = CString::new(target_uri.as_str()) {
                                    plume::start(c"plume-files", Some(&arg));
                                }
                            } else {
                                gio::AppInfo::launch_default_for_uri_async(
                                    &target_uri,
                                    gio::AppLaunchContext::NONE,
                                    gio::Cancellable::NONE,
                                    |_| {},
                                );
                            }
                        },
                    );
                }
                return;
            }
        }
    }
    gio::AppInfo::launch_default_for_uri_async(
        &uri,
        gio::AppLaunchContext::NONE,
        gio::Cancellable::NONE,
        |_| {},
    );
}

struct TrashedItem {
    trash_file: PathBuf,
    trash_info: PathBuf,
    orig_path: PathBuf,
    key: String,
    placement: Option<IconPlacement>,
}

enum UndoAction {
    MoveIcon {
        key: String,
        from: IconPlacement,
    },
    RestoreDesktopEntry {
        path: PathBuf,
        old_content: String,
    },
    RenamePath {
        old_path: PathBuf,
        new_path: PathBuf,
        old_key: String,
        old_placement: Option<IconPlacement>,
    },
    RemoveCreated {
        items: Vec<(PathBuf, String)>,
    },
    MoveBack {
        items: Vec<(PathBuf, PathBuf, String)>,
    },
    RestoreTrash {
        items: Vec<TrashedItem>,
    },
}

#[derive(Clone)]
struct IconEntry {
    key: String,
    name: String,
    icon: gio::Icon,
    file: gio::File,
    directory: bool,
    builtin: bool,
    desktop_entry: bool,
    symlink: bool,
    widget: gtk::Box,
    cell: GridCell,
    monitor: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SelectionRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl SelectionRect {
    fn from_points(x0: f64, y0: f64, x1: f64, y1: f64) -> Self {
        Self {
            x: x0.min(x1),
            y: y0.min(y1),
            w: (x1 - x0).abs(),
            h: (y1 - y0).abs(),
        }
    }

    fn intersects(self, rx: f64, ry: f64, rw: f64, rh: f64) -> bool {
        self.x < rx + rw && self.x + self.w > rx && self.y < ry + rh && self.y + self.h > ry
    }
}

enum GlobalDrag {
    Icon {
        key: String,
        name: String,
        icon: gio::Icon,
        source_monitor: Option<String>,
        source_cell: GridCell,
        origin_gx: f64,
        origin_gy: f64,
        pointer_offset_x: f64,
        pointer_offset_y: f64,
        dragging: bool,
    },
    Marquee {
        origin_gx: f64,
        origin_gy: f64,
        active: bool,
    },
}

fn icon_margins(edge: PanelEdge, scale_percent: i32) -> (i32, i32, i32) {
    let percent = scale_percent.clamp(75, 150);
    let top = match edge {
        PanelEdge::Top => 40 * percent / 100,
        PanelEdge::Bottom => 70,
        _ => 0,
    };
    let bottom = match edge {
        PanelEdge::Bottom => 40 * percent / 100,
        PanelEdge::Top => 70,
        _ => 0,
    };
    let left = match edge {
        PanelEdge::Left => 48 * percent / 100,
        PanelEdge::Right => 70,
        _ => 0,
    };
    (12 + top, 12 + bottom, 12 + left)
}

type FrameSlot = Arc<Mutex<Option<(Vec<u8>, u32, u32)>>>;

struct MediaPlayer {
    stop: Arc<AtomicBool>,
    child_pid: Arc<Mutex<Option<i32>>>,
}

impl MediaPlayer {
    fn stop_worker(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(mut guard) = self.child_pid.lock()
            && let Some(pid) = guard.take()
            && pid > 1
            && let Some(rpid) = rustix::process::Pid::from_raw(pid)
        {
            let _ = rustix::process::kill_process(rpid, rustix::process::Signal::KILL);
        }
    }
}

impl Drop for MediaPlayer {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

struct StreamSpec<'a> {
    path: &'a Path,
    cfg: &'a WallpaperConfig,
    out_w: u32,
    out_h: u32,
    hwaccel: Option<&'a str>,
    with_audio: bool,
    animated: bool,
    single_frame: bool,
}

fn spawn_ffmpeg_stream(spec: StreamSpec<'_>) -> Option<Child> {
    let StreamSpec {
        path,
        cfg,
        out_w,
        out_h,
        hwaccel,
        with_audio,
        animated,
        single_frame,
    } = spec;
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-nostdin"]);
    if let Some(hw) = hwaccel
        && hw != "none"
    {
        cmd.args(["-hwaccel", hw]);
    }
    let can_stream_loop = animated
        && !single_frame
        && cfg.loop_mode == "loop"
        && cfg.start_offset_secs <= 0.05
        && cfg.end_offset_secs <= 0.05;
    if can_stream_loop {
        cmd.args(["-stream_loop", "-1"]);
    }
    if animated && cfg.start_offset_secs > 0.05 {
        cmd.args(["-ss", &format!("{:.2}", cfg.start_offset_secs)]);
    }
    if path.to_string_lossy().contains(':') {
        let mut prefixed = std::ffi::OsString::from("file:");
        prefixed.push(path.as_os_str());
        cmd.arg("-i").arg(prefixed);
    } else {
        cmd.arg("-i").arg(path);
    }
    if animated && !single_frame && cfg.end_offset_secs > cfg.start_offset_secs {
        let dur = cfg.end_offset_secs - cfg.start_offset_secs;
        cmd.args(["-t", &format!("{dur:.2}")]);
    }
    let vf = cfg.build_video_filters(out_w, out_h, animated && !single_frame);
    if single_frame {
        cmd.args(["-frames:v", "1"]);
    }
    cmd.args(["-map", "0:v:0", "-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"]);
    if with_audio
        && let Some(af) = cfg.build_audio_filter()
    {
        cmd.args(["-map", "0:a:0?", "-af", &af, "-f", "pulse", "Plume Wallpaper"]);
    } else {
        cmd.arg("-an");
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

static NEXT_MEDIA_TARGET_ID: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static MEDIA_TARGETS: RefCell<HashMap<u64, std::rc::Weak<Desktop>>> = RefCell::new(HashMap::new());
}

fn start_media_player(
    desktop: &Rc<Desktop>,
    path: PathBuf,
    cfg: WallpaperConfig,
    kind: WallpaperKind,
    paused_mode: bool,
    generation: u64,
) -> MediaPlayer {
    let stop = Arc::new(AtomicBool::new(false));
    let child_pid = Arc::new(Mutex::new(None::<i32>));
    let frame_slot: FrameSlot = Arc::new(Mutex::new(None));
    let dirty = Arc::new(AtomicBool::new(false));
    let main_ctx = glib::MainContext::default();
    let target_id = NEXT_MEDIA_TARGET_ID.fetch_add(1, Ordering::Relaxed);
    MEDIA_TARGETS.with(|targets| {
        let mut map = targets.borrow_mut();
        map.retain(|_, w| w.strong_count() > 0);
        map.insert(target_id, Rc::downgrade(desktop));
    });

    let stop_w = stop.clone();
    let pid_w = child_pid.clone();
    let slot_w = frame_slot.clone();
    let dirty_w = dirty.clone();
    let single_frame = kind == WallpaperKind::StaticImage || paused_mode;
    let animated = kind.is_animated();

    std::thread::spawn(move || {
        let Some(info) = plume::wallpaper::probe_media(&path) else {
            return;
        };
        if stop_w.load(Ordering::Acquire) {
            return;
        }
        let (out_w, out_h) = cfg.scaled_dimensions(info.width, info.height);
        let frame_bytes = (out_w as usize).saturating_mul(out_h as usize).saturating_mul(4);
        if frame_bytes == 0 || frame_bytes > 64 * 1024 * 1024 {
            return;
        }
        let target_fps = if cfg.fps_limit > 0 {
            cfg.fps_limit.clamp(5, 120) as f64
        } else if info.fps > 0.5 {
            (info.fps * cfg.speed).clamp(1.0, 120.0)
        } else {
            24.0
        };
        let frame_interval = Duration::from_secs_f64(1.0 / target_fps);
        let mut try_hw: Option<String> = (cfg.hwaccel != "none").then(|| cfg.hwaccel.clone());
        let mut try_audio = animated && !single_frame && info.has_audio && cfg.build_audio_filter().is_some();

        loop {
            if stop_w.load(Ordering::Acquire) {
                break;
            }
            let Some(mut child) = spawn_ffmpeg_stream(StreamSpec {
                path: &path,
                cfg: &cfg,
                out_w,
                out_h,
                hwaccel: try_hw.as_deref(),
                with_audio: try_audio,
                animated,
                single_frame,
            }) else {
                if try_hw.is_some() {
                    try_hw = None;
                    continue;
                }
                if try_audio {
                    try_audio = false;
                    continue;
                }
                break;
            };
            let attempt_started = Instant::now();
            {
                let mut guard = pid_w.lock().unwrap_or_else(|e| e.into_inner());
                if stop_w.load(Ordering::Acquire) {
                    drop(guard);
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                *guard = Some(child.id() as i32);
            }
            let mut decoded_any = false;
            if let Some(mut stdout) = child.stdout.take() {
                let mut buf = vec![0u8; frame_bytes];
                let mut next_tick = Instant::now();
                loop {
                    if stop_w.load(Ordering::Acquire) {
                        break;
                    }
                    if stdout.read_exact(&mut buf).is_err() {
                        break;
                    }
                    decoded_any = true;
                    if let Ok(mut guard) = slot_w.lock() {
                        if let Some((old, _, _)) = guard.as_mut()
                            && old.len() == frame_bytes
                        {
                            std::mem::swap(&mut buf, old);
                        } else {
                            let ready_buf = std::mem::replace(&mut buf, vec![0u8; frame_bytes]);
                            *guard = Some((ready_buf, out_w, out_h));
                        }
                        if !dirty_w.swap(true, Ordering::AcqRel) {
                            let dirty_cb = dirty_w.clone();
                            let slot_cb = slot_w.clone();
                            main_ctx.invoke(move || {
                                dirty_cb.store(false, Ordering::Release);
                                let frame = slot_cb.lock().ok().and_then(|mut g| g.take());
                                let Some((bytes, w, h)) = frame else {
                                    return;
                                };
                                let Some(desktop) = MEDIA_TARGETS.with(|targets| {
                                    let mut map = targets.borrow_mut();
                                    let upgraded = map.get(&target_id).and_then(|w| w.upgrade());
                                    if upgraded
                                        .as_ref()
                                        .is_none_or(|d| d.media_gen.get() != generation)
                                    {
                                        map.remove(&target_id);
                                    }
                                    upgraded
                                }) else {
                                    return;
                                };
                                if desktop.media_gen.get() != generation {
                                    return;
                                }
                                let stride = (w as usize) * 4;
                                let tex = gdk::MemoryTexture::new(
                                    w as i32,
                                    h as i32,
                                    gdk::MemoryFormat::R8g8b8a8,
                                    &glib::Bytes::from_owned(bytes),
                                    stride,
                                );
                                desktop.background.replace(Some(tex.upcast::<gdk::Texture>()));
                                desktop.paint();
                            });
                        }
                    }
                    if single_frame {
                        break;
                    }
                    next_tick += frame_interval;
                    let now = Instant::now();
                    if next_tick > now {
                        std::thread::sleep(next_tick - now);
                    } else {
                        next_tick = now;
                    }
                }
            }
            // Clear PID under lock BEFORE reaping with wait() so stop_worker can never kill a reused PID.
            {
                let mut guard = pid_w.lock().unwrap_or_else(|e| e.into_inner());
                *guard = None;
            }
            let _ = child.kill();
            let _ = child.wait();

            if stop_w.load(Ordering::Acquire) {
                break;
            }
            if !decoded_any {
                if try_hw.is_some() {
                    try_hw = None;
                    continue;
                }
                if try_audio {
                    try_audio = false;
                    continue;
                }
                break;
            }
            if single_frame || cfg.loop_mode != "loop" {
                break;
            }
            if attempt_started.elapsed() < Duration::from_secs(1) {
                for _ in 0..10 {
                    if stop_w.load(Ordering::Acquire) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
        main_ctx.invoke(move || {
            MEDIA_TARGETS.with(|targets| {
                targets.borrow_mut().remove(&target_id);
            });
        });
    });

    MediaPlayer { stop, child_pid }
}

fn is_battery_discharging() -> bool {
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return false;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if fs::read_to_string(p.join("type"))
            .ok()
            .is_none_or(|t| t.trim() != "Battery")
        {
            continue;
        }
        if let Ok(st) = fs::read_to_string(p.join("status"))
            && st.trim() == "Discharging"
        {
            return true;
        }
    }
    false
}

fn has_window_state(check_fullscreen: bool, check_maximized: bool) -> bool {
    if !check_fullscreen && !check_maximized {
        return false;
    }
    let Ok(views) = plume::runtime::call("window-rules/list-views", None) else {
        return false;
    };
    let Some(list) = views.as_array() else {
        return false;
    };
    for v in list {
        if v.get("mapped").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        if v.get("minimized").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        if check_fullscreen && v.get("fullscreen").and_then(Value::as_bool) == Some(true) {
            return true;
        }
        if check_maximized && v.get("tiled-edges").and_then(Value::as_i64) == Some(15) {
            return true;
        }
    }
    false
}

fn decode_signature(path: &Path, cfg: &WallpaperConfig, paused: bool) -> String {
    format!(
        "{}|{}|{}|{:.2}|{}|{}|{}|{}|{:.2}|{:.2}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        path.display(),
        cfg.enabled,
        paused,
        cfg.speed,
        cfg.loop_mode,
        cfg.fps_limit,
        cfg.hwaccel,
        cfg.max_resolution,
        cfg.start_offset_secs,
        cfg.end_offset_secs,
        cfg.muted,
        cfg.volume,
        cfg.rotation,
        cfg.flip_h,
        cfg.flip_v,
        cfg.brightness,
        cfg.contrast,
        cfg.saturation,
        cfg.gamma,
        cfg.hue,
        cfg.blur,
        cfg.sharpen,
        cfg.vignette,
        cfg.grayscale,
        cfg.sepia,
        cfg.invert,
    )
}

fn content_fit_from_str(fit: &str) -> ContentFit {
    match fit {
        "contain" => ContentFit::Contain,
        "fill" => ContentFit::Fill,
        "none" => ContentFit::ScaleDown,
        _ => ContentFit::Cover,
    }
}

fn hex_to_rgba_css(hex: &str, opacity_pct: i64) -> String {
    if !plume::wallpaper::valid_hex(hex) {
        return format!("rgba(0, 0, 0, {:.3})", (opacity_pct.clamp(0, 100) as f64) / 100.0);
    }
    let r = u8::from_str_radix(&hex[1..3], 16).unwrap_or(0);
    let g = u8::from_str_radix(&hex[3..5], 16).unwrap_or(0);
    let b = u8::from_str_radix(&hex[5..7], 16).unwrap_or(0);
    format!("rgba({r}, {g}, {b}, {:.3})", (opacity_pct.clamp(0, 100) as f64) / 100.0)
}

struct Output {
    window: gtk::ApplicationWindow,
    monitor: gdk::Monitor,
    media_fixed: gtk::Fixed,
    picture: gtk::Picture,
    canvas: gtk::Fixed,
    overlay_layer: gtk::Fixed,
    marquee: gtk::Box,
    drag_preview: RefCell<Option<gtk::Box>>,
    popover: RefCell<Option<gtk::Popover>>,
    items: RefCell<Vec<IconEntry>>,
    pending_open: RefCell<Option<(gio::File, bool)>>,
    monitor_signals: RefCell<Vec<glib::SignalHandlerId>>,
}

impl Drop for Output {
    fn drop(&mut self) {
        for id in self.monitor_signals.borrow_mut().drain(..) {
            self.monitor.disconnect(id);
        }
        if let Some(preview) = self.drag_preview.take() {
            self.overlay_layer.remove(&preview);
        }
        if let Some(popover) = self.popover.take()
            && popover.parent().is_some()
        {
            popover.unparent();
        }
        self.window.destroy();
    }
}

impl Output {
    fn new(desktop: &Rc<Desktop>, monitor: &gdk::Monitor) -> Rc<Self> {
        let window = gtk::ApplicationWindow::new(&desktop.app);
        window.add_css_class("plume-desktop-bg");
        plume::desktop_layer_init(&window, monitor);

        let area = gtk::Overlay::new();
        area.set_overflow(gtk::Overflow::Hidden);
        window.set_child(Some(&area));
        let bg_base = gtk::Box::new(Orientation::Vertical, 0);
        bg_base.set_hexpand(true);
        bg_base.set_vexpand(true);
        area.set_child(Some(&bg_base));
        let media_fixed = gtk::Fixed::new();
        media_fixed.set_hexpand(true);
        media_fixed.set_vexpand(true);
        media_fixed.set_overflow(gtk::Overflow::Hidden);
        media_fixed.set_can_target(false);
        let picture = gtk::Picture::new();
        picture.set_can_shrink(true);
        picture.set_content_fit(ContentFit::Cover);
        media_fixed.put(&picture, 0.0, 0.0);
        area.add_overlay(&media_fixed);
        area.set_measure_overlay(&media_fixed, false);
        area.set_clip_overlay(&media_fixed, true);

        let effect_overlay = gtk::Box::new(Orientation::Vertical, 0);
        effect_overlay.add_css_class("desktop-effect-overlay");
        effect_overlay.set_hexpand(true);
        effect_overlay.set_vexpand(true);
        effect_overlay.set_can_target(false);
        area.add_overlay(&effect_overlay);

        let canvas = gtk::Fixed::new();
        canvas.set_hexpand(true);
        canvas.set_vexpand(true);
        canvas.set_overflow(gtk::Overflow::Hidden);
        area.add_overlay(&canvas);

        let overlay_layer = gtk::Fixed::new();
        overlay_layer.set_hexpand(true);
        overlay_layer.set_vexpand(true);
        overlay_layer.set_can_target(false);
        overlay_layer.set_overflow(gtk::Overflow::Hidden);
        let marquee = gtk::Box::new(Orientation::Vertical, 0);
        marquee.add_css_class("desktop-marquee");
        marquee.set_can_target(false);
        marquee.set_visible(false);
        overlay_layer.put(&marquee, 0.0, 0.0);
        area.add_overlay(&overlay_layer);

        let output = Rc::new(Self {
            window,
            monitor: monitor.clone(),
            media_fixed,
            picture,
            canvas,
            overlay_layer,
            marquee,
            drag_preview: RefCell::new(None),
            popover: RefCell::new(None),
            items: RefCell::new(Vec::new()),
            pending_open: RefCell::new(None),
            monitor_signals: RefCell::new(Vec::new()),
        });

        let sig_geom = monitor.connect_geometry_notify(glib::clone!(
            #[weak]
            desktop,
            move |_| {
                desktop.apply_framing();
                desktop.schedule_icons();
            }
        ));
        let sig_conn = monitor.connect_connector_notify(glib::clone!(
            #[weak]
            desktop,
            move |_| desktop.schedule_icons()
        ));
        let sig_scale = monitor.connect_notify_local(
            Some("scale"),
            glib::clone!(
                #[weak]
                desktop,
                move |_, _| desktop.schedule_icons()
            ),
        );
        output
            .monitor_signals
            .borrow_mut()
            .extend([sig_geom, sig_conn, sig_scale]);

        let right = gtk::GestureClick::new();
        right.set_button(3);
        right.set_propagation_phase(gtk::PropagationPhase::Capture);
        right.connect_pressed(glib::clone!(
            #[weak]
            output,
            #[weak]
            desktop,
            #[weak]
            area,
            move |gesture, presses, x, y| {
                if presses != 1 {
                    return;
                }
                if let Some((idx, _)) = output.hit_test(x, y) {
                    let entry = output.items.borrow()[idx].clone();
                    desktop.select_single(Some(&entry.key));
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    output.show_item_menu(&desktop, &area, x, y, entry);
                } else {
                    desktop.select_single(None);
                    output.show_menu(&desktop, &area, x, y);
                }
            }
        ));
        area.add_controller(right);

        let drop_target = gtk::DropTarget::new(
            gdk::FileList::static_type(),
            gdk::DragAction::COPY | gdk::DragAction::MOVE,
        );
        let chosen_action = Rc::new(Cell::new(gdk::DragAction::COPY));
        let action_motion = chosen_action.clone();
        drop_target.connect_motion(move |target, _, _| {
            let action = target
                .current_drop()
                .map(|drop| drop.actions())
                .map(|actions| {
                    if actions.contains(gdk::DragAction::MOVE)
                        && !actions.contains(gdk::DragAction::COPY)
                    {
                        gdk::DragAction::MOVE
                    } else {
                        gdk::DragAction::COPY
                    }
                })
                .unwrap_or(gdk::DragAction::COPY);
            action_motion.set(action);
            action
        });
        drop_target.connect_drop(glib::clone!(
            #[weak]
            output,
            #[weak]
            desktop,
            #[upgrade_or]
            false,
            move |target, value, x, y| {
                let Ok(file_list) = value.get::<gdk::FileList>() else {
                    return false;
                };
                let files = file_list.files();
                if files.is_empty() {
                    return false;
                }
                let is_move = chosen_action.get() == gdk::DragAction::MOVE
                    || target.current_drop().is_some_and(|drop| {
                        let a = drop.actions();
                        a.contains(gdk::DragAction::MOVE) && !a.contains(gdk::DragAction::COPY)
                    });
                let cell = output.metrics(desktop.margins.get()).pixel_to_cell(x, y);
                let placement = IconPlacement {
                    monitor: output.connector(),
                    cell,
                };
                desktop.handle_paste_or_drop(files, is_move, Some(placement));
                true
            }
        ));
        output.canvas.add_controller(drop_target);

        let click = gtk::GestureClick::new();
        click.set_button(1);
        click.connect_pressed(glib::clone!(
            #[weak]
            output,
            #[weak]
            desktop,
            move |_, n_press, x, y| {
                let hit = output.hit_test(x, y);
                match hit {
                    None => {
                        output.pending_open.replace(None);
                        desktop.select_keys(HashSet::new());
                    }
                    Some((idx, _)) => {
                        let (key, file, directory) = {
                            let items = output.items.borrow();
                            let item = &items[idx];
                            (item.key.clone(), item.file.clone(), item.directory)
                        };
                        desktop.select_single(Some(&key));
                        if n_press == 2 {
                            output.pending_open.replace(Some((file, directory)));
                        } else {
                            output.pending_open.replace(None);
                        }
                    }
                }
            }
        ));
        click.connect_released(glib::clone!(
            #[weak]
            output,
            move |_, _, _, _| {
                if let Some((file, directory)) = output.pending_open.take() {
                    open_entry(&file, directory);
                }
            }
        ));
        output.canvas.add_controller(click);

        let drag = gtk::GestureDrag::new();
        drag.set_button(1);
        drag.connect_drag_begin(glib::clone!(
            #[weak]
            output,
            #[weak]
            desktop,
            move |_, x, y| {
                let bounds = output.bounds();
                match output.hit_test(x, y) {
                    Some((idx, (sx, sy))) => {
                        let (key, name, icon, cell, monitor) = {
                            let items = output.items.borrow();
                            let item = &items[idx];
                            (
                                item.key.clone(),
                                item.name.clone(),
                                item.icon.clone(),
                                item.cell,
                                item.monitor.clone(),
                            )
                        };
                        desktop.select_single(Some(&key));
                        desktop.active_drag.replace(Some(GlobalDrag::Icon {
                            key,
                            name,
                            icon,
                            source_monitor: monitor,
                            source_cell: cell,
                            origin_gx: bounds.x + sx,
                            origin_gy: bounds.y + sy,
                            pointer_offset_x: x - sx,
                            pointer_offset_y: y - sy,
                            dragging: false,
                        }));
                    }
                    None => {
                        desktop.select_keys(HashSet::new());
                        desktop.active_drag.replace(Some(GlobalDrag::Marquee {
                            origin_gx: bounds.x + x,
                            origin_gy: bounds.y + y,
                            active: false,
                        }));
                    }
                }
            }
        ));
        drag.connect_drag_update(glib::clone!(
            #[weak]
            output,
            #[weak]
            desktop,
            move |_, dx, dy| {
                let mut slot = desktop.active_drag.borrow_mut();
                let Some(state) = slot.as_mut() else {
                    return;
                };
                match state {
                    GlobalDrag::Icon {
                        key,
                        name,
                        icon,
                        origin_gx,
                        origin_gy,
                        dragging,
                        ..
                    } => {
                        if !*dragging && dx.hypot(dy) < DRAG_THRESHOLD {
                            return;
                        }
                        *dragging = true;
                        output.pending_open.replace(None);
                        let gx = *origin_gx + dx;
                        let gy = *origin_gy + dy;
                        let key = key.clone();
                        let name = name.clone();
                        let icon = icon.clone();
                        drop(slot);
                        desktop.update_icon_drag(&key, &name, &icon, gx, gy);
                    }
                    GlobalDrag::Marquee {
                        origin_gx,
                        origin_gy,
                        active,
                    } => {
                        if !*active && dx.hypot(dy) < DRAG_THRESHOLD {
                            return;
                        }
                        *active = true;
                        output.pending_open.replace(None);
                        let rect = SelectionRect::from_points(
                            *origin_gx,
                            *origin_gy,
                            *origin_gx + dx,
                            *origin_gy + dy,
                        );
                        drop(slot);
                        desktop.update_marquee(rect);
                    }
                }
            }
        ));
        drag.connect_drag_end(glib::clone!(
            #[weak]
            desktop,
            move |_, dx, dy| {
                desktop.finish_drag(dx, dy);
            }
        ));
        drag.connect_cancel(glib::clone!(
            #[weak]
            desktop,
            move |_, _| {
                desktop.cancel_drag();
            }
        ));
        output.canvas.add_controller(drag);

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            desktop,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, modifiers| {
                if modifiers.contains(gdk::ModifierType::CONTROL_MASK)
                    && !modifiers.intersects(
                        gdk::ModifierType::SHIFT_MASK
                            | gdk::ModifierType::ALT_MASK
                            | gdk::ModifierType::SUPER_MASK
                            | gdk::ModifierType::META_MASK,
                    )
                    && matches!(
                        key,
                        gdk::Key::z
                            | gdk::Key::Z
                            | gdk::Key::Cyrillic_ya
                            | gdk::Key::Cyrillic_YA
                    )
                {
                    desktop.undo();
                    return glib::Propagation::Stop;
                }
                if !matches!(key, gdk::Key::Delete | gdk::Key::KP_Delete) {
                    return glib::Propagation::Proceed;
                }
                let entries = desktop.selected_deletable_entries();
                if entries.is_empty() {
                    return glib::Propagation::Proceed;
                }
                if modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
                    desktop.prompt_delete_entries(entries);
                } else {
                    desktop.trash_entries(&entries);
                }
                glib::Propagation::Stop
            }
        ));
        output.window.add_controller(keys);

        output.window.present();
        output
    }

    fn connector(&self) -> Option<String> {
        self.monitor
            .connector()
            .map(|s| s.to_string())
            .filter(|s| valid_monitor_name(s))
    }

    fn bounds(&self) -> OutputBounds {
        OutputBounds::from_rect(
            self.monitor.geometry(),
            self.canvas.width(),
            self.canvas.height(),
        )
    }

    fn metrics(&self, margins: (i32, i32, i32)) -> GridMetrics {
        let (top, bottom, left) = margins;
        let bounds = self.bounds();
        GridMetrics::from_bounds(
            bounds.w.round() as i32,
            bounds.h.round() as i32,
            top,
            bottom,
            left,
        )
    }

    fn hit_test(&self, x: f64, y: f64) -> Option<(usize, (f64, f64))> {
        let items = self.items.borrow();
        for (idx, item) in items.iter().enumerate().rev() {
            let (ix, iy) = self.canvas.child_position(&item.widget);
            if x >= ix && x <= ix + f64::from(ICON_W) && y >= iy && y <= iy + f64::from(ICON_H) {
                return Some((idx, (ix, iy)));
            }
        }
        None
    }

    fn set_marquee(&self, clipped: Option<ClippedMarquee>) {
        let Some(clipped) = clipped else {
            self.marquee.set_visible(false);
            for cls in ["clip-left", "clip-right", "clip-top", "clip-bottom"] {
                self.marquee.remove_css_class(cls);
            }
            return;
        };
        let set_clip = |cls: &str, active: bool| {
            if active {
                self.marquee.add_css_class(cls);
            } else {
                self.marquee.remove_css_class(cls);
            }
        };
        set_clip("clip-left", clipped.clip_left);
        set_clip("clip-right", clipped.clip_right);
        set_clip("clip-top", clipped.clip_top);
        set_clip("clip-bottom", clipped.clip_bottom);
        self.overlay_layer
            .move_(&self.marquee, clipped.rect.x, clipped.rect.y);
        self.marquee.set_size_request(
            (clipped.rect.w.ceil() as i32).max(1),
            (clipped.rect.h.ceil() as i32).max(1),
        );
        self.marquee.set_visible(true);
    }

    fn show_drag_preview(&self, name: &str, icon: &gio::Icon, lx: f64, ly: f64) {
        let mut slot = self.drag_preview.borrow_mut();
        let preview = slot.get_or_insert_with(|| {
            let widget = Output::build_icon_widget(name, icon);
            widget.add_css_class("selected");
            widget.add_css_class("dragging");
            widget.set_can_target(false);
            self.overlay_layer.put(&widget, lx, ly);
            widget
        });
        self.overlay_layer.move_(preview, lx, ly);
        preview.set_visible(true);
    }

    fn clear_drag_preview(&self) {
        if let Some(preview) = self.drag_preview.borrow_mut().take() {
            self.overlay_layer.remove(&preview);
        }
    }

    fn clear_icons(&self, keep_marquee: bool) {
        if !keep_marquee {
            self.set_marquee(None);
        }
        self.clear_drag_preview();
        self.pending_open.replace(None);
        let items = std::mem::take(&mut *self.items.borrow_mut());
        for item in items {
            self.canvas.remove(&item.widget);
        }
    }

    fn show_item_menu(
        &self,
        desktop: &Rc<Desktop>,
        anchor: &gtk::Overlay,
        x: f64,
        y: f64,
        entry: IconEntry,
    ) {
        if let Some(prev) = self.popover.borrow_mut().take()
            && prev.parent().is_some()
        {
            prev.popdown();
            prev.unparent();
        }
        let pop = gtk::Popover::new();
        pop.add_css_class("plume-dmenu");
        pop.set_parent(anchor);
        pop.set_has_arrow(false);
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));

        let menu = gtk::Box::new(Orientation::Vertical, 3);
        let open_btn = plume::action(c"document-open-symbolic", c"Открыть");
        let open_file = entry.file.clone();
        let open_dir = entry.directory;
        open_btn.connect_clicked(glib::clone!(
            #[weak]
            pop,
            move |_| {
                pop.popdown();
                open_entry(&open_file, open_dir);
            }
        ));
        menu.append(&open_btn);

        if !entry.builtin {
            menu.append(&gtk::Separator::new(Orientation::Horizontal));

            let rename_btn = plume::action(c"document-edit-symbolic", c"Переименовать…");
            let rename_entry = entry.clone();
            rename_btn.connect_clicked(glib::clone!(
                #[weak]
                pop,
                #[weak]
                desktop,
                move |_| {
                    pop.popdown();
                    desktop.prompt_rename(rename_entry.clone());
                }
            ));
            menu.append(&rename_btn);

            let copy_btn = plume::action(c"edit-copy-symbolic", c"Копировать");
            let copy_file = entry.file.clone();
            copy_btn.connect_clicked(glib::clone!(
                #[weak]
                pop,
                #[weak]
                desktop,
                move |_| {
                    pop.popdown();
                    desktop.copy_file_to_clipboard(&copy_file, false);
                }
            ));
            menu.append(&copy_btn);

            let cut_btn = plume::action(c"edit-cut-symbolic", c"Вырезать");
            let cut_file = entry.file.clone();
            cut_btn.connect_clicked(glib::clone!(
                #[weak]
                pop,
                #[weak]
                desktop,
                move |_| {
                    pop.popdown();
                    desktop.copy_file_to_clipboard(&cut_file, true);
                }
            ));
            menu.append(&cut_btn);

            menu.append(&gtk::Separator::new(Orientation::Horizontal));

            let trash_btn = plume::action(c"user-trash-symbolic", c"В корзину");
            let trash_entry = entry.clone();
            trash_btn.connect_clicked(glib::clone!(
                #[weak]
                pop,
                #[weak]
                desktop,
                move |_| {
                    pop.popdown();
                    desktop.trash_entries(std::slice::from_ref(&trash_entry));
                }
            ));
            menu.append(&trash_btn);

            let del_btn = plume::action(c"edit-delete-symbolic", c"Удалить навсегда…");
            let del_entry = entry;
            del_btn.connect_clicked(glib::clone!(
                #[weak]
                pop,
                #[weak]
                desktop,
                move |_| {
                    pop.popdown();
                    desktop.prompt_delete(del_entry.clone());
                }
            ));
            menu.append(&del_btn);
        }

        pop.set_child(Some(&menu));
        pop.connect_closed(|p| {
            if p.parent().is_some() {
                p.unparent();
            }
        });
        pop.popup();
        self.popover.replace(Some(pop));
    }

    fn show_menu(&self, desktop: &Rc<Desktop>, anchor: &gtk::Overlay, x: f64, y: f64) {
        desktop
            .menu_target
            .replace((self.connector(), (x, y)));
        if let Some(prev) = self.popover.borrow_mut().take()
            && prev.parent().is_some()
        {
            prev.popdown();
            prev.unparent();
        }
        let pop = gtk::Popover::new();
        pop.add_css_class("plume-dmenu");
        pop.set_parent(anchor);
        pop.set_has_arrow(false);

        let menu = gtk::Box::new(Orientation::Vertical, 3);
        let add_create = |icon: &CStr, label: &CStr, is_folder: bool| {
            let button = plume::action_with_hint(icon, label, None);
            button.connect_clicked(glib::clone!(
                #[weak]
                pop,
                #[weak]
                desktop,
                move |_| {
                    pop.popdown();
                    desktop.prompt_create(is_folder);
                }
            ));
            menu.append(&button);
        };
        add_create(c"document-new-symbolic", c"Новый файл…", false);
        add_create(c"folder-new-symbolic", c"Новая папка…", true);
        let paste_btn = plume::action(c"edit-paste-symbolic", c"Вставить");
        paste_btn.connect_clicked(glib::clone!(
            #[weak]
            pop,
            #[weak]
            desktop,
            move |_| {
                pop.popdown();
                desktop.paste_from_clipboard();
            }
        ));
        menu.append(&paste_btn);
        menu.append(&gtk::Separator::new(Orientation::Horizontal));

        let add = |icon: &CStr,
                   label: &CStr,
                   cmd: &'static CStr,
                   arg: Option<&'static CStr>,
                   hint: Option<&CStr>| {
            let button = plume::action_with_hint(icon, label, hint);
            button.connect_clicked(glib::clone!(
                #[weak]
                pop,
                move |_| {
                    pop.popdown();
                    plume::start(cmd, arg);
                }
            ));
            menu.append(&button);
        };
        add(c"folder-symbolic", c"Файлы", c"plume-files", None, Some(c"Super+E"));
        add(
            c"utilities-terminal-symbolic",
            c"Терминал Plume",
            c"plume-terminal",
            None,
            Some(c"Super+↵"),
        );
        add(
            c"camera-photo-symbolic",
            c"Снимок экрана",
            c"plume-screenshot-ui",
            None,
            Some(c"Print"),
        );
        menu.append(&gtk::Separator::new(Orientation::Horizontal));
        add(
            c"preferences-desktop-wallpaper-symbolic",
            c"Изменить фон…",
            c"plume-settings",
            Some(c"--page=appearance"),
            None,
        );
        if desktop.wall_kind.get().is_animated() {
            let paused = desktop.wall_cfg.borrow().paused;
            let btn = gtk::Button::new();
            btn.add_css_class("plume-action");
            let row = gtk::Box::new(Orientation::Horizontal, 10);
            let img = gtk::Image::from_icon_name(if paused {
                "media-playback-start-symbolic"
            } else {
                "media-playback-pause-symbolic"
            });
            img.set_pixel_size(16);
            row.append(&img);
            let lbl = gtk::Label::new(Some(if paused {
                "Воспроизвести фон"
            } else {
                "Пауза фона"
            }));
            lbl.set_xalign(0.0);
            lbl.set_hexpand(true);
            row.append(&lbl);
            btn.set_child(Some(&row));
            let pop_w = pop.downgrade();
            btn.connect_clicked(glib::clone!(
                #[weak]
                desktop,
                move |_| {
                    if let Some(p) = pop_w.upgrade() {
                        p.popdown();
                    }
                    let mut cfg = WallpaperConfig::load();
                    cfg.paused = !cfg.paused;
                    let _ = cfg.save();
                    desktop.update_wallpaper();
                }
            ));
            menu.append(&btn);
        }
        let has_playlist = {
            let cfg = desktop.wall_cfg.borrow();
            cfg.playlist_enabled
                && cfg
                    .playlist
                    .iter()
                    .filter(|p| Path::new(p).is_file())
                    .count()
                    >= 2
        };
        if has_playlist {
            let btn = gtk::Button::new();
            btn.add_css_class("plume-action");
            let row = gtk::Box::new(Orientation::Horizontal, 10);
            let img = gtk::Image::from_icon_name("media-skip-forward-symbolic");
            img.set_pixel_size(16);
            row.append(&img);
            let lbl = gtk::Label::new(Some("Следующие обои"));
            lbl.set_xalign(0.0);
            lbl.set_hexpand(true);
            row.append(&lbl);
            btn.set_child(Some(&row));
            let pop_w = pop.downgrade();
            btn.connect_clicked(glib::clone!(
                #[weak]
                desktop,
                move |_| {
                    if let Some(p) = pop_w.upgrade() {
                        p.popdown();
                    }
                    desktop.advance_playlist();
                }
            ));
            menu.append(&btn);
        }
        add(
            c"video-display-symbolic",
            c"Дисплеи…",
            c"plume-settings",
            Some(c"--page=displays"),
            None,
        );
        add(
            c"preferences-system-symbolic",
            c"Настройки",
            c"plume-settings",
            None,
            Some(c"Super+I"),
        );
        pop.set_child(Some(&menu));
        pop.connect_closed(|p| {
            if p.parent().is_some() {
                p.unparent();
            }
        });
        pop.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        pop.popup();
        self.popover.replace(Some(pop));
    }

    fn build_icon_widget(name: &str, icon: &gio::Icon) -> gtk::Box {
        let content = gtk::Box::new(Orientation::Vertical, 5);
        content.add_css_class("desktop-item");
        content.set_size_request(ICON_W, ICON_H);
        content.set_valign(Align::Start);
        content.set_halign(Align::Center);
        content.set_tooltip_text(Some(name));
        let image = gtk::Image::from_gicon(icon);
        image.set_pixel_size(42);
        let label = gtk::Label::new(Some(name));
        label.set_max_width_chars(12);
        label.set_lines(2);
        label.set_wrap(true);
        label.set_wrap_mode(pango::WrapMode::WordChar);
        label.set_justify(gtk::Justification::Center);
        label.set_ellipsize(pango::EllipsizeMode::End);
        content.append(&image);
        content.append(&label);
        content
    }
}

struct Desktop {
    app: gtk::Application,
    _hold: gio::ApplicationHoldGuard,
    outputs: RefCell<Vec<Rc<Output>>>,
    files: gtk::DirectoryList,
    background: RefCell<Option<gdk::Texture>>,
    path: RefCell<Option<PathBuf>>,
    wall_cfg: RefCell<WallpaperConfig>,
    wall_kind: Cell<WallpaperKind>,
    wall_sig: RefCell<String>,
    wall_css: gtk::CssProvider,
    media_player: RefCell<Option<MediaPlayer>>,
    media_gen: Cell<u64>,
    smart_paused: Cell<bool>,
    last_pref_wallpaper: RefCell<Option<PathBuf>>,
    playlist_index: Cell<usize>,
    playlist_last_switch: Cell<Instant>,
    show_icons: Cell<bool>,
    margins: Cell<(i32, i32, i32)>,
    positions: RefCell<HashMap<String, IconPlacement>>,
    selected: RefCell<HashSet<String>>,
    active_drag: RefCell<Option<GlobalDrag>>,
    menu_target: RefCell<(Option<String>, (f64, f64))>,
    undo_stack: RefCell<Vec<UndoAction>>,
    clipboard_provider: RefCell<Option<gdk::ContentProvider>>,
    pending: RefCell<Option<glib::SourceId>>,
    desktop_monitor: RefCell<Option<gio::FileMonitor>>,
    reload_timer: RefCell<Option<glib::SourceId>>,
}

impl Drop for Desktop {
    fn drop(&mut self) {
        if let Some(mut mp) = self.media_player.borrow_mut().take() {
            mp.stop_worker();
        }
        if let Some(id) = self.pending.borrow_mut().take() {
            id.remove();
        }
        if let Some(id) = self.reload_timer.borrow_mut().take() {
            id.remove();
        }
        if let Some(mon) = self.desktop_monitor.borrow_mut().take() {
            mon.cancel();
        }
    }
}

impl Desktop {
    fn select_keys(&self, keys: HashSet<String>) {
        for output in self.outputs.borrow().iter() {
            for item in output.items.borrow().iter() {
                if keys.contains(&item.key) {
                    item.widget.add_css_class("selected");
                } else {
                    item.widget.remove_css_class("selected");
                }
            }
        }
        self.selected.replace(keys);
    }

    fn select_single(&self, key: Option<&str>) {
        let mut keys = HashSet::new();
        if let Some(k) = key {
            keys.insert(k.to_owned());
        }
        self.select_keys(keys);
    }

    fn selected_deletable_entries(&self) -> Vec<IconEntry> {
        let selected = self.selected.borrow();
        let mut out = Vec::new();
        for output in self.outputs.borrow().iter() {
            for item in output.items.borrow().iter() {
                if !item.builtin && selected.contains(&item.key) {
                    out.push(item.clone());
                }
            }
        }
        out
    }

    fn update_marquee(&self, rect: SelectionRect) {
        let mut hits = HashSet::new();
        for output in self.outputs.borrow().iter() {
            let bounds = output.bounds();
            output.set_marquee(clip_rect_to_output(rect, bounds));
            for item in output.items.borrow().iter() {
                let (ix, iy) = output.canvas.child_position(&item.widget);
                if rect.intersects(
                    bounds.x + ix,
                    bounds.y + iy,
                    f64::from(ICON_W),
                    f64::from(ICON_H),
                ) {
                    hits.insert(item.key.clone());
                }
            }
        }
        self.select_keys(hits);
    }

    fn update_icon_drag(&self, key: &str, name: &str, icon: &gio::Icon, gx: f64, gy: f64) {
        for output in self.outputs.borrow().iter() {
            for item in output.items.borrow().iter() {
                if item.key == key {
                    item.widget.add_css_class("drag-source");
                }
            }
            let bounds = output.bounds();
            if bounds.intersects(gx, gy, f64::from(ICON_W), f64::from(ICON_H)) {
                output.show_drag_preview(name, icon, gx - bounds.x, gy - bounds.y);
            } else {
                output.clear_drag_preview();
            }
        }
    }

    fn cancel_drag(&self) {
        let Some(state) = self.active_drag.take() else {
            return;
        };
        for output in self.outputs.borrow().iter() {
            match state {
                GlobalDrag::Marquee { .. } => output.set_marquee(None),
                GlobalDrag::Icon { ref key, .. } => {
                    output.clear_drag_preview();
                    for item in output.items.borrow().iter() {
                        if item.key == *key {
                            item.widget.remove_css_class("drag-source");
                        }
                    }
                }
            }
        }
    }

    fn finish_drag(&self, dx: f64, dy: f64) {
        let Some(state) = self.active_drag.take() else {
            return;
        };
        match state {
            GlobalDrag::Marquee { .. } => {
                for output in self.outputs.borrow().iter() {
                    output.set_marquee(None);
                }
            }
            GlobalDrag::Icon {
                key,
                source_monitor,
                source_cell,
                origin_gx,
                origin_gy,
                pointer_offset_x,
                pointer_offset_y,
                dragging,
                ..
            } => {
                for output in self.outputs.borrow().iter() {
                    output.clear_drag_preview();
                    for item in output.items.borrow().iter() {
                        if item.key == key {
                            item.widget.remove_css_class("drag-source");
                        }
                    }
                }
                if !dragging {
                    return;
                }
                let gx = origin_gx + dx;
                let gy = origin_gy + dy;
                let cursor_gx = gx + pointer_offset_x;
                let cursor_gy = gy + pointer_offset_y;
                let placement_opt = {
                    let outputs = self.outputs.borrow();
                    let all_bounds: Vec<OutputBounds> =
                        outputs.iter().map(|o| o.bounds()).collect();
                    choose_target_output_idx(&all_bounds, cursor_gx, cursor_gy).map(|idx| {
                        let target_out = &outputs[idx];
                        let tb = all_bounds[idx];
                        let metrics = target_out.metrics(self.margins.get());
                        let occupied: HashSet<GridCell> = target_out
                            .items
                            .borrow()
                            .iter()
                            .filter(|entry| entry.key != key)
                            .map(|entry| entry.cell)
                            .collect();
                        let desired = metrics.pixel_to_cell(gx - tb.x, gy - tb.y);
                        let cell = metrics.nearest_free_cell(desired, &occupied);
                        IconPlacement {
                            monitor: target_out.connector(),
                            cell,
                        }
                    })
                };
                let Some(new_placement) = placement_opt else {
                    return;
                };
                let old_placement = IconPlacement {
                    monitor: source_monitor,
                    cell: source_cell,
                };
                if new_placement != old_placement {
                    let mut positions = self.positions.borrow_mut();
                    positions.insert(key.clone(), new_placement);
                    save_positions(&positions);
                    drop(positions);
                    self.push_undo(UndoAction::MoveIcon {
                        key,
                        from: old_placement,
                    });
                }
                self.refresh_icons();
            }
        }
    }

    fn menu_placement(&self) -> Option<IconPlacement> {
        let (target_conn, (x, y)) = self.menu_target.borrow().clone();
        let outputs = self.outputs.borrow();
        let out = target_conn
            .as_deref()
            .and_then(|conn| outputs.iter().find(|o| o.connector().as_deref() == Some(conn)))
            .or_else(|| outputs.first())?;
        let cell = out.metrics(self.margins.get()).pixel_to_cell(x, y);
        Some(IconPlacement {
            monitor: out.connector(),
            cell,
        })
    }

    fn occupied_cells_for_output(&self, conn: Option<&str>) -> HashSet<GridCell> {
        let outputs = self.outputs.borrow();
        let target = conn
            .and_then(|c| outputs.iter().find(|o| o.connector().as_deref() == Some(c)))
            .or_else(|| outputs.first());
        match target {
            Some(out) => out.items.borrow().iter().map(|i| i.cell).collect(),
            None => HashSet::new(),
        }
    }

    fn metrics_for_output(&self, conn: Option<&str>) -> Option<GridMetrics> {
        let outputs = self.outputs.borrow();
        let target = conn
            .and_then(|c| outputs.iter().find(|o| o.connector().as_deref() == Some(c)))
            .or_else(|| outputs.first())?;
        Some(target.metrics(self.margins.get()))
    }

    fn push_undo(&self, action: UndoAction) {
        let mut stack = self.undo_stack.borrow_mut();
        if stack.len() >= 50 {
            stack.remove(0);
        }
        stack.push(action);
    }

    fn undo(self: &Rc<Self>) {
        let Some(action) = self.undo_stack.borrow_mut().pop() else {
            return;
        };
        match action {
            UndoAction::MoveIcon { key, from } => {
                let mut positions = self.positions.borrow_mut();
                positions.insert(key, from);
                save_positions(&positions);
                drop(positions);
                self.refresh_icons();
            }
            UndoAction::RestoreDesktopEntry { path, old_content } => {
                let res = (|| -> std::io::Result<()> {
                    let meta = fs::symlink_metadata(&path)?;
                    if !meta.file_type().is_file() {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            "Файл ярлыка был заменён.",
                        ));
                    }
                    let mode = meta.permissions().mode() & 0o777;
                    let tmp = path.with_file_name(format!(
                        ".plume-desktop-{}.tmp",
                        glib::uuid_string_random()
                    ));
                    let wr = fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .mode(mode)
                        .open(&tmp)
                        .and_then(|mut f| {
                            f.write_all(old_content.as_bytes())?;
                            f.sync_all()
                        })
                        .and_then(|_| fs::rename(&tmp, &path));
                    if wr.is_err() {
                        let _ = fs::remove_file(&tmp);
                    }
                    wr
                })();
                if let Err(err) = res {
                    self.show_error(&err.to_string());
                } else {
                    self.schedule_icons();
                }
            }
            UndoAction::RenamePath {
                old_path,
                new_path,
                old_key,
                old_placement,
            } => {
                if let Err(err) = rustix::fs::renameat_with(
                    rustix::fs::CWD,
                    &new_path,
                    rustix::fs::CWD,
                    &old_path,
                    rustix::fs::RenameFlags::NOREPLACE,
                ) {
                    if err == rustix::io::Errno::EXIST {
                        self.show_error(
                            "Не удалось отменить переименование: исходное имя уже занято.",
                        );
                    } else {
                        self.show_error(&std::io::Error::from_raw_os_error(err.raw_os_error()).to_string());
                    }
                    return;
                }
                let new_uri = gio::File::for_path(&new_path).uri().to_string();
                let mut positions = self.positions.borrow_mut();
                positions.remove(&new_uri);
                if let Some(placement) = old_placement {
                    positions.insert(old_key, placement);
                }
                save_positions(&positions);
                drop(positions);
                self.schedule_icons();
            }
            UndoAction::RemoveCreated { items } => {
                let mut changed = false;
                let mut first_error = None;
                for (path, uri) in items {
                    if fs::symlink_metadata(&path).is_err() {
                        continue;
                    }
                    let file = gio::File::for_path(&path);
                    if let Err(err) = file.trash(gio::Cancellable::NONE) {
                        if first_error.is_none() {
                            first_error = Some(err.message().to_owned());
                        }
                    } else {
                        self.positions.borrow_mut().remove(&uri);
                        changed = true;
                    }
                }
                if changed {
                    save_positions(&self.positions.borrow());
                    self.schedule_icons();
                }
                if let Some(err) = first_error {
                    self.show_error(&err);
                }
            }
            UndoAction::MoveBack { items } => {
                let mut changed = false;
                let mut first_error = None;
                let cancel = gio::Cancellable::new();
                for (orig_path, dest_path, dest_key) in items {
                    if fs::symlink_metadata(&dest_path).is_err() {
                        continue;
                    }
                    if fs::symlink_metadata(&orig_path).is_ok() {
                        if first_error.is_none() {
                            first_error =
                                Some("Не удалось вернуть файл: исходное имя уже занято.".to_owned());
                        }
                        continue;
                    }
                    let res = rustix::fs::renameat_with(
                        rustix::fs::CWD,
                        &dest_path,
                        rustix::fs::CWD,
                        &orig_path,
                        rustix::fs::RenameFlags::NOREPLACE,
                    )
                    .map_err(|e| std::io::Error::from_raw_os_error(e.raw_os_error()))
                    .or_else(|e| {
                        if e.raw_os_error() != Some(18) {
                            return Err(e);
                        }
                        plume::transfer_file(
                            &gio::File::for_path(&dest_path),
                            &gio::File::for_path(&orig_path),
                            true,
                            &cancel,
                            |_, _| {},
                        )
                        .map_err(|err| std::io::Error::other(err.message().to_owned()))
                    });
                    match res {
                        Ok(()) => {
                            self.positions.borrow_mut().remove(&dest_key);
                            changed = true;
                        }
                        Err(err) => {
                            if first_error.is_none() {
                                first_error = Some(err.to_string());
                            }
                        }
                    }
                }
                if changed {
                    save_positions(&self.positions.borrow());
                    self.schedule_icons();
                }
                if let Some(err) = first_error {
                    self.show_error(&err);
                }
            }
            UndoAction::RestoreTrash { items } => {
                let mut changed = false;
                let mut first_error = None;
                let cancel = gio::Cancellable::new();
                for item in items {
                    if fs::symlink_metadata(&item.trash_file).is_err() {
                        continue;
                    }
                    if fs::symlink_metadata(&item.orig_path).is_ok() {
                        if first_error.is_none() {
                            first_error = Some(
                                "Не удалось восстановить файл: место уже занято.".to_owned(),
                            );
                        }
                        continue;
                    }
                    if let Some(parent) = item.orig_path.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let res = rustix::fs::renameat_with(
                        rustix::fs::CWD,
                        &item.trash_file,
                        rustix::fs::CWD,
                        &item.orig_path,
                        rustix::fs::RenameFlags::NOREPLACE,
                    )
                    .map_err(|e| std::io::Error::from_raw_os_error(e.raw_os_error()))
                    .or_else(|e| {
                        if e.raw_os_error() != Some(18) {
                            return Err(e);
                        }
                        plume::transfer_file(
                            &gio::File::for_path(&item.trash_file),
                            &gio::File::for_path(&item.orig_path),
                            true,
                            &cancel,
                            |_, _| {},
                        )
                        .map_err(|err| std::io::Error::other(err.message().to_owned()))
                    });
                    match res {
                        Ok(()) => {
                            let _ = fs::remove_file(&item.trash_info);
                            if let Some(placement) = item.placement {
                                self.positions.borrow_mut().insert(item.key, placement);
                            }
                            changed = true;
                        }
                        Err(err) => {
                            if first_error.is_none() {
                                first_error = Some(err.to_string());
                            }
                        }
                    }
                }
                if changed {
                    save_positions(&self.positions.borrow());
                    self.schedule_icons();
                }
                if let Some(err) = first_error {
                    self.show_error(&err);
                }
            }
        }
    }

    fn paint(&self) {
        let texture = self.background.borrow();
        for output in self.outputs.borrow().iter() {
            output.picture.set_paintable(texture.as_ref());
        }
    }

    fn apply_framing(&self) {
        let cfg = self.wall_cfg.borrow();
        let fit = content_fit_from_str(&cfg.fit);
        let scale = (cfg.scale_pct.clamp(50, 200) as f64) / 100.0;
        let ox_pct = cfg.offset_x.clamp(-50, 50) as f64 / 100.0;
        let oy_pct = cfg.offset_y.clamp(-50, 50) as f64 / 100.0;
        for output in self.outputs.borrow().iter() {
            output.picture.set_content_fit(fit);
            let geom = output.monitor.geometry();
            let mw = geom.width().max(1) as f64;
            let mh = geom.height().max(1) as f64;
            let pw = (mw * scale).round().max(1.0) as i32;
            let ph = (mh * scale).round().max(1.0) as i32;
            let ox = (mw - pw as f64) * 0.5 + mw * ox_pct;
            let oy = (mh - ph as f64) * 0.5 + mh * oy_pct;
            output.picture.set_size_request(pw, ph);
            output.media_fixed.move_(&output.picture, ox, oy);
        }
        let dim = hex_to_rgba_css("#000000", cfg.dim_opacity);
        let tint_css = if cfg.tint_opacity > 0 {
            let tint = hex_to_rgba_css(&cfg.tint_color, cfg.tint_opacity);
            format!("background-image: linear-gradient({tint}, {tint}), linear-gradient({dim}, {dim});")
        } else if cfg.dim_opacity > 0 {
            format!("background: {dim};")
        } else {
            "background: transparent;".to_owned()
        };
        let css = format!(
            "window.plume-desktop-bg {{ background-color: {}; }}\n\
             .desktop-effect-overlay {{ {tint_css} }}\n",
            cfg.bg_color
        );
        self.wall_css.load_from_string(&css);
    }

    fn advance_playlist(self: &Rc<Self>) {
        let (list, shuffle) = {
            let cfg = self.wall_cfg.borrow();
            let valid: Vec<String> = cfg
                .playlist
                .iter()
                .filter(|p| Path::new(p).is_file())
                .cloned()
                .collect();
            (valid, cfg.playlist_shuffle)
        };
        if list.is_empty() {
            return;
        }
        let cur = self.playlist_index.get();
        let next = if shuffle && list.len() > 1 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos() as usize)
                .unwrap_or(1);
            let mut pick = nanos % list.len();
            if pick == cur % list.len() {
                pick = (pick + 1) % list.len();
            }
            pick
        } else {
            (cur + 1) % list.len()
        };
        self.playlist_index.set(next);
        self.playlist_last_switch.set(Instant::now());
        self.load_background(PathBuf::from(&list[next]));
    }

    fn position_icons(&self) {
        let scale = plume::pref(c"panel.ini", c"scale", c"100")
            .parse::<i32>()
            .unwrap_or(100);
        self.margins.set(icon_margins(plume::panel_edge(), scale));
        self.refresh_icons();
    }

    fn refresh_icons(&self) {
        if matches!(*self.active_drag.borrow(), Some(GlobalDrag::Icon { .. })) {
            self.cancel_drag();
        }
        let keep_marquee = matches!(*self.active_drag.borrow(), Some(GlobalDrag::Marquee { .. }));
        let outputs = self.outputs.borrow();
        if outputs.is_empty() {
            return;
        }
        for output in outputs.iter() {
            output.clear_icons(keep_marquee);
        }
        if !self.show_icons.get() {
            return;
        }
        let margins = self.margins.get();
        let output_meta: Vec<(Option<String>, OutputBounds)> = outputs
            .iter()
            .map(|o| (o.connector(), o.bounds()))
            .collect();
        let output_metrics: Vec<GridMetrics> = outputs
            .iter()
            .map(|o| o.metrics(margins))
            .collect();
        type RawDesktopItem = (String, gio::File, String, gio::Icon, bool, bool, bool, bool);
        let mut raw_items: Vec<RawDesktopItem> = vec![
            (
                "builtin:home".to_owned(),
                gio::File::for_path(glib::home_dir()),
                "Домой".to_owned(),
                gio::ThemedIcon::new("user-home").upcast::<gio::Icon>(),
                true,
                true,
                false,
                false,
            ),
            (
                "builtin:trash".to_owned(),
                gio::File::for_uri("trash:///"),
                "Корзина".to_owned(),
                gio::ThemedIcon::new("user-trash").upcast::<gio::Icon>(),
                true,
                true,
                false,
                false,
            ),
        ];
        for index in 0..self.files.n_items() {
            let Some(info) = self.files.item(index).and_downcast::<gio::FileInfo>() else {
                continue;
            };
            if info.is_hidden() || info.is_backup() {
                continue;
            }
            let Some(file) = info
                .attribute_object("standard::file")
                .and_downcast::<gio::File>()
            else {
                continue;
            };
            let Some(mut icon) = info.icon() else {
                continue;
            };
            let mut display_name = info.display_name().to_string();
            let symlink = info.file_type() == gio::FileType::SymbolicLink;
            let mut directory = info.file_type() == gio::FileType::Directory;
            if symlink {
                let target_type = file.query_file_type(
                    gio::FileQueryInfoFlags::NONE,
                    gio::Cancellable::NONE,
                );
                directory = target_type == gio::FileType::Directory;
            }
            let mut desktop_entry = false;
            if let Some(path) = file.path()
                && !symlink
                && is_desktop_file(&path)
            {
                desktop_entry = true;
                if let Some(app_info) = plume::desktop_app_from_path(&path) {
                    let app_name = app_info.display_name();
                    if !app_name.is_empty() {
                        display_name = app_name.to_string();
                    }
                    if let Some(app_icon) = app_info.icon() {
                        icon = app_icon;
                    }
                } else if let Ok(text) = fs::read_to_string(&path) {
                    let meta = parse_desktop_entry_meta(&text);
                    if let Some(name) = meta.name {
                        display_name = name;
                    }
                    if let Some(icon_str) = meta.icon
                        && let Ok(parsed_icon) = gio::Icon::for_string(&icon_str)
                    {
                        icon = parsed_icon;
                    }
                }
            }
            raw_items.push((
                file.uri().to_string(),
                file,
                display_name,
                icon,
                directory,
                false,
                desktop_entry,
                symlink,
            ));
        }

        let prev_selected = self.selected.borrow().clone();
        let positions = self.positions.borrow();
        let mut occupied: Vec<HashSet<GridCell>> = vec![HashSet::new(); outputs.len()];
        let mut placed: Vec<(usize, usize, GridCell)> = Vec::with_capacity(raw_items.len());
        let mut unplaced = Vec::new();
        for (idx, item) in raw_items.iter().enumerate() {
            if let Some(saved) = positions.get(&item.0) {
                let out_idx = resolve_output_idx(&output_meta, Some(saved));
                let cell = output_metrics[out_idx].nearest_free_cell(saved.cell, &occupied[out_idx]);
                occupied[out_idx].insert(cell);
                placed.push((idx, out_idx, cell));
            } else {
                unplaced.push(idx);
            }
        }
        for idx in unplaced {
            let cell = output_metrics[0].first_free_cell(&occupied[0]);
            occupied[0].insert(cell);
            placed.push((idx, 0, cell));
        }
        drop(positions);
        placed.sort_by_key(|(idx, _, _)| *idx);

        let mut entries_per_output: Vec<Vec<IconEntry>> =
            (0..outputs.len()).map(|_| Vec::new()).collect();
        for (idx, out_idx, cell) in placed {
            let (key, file, name, icon, directory, builtin, desktop_entry, symlink) =
                raw_items[idx].clone();
            let widget = Output::build_icon_widget(&name, &icon);
            if prev_selected.contains(&key) {
                widget.add_css_class("selected");
            }
            let (px, py) = output_metrics[out_idx].cell_to_pixel(cell);
            outputs[out_idx].canvas.put(&widget, px, py);
            entries_per_output[out_idx].push(IconEntry {
                key,
                name,
                icon,
                file,
                directory,
                builtin,
                desktop_entry,
                symlink,
                widget,
                cell,
                monitor: output_meta[out_idx].0.clone(),
            });
        }
        for (out_idx, entries) in entries_per_output.into_iter().enumerate() {
            outputs[out_idx].items.replace(entries);
        }
    }

    fn show_error(&self, message: &str) {
        let window = gtk::Window::builder()
            .application(&self.app)
            .title("Ошибка")
            .default_width(340)
            .resizable(false)
            .build();
        window.add_css_class("plume-app");
        let box_ = gtk::Box::new(Orientation::Vertical, 12);
        box_.set_margin_top(20);
        box_.set_margin_bottom(20);
        box_.set_margin_start(20);
        box_.set_margin_end(20);
        let label = plume::label(message, "");
        label.set_wrap(true);
        let ok = gtk::Button::with_label("Понятно");
        ok.set_halign(Align::End);
        ok.connect_clicked(glib::clone!(
            #[weak]
            window,
            move |_| window.destroy()
        ));
        box_.append(&label);
        box_.append(&ok);
        window.set_child(Some(&box_));
        window.present();
    }

    fn copy_file_to_clipboard(&self, file: &gio::File, cut: bool) {
        let Some(display) = gdk::Display::default() else {
            return;
        };
        let uri = file.uri();
        let uris = format!("{uri}\r\n");
        let gnome = format!("{}\n{uri}", if cut { "cut" } else { "copy" });
        let p_gnome = gdk::ContentProvider::for_bytes(
            "x-special/gnome-copied-files",
            &glib::Bytes::from_owned(gnome.into_bytes()),
        );
        let p_uri = gdk::ContentProvider::for_bytes(
            "text/uri-list",
            &glib::Bytes::from_owned(uris.as_bytes().to_vec()),
        );
        let p_text = gdk::ContentProvider::for_value(&uris.to_value());
        let provider = gdk::ContentProvider::new_union(&[p_gnome, p_uri, p_text]);
        if let Err(err) = display.clipboard().set_content(Some(&provider)) {
            self.show_error(&err.message);
            return;
        }
        self.clipboard_provider.replace(Some(provider));
    }

    fn handle_paste_or_drop(
        self: &Rc<Self>,
        files: Vec<gio::File>,
        is_move: bool,
        desired: Option<IconPlacement>,
    ) {
        let desktop_ref = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let outcome = gio::spawn_blocking(move || transfer_into_desktop(&files, is_move))
                .await
                .unwrap_or_else(|_| Err("Не удалось выполнить операцию.".to_owned()));
            let Some(desktop) = desktop_ref.upgrade() else {
                return;
            };
            match outcome {
                Ok(created) => {
                    if let Some(placement) = desired {
                        let metrics = desktop.metrics_for_output(placement.monitor.as_deref());
                        let mut used = desktop.occupied_cells_for_output(placement.monitor.as_deref());
                        let mut positions = desktop.positions.borrow_mut();
                        for (_, file) in &created {
                            let target = metrics
                                .map_or(placement.cell, |m| m.nearest_free_cell(placement.cell, &used));
                            used.insert(target);
                            positions.insert(
                                file.uri().to_string(),
                                IconPlacement {
                                    monitor: placement.monitor.clone(),
                                    cell: target,
                                },
                            );
                        }
                        save_positions(&positions);
                    }
                    if is_move {
                        let items: Vec<(PathBuf, PathBuf, String)> = created
                            .into_iter()
                            .filter_map(|(src, dest)| {
                                Some((src.path()?, dest.path()?, dest.uri().to_string()))
                            })
                            .collect();
                        if !items.is_empty() {
                            desktop.push_undo(UndoAction::MoveBack { items });
                        }
                    } else {
                        let items: Vec<(PathBuf, String)> = created
                            .into_iter()
                            .filter_map(|(_, dest)| Some((dest.path()?, dest.uri().to_string())))
                            .collect();
                        if !items.is_empty() {
                            desktop.push_undo(UndoAction::RemoveCreated { items });
                        }
                    }
                    desktop.schedule_icons();
                }
                Err(err) => desktop.show_error(&err),
            }
        });
    }

    fn paste_from_clipboard(self: &Rc<Self>) {
        let Some(display) = gdk::Display::default() else {
            return;
        };
        let desired = self.menu_placement();
        let clipboard = display.clipboard();
        let formats = clipboard.formats();
        let mime = if formats.contain_mime_type("x-special/gnome-copied-files") {
            "x-special/gnome-copied-files"
        } else if formats.contain_mime_type("text/uri-list") {
            "text/uri-list"
        } else {
            return;
        };
        let desktop_ref = Rc::downgrade(self);
        let gnome_files = mime == "x-special/gnome-copied-files";
        clipboard.read_async(
            &[mime],
            glib::Priority::DEFAULT,
            gio::Cancellable::NONE,
            move |res| {
                let Ok((stream, _)) = res else {
                    return;
                };
                const CLIP_LIMIT: usize = 4 * 1024 * 1024;
                fn read_more(
                    stream: gio::InputStream,
                    mut buf: Vec<u8>,
                    gnome_files: bool,
                    desktop_ref: std::rc::Weak<Desktop>,
                    desired: Option<IconPlacement>,
                ) {
                    stream.clone().read_all_async(
                        vec![0u8; 64 * 1024],
                        glib::Priority::DEFAULT,
                        gio::Cancellable::NONE,
                        move |read_res| {
                            let Ok((chunk, count, None)) = read_res else {
                                return;
                            };
                            if buf.len().saturating_add(count) > CLIP_LIMIT {
                                if let Some(desktop) = desktop_ref.upgrade() {
                                    desktop.show_error("Список файлов в буфере слишком большой.");
                                }
                                return;
                            }
                            buf.extend_from_slice(&chunk[..count]);
                            if count == chunk.len() {
                                read_more(stream, buf, gnome_files, desktop_ref, desired);
                                return;
                            }
                            let Ok(text) = String::from_utf8(buf) else {
                                if let Some(desktop) = desktop_ref.upgrade() {
                                    desktop.show_error("Не удалось прочитать список файлов из буфера.");
                                }
                                return;
                            };
                            let (is_move, files) = parse_clipboard_uris(&text, gnome_files);
                            if !files.is_empty()
                                && let Some(desktop) = desktop_ref.upgrade()
                            {
                                desktop.handle_paste_or_drop(files, is_move, desired);
                            }
                        },
                    );
                }
                read_more(stream, Vec::new(), gnome_files, desktop_ref, desired);
            },
        );
    }

    fn prompt_rename(self: &Rc<Self>, entry: IconEntry) {
        let Some(old_path) = entry.file.path() else {
            return;
        };
        let title = if entry.desktop_entry || entry.symlink {
            "Переименовать ярлык"
        } else {
            "Переименовать"
        };
        let initial = if entry.desktop_entry {
            entry.name.clone()
        } else {
            old_path
                .file_name()
                .map_or_else(|| entry.name.clone(), |n| n.to_string_lossy().into_owned())
        };
        let window = gtk::Window::builder()
            .application(&self.app)
            .title(title)
            .default_width(360)
            .resizable(false)
            .build();
        window.add_css_class("plume-app");
        let box_ = gtk::Box::new(Orientation::Vertical, 12);
        box_.set_margin_top(20);
        box_.set_margin_bottom(20);
        box_.set_margin_start(20);
        box_.set_margin_end(20);
        let hint = if entry.desktop_entry || entry.symlink {
            "Новое имя ярлыка (целевая папка не изменится)"
        } else {
            "Новое имя"
        };
        box_.append(&plume::label(hint, ""));
        let input = gtk::Entry::new();
        input.set_text(&initial);
        input.set_activates_default(true);
        let error_label = plume::label("", "ps-muted");
        error_label.set_visible(false);
        let actions = gtk::Box::new(Orientation::Horizontal, 8);
        actions.set_halign(Align::End);
        let cancel = gtk::Button::with_label("Отмена");
        let accept = gtk::Button::with_label("Сохранить");
        accept.add_css_class("suggested-action");
        actions.append(&cancel);
        actions.append(&accept);
        box_.append(&input);
        box_.append(&error_label);
        box_.append(&actions);
        window.set_child(Some(&box_));
        window.set_default_widget(Some(&accept));

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            window,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    window.destroy();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        window.add_controller(keys);
        cancel.connect_clicked(glib::clone!(
            #[weak]
            window,
            move |_| window.destroy()
        ));
        accept.connect_clicked(glib::clone!(
            #[weak(rename_to = desktop)]
            self,
            #[weak]
            window,
            #[weak]
            input,
            #[weak]
            error_label,
            move |_| {
                let name = input.text().trim().to_owned();
                if !valid_entry_name(&name) {
                    error_label.set_text("Укажите допустимое имя без символа «/».");
                    error_label.set_visible(true);
                    return;
                }
                let result: Result<(), String> = if entry.desktop_entry {
                    fs::read_to_string(&old_path)
                        .map_err(|e| e.to_string())
                        .and_then(|old_content| {
                            let updated = update_desktop_entry_name(&old_content, &name)
                                .ok_or_else(|| "В ярлыке отсутствует секция [Desktop Entry].".to_owned())?;
                            if updated == old_content {
                                return Ok(());
                            }
                            let mode = fs::metadata(&old_path)
                                .map(|m| m.permissions().mode() & 0o777)
                                .unwrap_or(0o644);
                            let tmp = old_path.with_file_name(format!(
                                ".plume-desktop-{}.tmp",
                                glib::uuid_string_random()
                            ));
                            fs::OpenOptions::new()
                                .write(true)
                                .create_new(true)
                                .mode(mode)
                                .open(&tmp)
                                .and_then(|mut f| {
                                    f.write_all(updated.as_bytes())?;
                                    f.sync_all()
                                })
                                .and_then(|_| fs::rename(&tmp, &old_path))
                                .map(|_| {
                                    desktop.push_undo(UndoAction::RestoreDesktopEntry {
                                        path: old_path.clone(),
                                        old_content,
                                    });
                                })
                                .map_err(|e| {
                                    let _ = fs::remove_file(&tmp);
                                    e.to_string()
                                })
                        })
                } else {
                    let Some(parent) = old_path.parent() else {
                        return;
                    };
                    let new_path = parent.join(&name);
                    if new_path == old_path {
                        Ok(())
                    } else if fs::symlink_metadata(&new_path).is_ok() {
                        Err("Такой файл или папка уже существует.".to_owned())
                    } else {
                        // renameat2(RENAME_NOREPLACE) avoids overwriting a file created concurrently
                        // and renames symlinks themselves without touching their target.
                        rustix::fs::renameat_with(
                            rustix::fs::CWD,
                            &old_path,
                            rustix::fs::CWD,
                            &new_path,
                            rustix::fs::RenameFlags::NOREPLACE,
                        )
                        .map_err(|e| {
                            if e == rustix::io::Errno::EXIST {
                                "Такой файл или папка уже существует.".to_owned()
                            } else {
                                std::io::Error::from_raw_os_error(e.raw_os_error()).to_string()
                            }
                        })
                            .map(|_| {
                                let new_uri = gio::File::for_path(&new_path).uri().to_string();
                                let mut positions = desktop.positions.borrow_mut();
                                let old_placement = positions.remove(&entry.key);
                                if let Some(placement) = old_placement.clone() {
                                    positions.insert(new_uri, placement);
                                    save_positions(&positions);
                                }
                                drop(positions);
                                desktop.push_undo(UndoAction::RenamePath {
                                    old_path: old_path.clone(),
                                    new_path,
                                    old_key: entry.key.clone(),
                                    old_placement,
                                });
                            })
                            .map_err(|e| e.to_string())
                    }
                };
                match result {
                    Ok(()) => {
                        desktop.schedule_icons();
                        window.destroy();
                    }
                    Err(msg) => {
                        error_label.set_text(&msg);
                        error_label.set_visible(true);
                    }
                }
            }
        ));
        window.present();
        input.grab_focus();
        input.select_region(0, -1);
    }

    fn trash_entries(self: &Rc<Self>, entries: &[IconEntry]) {
        let mut changed = false;
        let mut first_error = None;
        let mut trashed = Vec::new();
        for entry in entries {
            if entry.builtin {
                continue;
            }
            let before = snapshot_trash_info_names();
            let orig_path = entry.file.path();
            if let Err(err) = entry.file.trash(gio::Cancellable::NONE) {
                if first_error.is_none() {
                    first_error = Some(err.message().to_owned());
                }
            } else {
                let saved_placement = self.positions.borrow_mut().remove(&entry.key);
                if let Some(path) = orig_path
                    && let Some(item) = find_new_trash_item(
                        &before,
                        &path,
                        entry.key.clone(),
                        saved_placement.or_else(|| {
                            Some(IconPlacement {
                                monitor: entry.monitor.clone(),
                                cell: entry.cell,
                            })
                        }),
                    )
                {
                    trashed.push(item);
                }
                changed = true;
            }
        }
        if !trashed.is_empty() {
            self.push_undo(UndoAction::RestoreTrash { items: trashed });
        }
        if changed {
            save_positions(&self.positions.borrow());
            self.schedule_icons();
        }
        if let Some(err) = first_error {
            self.show_error(&err);
        }
    }

    fn prompt_delete_entries(self: &Rc<Self>, entries: Vec<IconEntry>) {
        let entries: Vec<IconEntry> = entries
            .into_iter()
            .filter(|e| !e.builtin && e.file.path().is_some())
            .collect();
        if entries.is_empty() {
            return;
        }
        let window = gtk::Window::builder()
            .application(&self.app)
            .title("Удалить навсегда?")
            .default_width(360)
            .resizable(false)
            .build();
        window.add_css_class("plume-app");
        let box_ = gtk::Box::new(Orientation::Vertical, 12);
        box_.set_margin_top(20);
        box_.set_margin_bottom(20);
        box_.set_margin_start(20);
        box_.set_margin_end(20);
        let msg = if entries.len() == 1 {
            let entry = &entries[0];
            if entry.desktop_entry || entry.symlink {
                format!(
                    "Удалить ярлык «{}»? Целевая папка или программа останется на месте.",
                    entry.name
                )
            } else {
                format!("Удалить «{}» навсегда?", entry.name)
            }
        } else {
            let has_link = entries.iter().any(|e| e.desktop_entry || e.symlink);
            if has_link {
                format!(
                    "Удалить выбранные элементы ({}) навсегда? Целевые папки ярлыков останутся на месте.",
                    entries.len()
                )
            } else {
                format!("Удалить выбранные элементы ({}) навсегда?", entries.len())
            }
        };
        let label = plume::label(&msg, "");
        label.set_wrap(true);
        let actions = gtk::Box::new(Orientation::Horizontal, 8);
        actions.set_halign(Align::End);
        let cancel = gtk::Button::with_label("Отмена");
        let confirm = gtk::Button::with_label("Удалить");
        confirm.add_css_class("destructive-action");
        actions.append(&cancel);
        actions.append(&confirm);
        box_.append(&label);
        box_.append(&actions);
        window.set_child(Some(&box_));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            window,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    window.destroy();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        window.add_controller(keys);
        cancel.connect_clicked(glib::clone!(
            #[weak]
            window,
            move |_| window.destroy()
        ));
        confirm.connect_clicked(glib::clone!(
            #[weak(rename_to = desktop)]
            self,
            #[weak]
            window,
            move |_| {
                window.destroy();
                let mut changed = false;
                let mut first_error = None;
                for entry in &entries {
                    let Some(path) = entry.file.path() else {
                        continue;
                    };
                    if let Err(err) = remove_entry_safely(&path) {
                        if first_error.is_none() {
                            first_error = Some(err.to_string());
                        }
                    } else {
                        desktop.positions.borrow_mut().remove(&entry.key);
                        changed = true;
                    }
                }
                if changed {
                    save_positions(&desktop.positions.borrow());
                    desktop.schedule_icons();
                }
                if let Some(err) = first_error {
                    desktop.show_error(&err);
                }
            }
        ));
        window.present();
    }

    fn prompt_delete(self: &Rc<Self>, entry: IconEntry) {
        self.prompt_delete_entries(vec![entry]);
    }

    fn prompt_create(self: &Rc<Self>, is_folder: bool) {
        let Some(dir) = desktop_dir() else {
            return;
        };
        let desired = self.menu_placement();
        let title = if is_folder {
            "Новая папка"
        } else {
            "Новый файл"
        };
        let default_name = if is_folder {
            "Новая папка"
        } else {
            "Новый файл.txt"
        };
        let window = gtk::Window::builder()
            .application(&self.app)
            .title(title)
            .default_width(360)
            .resizable(false)
            .build();
        window.add_css_class("plume-app");

        let box_ = gtk::Box::new(Orientation::Vertical, 12);
        box_.set_margin_top(20);
        box_.set_margin_bottom(20);
        box_.set_margin_start(20);
        box_.set_margin_end(20);
        box_.append(&plume::label(
            if is_folder {
                "Название папки"
            } else {
                "Имя файла"
            },
            "",
        ));
        let entry = gtk::Entry::new();
        entry.set_text(default_name);
        entry.set_activates_default(true);
        let error_label = plume::label("", "ps-muted");
        error_label.set_visible(false);

        let actions = gtk::Box::new(Orientation::Horizontal, 8);
        actions.set_halign(Align::End);
        let cancel = gtk::Button::with_label("Отмена");
        let accept = gtk::Button::with_label("Создать");
        accept.add_css_class("suggested-action");
        actions.append(&cancel);
        actions.append(&accept);

        box_.append(&entry);
        box_.append(&error_label);
        box_.append(&actions);
        window.set_child(Some(&box_));
        window.set_default_widget(Some(&accept));

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            window,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    window.destroy();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        window.add_controller(keys);

        cancel.connect_clicked(glib::clone!(
            #[weak]
            window,
            move |_| window.destroy()
        ));
        accept.connect_clicked(glib::clone!(
            #[weak(rename_to = desktop)]
            self,
            #[weak]
            window,
            #[weak]
            entry,
            #[weak]
            error_label,
            move |_| {
                let raw = entry.text();
                let name = raw.trim();
                if !valid_entry_name(name) {
                    error_label.set_text("Укажите допустимое имя без символа «/».");
                    error_label.set_visible(true);
                    return;
                }
                if let Err(err) = fs::create_dir_all(&dir) {
                    error_label.set_text(&err.to_string());
                    error_label.set_visible(true);
                    return;
                }
                let target = dir.join(name);
                let result = if is_folder {
                    fs::create_dir(&target).map(|_| ())
                } else {
                    fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&target)
                        .map(|_| ())
                };
                match result {
                    Ok(()) => {
                        let uri = gio::File::for_path(&target).uri().to_string();
                        if let Some(placement) = desired.clone() {
                            let mut positions = desktop.positions.borrow_mut();
                            positions.insert(uri.clone(), placement);
                            save_positions(&positions);
                        }
                        desktop.push_undo(UndoAction::RemoveCreated {
                            items: vec![(target.clone(), uri)],
                        });
                        desktop.schedule_icons();
                        window.destroy();
                    }
                    Err(err) => {
                        error_label.set_text(&if err.kind() == std::io::ErrorKind::AlreadyExists {
                            "Такой файл или папка уже существует.".to_owned()
                        } else {
                            err.to_string()
                        });
                        error_label.set_visible(true);
                    }
                }
            }
        ));
        window.present();
        entry.grab_focus();
        entry.select_region(0, -1);
    }

    fn schedule_icons(self: &Rc<Self>) {
        if self.pending.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(80), move || {
            if let Some(desktop) = weak.upgrade() {
                desktop.pending.borrow_mut().take();
                desktop.refresh_icons();
            }
        });
        self.pending.replace(Some(id));
    }

    fn consume_drop_hints(self: &Rc<Self>) {
        let path = drop_hint_path();
        let lock_path = path.with_file_name(".desktop-drop.lock");
        let lock_file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&lock_path)
            .ok();
        if let Some(ref f) = lock_file {
            loop {
                match rustix::fs::flock(f, rustix::fs::FlockOperation::LockExclusive) {
                    Ok(()) => break,
                    Err(rustix::io::Errno::INTR) => continue,
                    Err(_) => break,
                }
            }
        }
        let Ok(text) = fs::read_to_string(&path) else {
            return;
        };
        let _ = fs::remove_file(&path);
        drop(lock_file);
        let hints = parse_drop_hints(&text);
        if hints.is_empty() {
            return;
        }
        let primary_conn = self
            .outputs
            .borrow()
            .first()
            .and_then(|o| o.connector());
        let mut occupied_by_mon: HashMap<Option<String>, HashSet<GridCell>> = HashMap::new();
        let mut positions = self.positions.borrow_mut();
        for (uri, x, y, hint_conn) in hints {
            let target_conn = hint_conn
                .filter(|c| self.metrics_for_output(Some(c.as_str())).is_some())
                .or_else(|| primary_conn.clone());
            let metrics = self.metrics_for_output(target_conn.as_deref());
            let occupied = occupied_by_mon
                .entry(target_conn.clone())
                .or_insert_with(|| {
                    positions
                        .values()
                        .filter(|p| p.monitor == target_conn)
                        .map(|p| p.cell)
                        .collect()
                });
            let cell = match metrics {
                Some(m) => m.nearest_free_cell(m.pixel_to_cell(x, y), occupied),
                None => GridCell { col: 0, row: 0 },
            };
            occupied.insert(cell);
            positions.insert(
                uri,
                IconPlacement {
                    monitor: target_conn,
                    cell,
                },
            );
        }
        save_positions(&positions);
        drop(positions);
        self.schedule_icons();
    }

    fn update_icons(self: &Rc<Self>) {
        if let Some(id) = self.reload_timer.borrow_mut().take() {
            id.remove();
        }
        if let Some(mon) = self.desktop_monitor.borrow_mut().take() {
            mon.cancel();
        }
        let enabled = plume::pref(c"desktop.ini", c"show_icons", c"false") == "true";
        self.show_icons.set(enabled);
        let folder = enabled.then(desktop_dir).flatten().map(gio::File::for_path);
        // GtkDirectoryList's internal monitor stops updating after an atomic
        // rename replaces a tracked file (observed on GTK 4.24.2 / GLib 2.90.2).
        if let Some(dir) = folder.as_ref()
            && let Ok(monitor) =
                dir.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
        {
            self.files.set_monitored(false);
            let weak = Rc::downgrade(self);
            let watch_dir = dir.clone();
            monitor.connect_changed(move |_, _, _, event| {
                if event == gio::FileMonitorEvent::ChangesDoneHint {
                    return;
                }
                let Some(desktop) = weak.upgrade() else {
                    return;
                };
                if let Some(id) = desktop.reload_timer.borrow_mut().take() {
                    id.remove();
                }
                let weak_inner = Rc::downgrade(&desktop);
                let reload_dir = watch_dir.clone();
                let id = glib::timeout_add_local_once(Duration::from_millis(80), move || {
                    let Some(desktop) = weak_inner.upgrade() else {
                        return;
                    };
                    desktop.reload_timer.borrow_mut().take();
                    if !desktop.show_icons.get() {
                        return;
                    }
                    desktop.files.set_file(gio::File::NONE);
                    desktop.files.set_file(Some(&reload_dir));
                });
                desktop.reload_timer.replace(Some(id));
            });
            self.desktop_monitor.replace(Some(monitor));
        } else {
            self.files.set_monitored(true);
        }
        self.files.set_file(folder.as_ref());
        self.schedule_icons();
    }

    fn load_background(self: &Rc<Self>, path: PathBuf) {
        let cfg = self.wall_cfg.borrow().clone();
        let kind = plume::wallpaper::classify_wallpaper(&path);
        let eff_paused = cfg.paused || self.smart_paused.get() || !cfg.enabled;
        let sig = decode_signature(&path, &cfg, eff_paused);
        let same_sig = self.wall_sig.borrow().as_str() == sig;
        self.path.replace(Some(path.clone()));
        self.wall_kind.set(kind);
        self.apply_framing();
        if let Some(st) = plume::wallpaper::current_wallpaper_state_path() {
            let _ = plume::runtime::write_changed(&st, &format!("{}\n", path.display()));
        }
        if same_sig {
            return;
        }
        self.wall_sig.replace(sig);
        let next_gen = self.media_gen.get().wrapping_add(1);
        self.media_gen.set(next_gen);
        if let Some(mut mp) = self.media_player.borrow_mut().take() {
            mp.stop_worker();
        }

        if kind == WallpaperKind::StaticImage && !cfg.has_ffmpeg_effects() {
            let path_str = path.to_string_lossy().into_owned();
            let weak = Rc::downgrade(self);
            plume::load_texture_async(&path_str, move |result| {
                let Some(desktop) = weak.upgrade() else {
                    return;
                };
                if desktop.media_gen.get() != next_gen {
                    return;
                }
                match result {
                    Ok(texture) => {
                        desktop.background.replace(Some(texture));
                        desktop.paint();
                    }
                    Err(error) => {
                        eprintln!("Обои: {error}");
                        let fallback = plume::theme_wallpaper();
                        if path != fallback {
                            desktop.wall_sig.borrow_mut().clear();
                            desktop.load_background(fallback);
                        }
                    }
                }
            });
            return;
        }

        let player = start_media_player(self, path, cfg, kind, eff_paused, next_gen);
        self.media_player.replace(Some(player));
    }

    fn update_wallpaper(self: &Rc<Self>) {
        let cfg = WallpaperConfig::load();
        let pref_path = glib::user_config_dir().join("plume/wallpaper");
        let pref = std::fs::read_to_string(pref_path)
            .ok()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .map(PathBuf::from)
            .filter(|path| Path::is_file(path));
        let pref_changed = *self.last_pref_wallpaper.borrow() != pref;
        *self.last_pref_wallpaper.borrow_mut() = pref.clone();
        let playlist_valid: Vec<PathBuf> = if cfg.playlist_enabled {
            cfg.playlist
                .iter()
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .collect()
        } else {
            Vec::new()
        };
        let path = if !playlist_valid.is_empty() {
            if pref_changed
                && let Some(ref p) = pref
                && let Some(pos) = playlist_valid.iter().position(|item| item == p)
            {
                self.playlist_index.set(pos);
                self.playlist_last_switch.set(Instant::now());
            }
            let idx = self.playlist_index.get() % playlist_valid.len();
            self.playlist_index.set(idx);
            playlist_valid[idx].clone()
        } else {
            pref.unwrap_or_else(plume::theme_wallpaper)
        };
        self.wall_cfg.replace(cfg);
        self.load_background(path);
    }

    fn poll_wallpaper_state(self: &Rc<Self>) {
        let cfg = self.wall_cfg.borrow().clone();
        if cfg.playlist_enabled {
            let count = cfg.playlist.iter().filter(|p| Path::new(p).is_file()).count();
            if count >= 2
                && self.playlist_last_switch.get().elapsed()
                    >= Duration::from_secs(cfg.playlist_interval_secs.clamp(10, 3600) as u64)
            {
                self.advance_playlist();
            }
        }
        if !self.wall_kind.get().is_animated() {
            if self.smart_paused.replace(false)
                && let Some(p) = self.path.borrow().clone()
            {
                self.load_background(p);
            }
            return;
        }
        let battery_pause = cfg.pause_on_battery && is_battery_discharging();
        let check_fs = cfg.pause_on_fullscreen;
        let check_max = cfg.pause_on_maximized;
        thread_local! {
            static POLL_GEN: Cell<u64> = const { Cell::new(0) };
        }
        let my_gen = POLL_GEN.with(|g| {
            let next = g.get().wrapping_add(1);
            g.set(next);
            next
        });
        if battery_pause || (!check_fs && !check_max) {
            if self.smart_paused.replace(battery_pause) != battery_pause
                && let Some(p) = self.path.borrow().clone()
            {
                self.load_background(p);
            }
            return;
        }
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let window_pause = gio::spawn_blocking(move || has_window_state(check_fs, check_max))
                .await
                .unwrap_or(false);
            if POLL_GEN.with(|g| g.get()) != my_gen {
                return;
            }
            let Some(desktop) = weak.upgrade() else {
                return;
            };
            if !desktop.wall_kind.get().is_animated() {
                return;
            }
            if desktop.smart_paused.replace(window_pause) != window_pause
                && let Some(p) = desktop.path.borrow().clone()
            {
                desktop.load_background(p);
            }
        });
    }

    fn monitors_changed(self: &Rc<Self>, monitors: &gio::ListModel) {
        self.cancel_drag();
        let old = std::mem::take(&mut *self.outputs.borrow_mut());
        drop(old);
        let mut created = Vec::with_capacity(monitors.n_items() as usize);
        for index in 0..monitors.n_items() {
            if let Some(monitor) = monitors.item(index).and_downcast::<gdk::Monitor>() {
                created.push(Output::new(self, &monitor));
            }
        }
        self.outputs.replace(created);
        self.apply_framing();
        self.paint();
        self.position_icons();
        self.schedule_icons();
    }
}

fn install_desktop_css() {
    if let Some(display) = gdk::Display::default() {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(
            ".desktop-item.selected { background: alpha(@plume_accent, 0.32); box-shadow: inset 0 0 0 1px alpha(@plume_accent, 0.78); border-radius: 10px; }\n\
             .desktop-item.selected:hover { background: alpha(@plume_accent, 0.38); }\n\
             .desktop-item.dragging { opacity: 0.85; }\n\
             .desktop-item.drag-source { opacity: 0.0; }\n\
             .desktop-marquee { background: alpha(@plume_accent, 0.22); border: 1px solid alpha(@plume_accent, 0.85); border-radius: 4px; }\n\
             .desktop-marquee.clip-left { border-left-style: none; border-top-left-radius: 0; border-bottom-left-radius: 0; }\n\
             .desktop-marquee.clip-right { border-right-style: none; border-top-right-radius: 0; border-bottom-right-radius: 0; }\n\
             .desktop-marquee.clip-top { border-top-style: none; border-top-left-radius: 0; border-top-right-radius: 0; }\n\
             .desktop-marquee.clip-bottom { border-bottom-style: none; border-bottom-left-radius: 0; border-bottom-right-radius: 0; }\n",
        );
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_USER + 5,
        );
    }
}

fn activate(app: &gtk::Application, slot: &Rc<RefCell<Option<Rc<Desktop>>>>) {
    if slot.borrow().is_some() {
        return;
    }
    let hold = app.hold();
    plume::install_style(app);
    install_desktop_css();

    let wall_css = gtk::CssProvider::new();
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &wall_css,
            gtk::STYLE_PROVIDER_PRIORITY_USER + 4,
        );
    }
    let files = gtk::DirectoryList::new(Some("standard::*"), gio::File::NONE);
    let desktop = Rc::new(Desktop {
        app: app.clone(),
        _hold: hold,
        outputs: RefCell::default(),
        files,
        background: RefCell::default(),
        path: RefCell::default(),
        wall_cfg: RefCell::new(WallpaperConfig::load()),
        wall_kind: Cell::new(WallpaperKind::StaticImage),
        wall_sig: RefCell::new(String::new()),
        wall_css,
        media_player: RefCell::new(None),
        media_gen: Cell::new(0),
        smart_paused: Cell::new(false),
        last_pref_wallpaper: RefCell::new(None),
        playlist_index: Cell::new(0),
        playlist_last_switch: Cell::new(Instant::now()),
        show_icons: Cell::new(false),
        margins: Cell::new(icon_margins(plume::panel_edge(), 100)),
        positions: RefCell::new(load_positions()),
        selected: RefCell::new(HashSet::new()),
        active_drag: RefCell::new(None),
        menu_target: RefCell::new((None, (0.0, 0.0))),
        undo_stack: RefCell::new(Vec::new()),
        clipboard_provider: RefCell::new(None),
        pending: RefCell::new(None),
        desktop_monitor: RefCell::new(None),
        reload_timer: RefCell::new(None),
    });

    desktop.files.connect_items_changed(glib::clone!(
        #[weak]
        desktop,
        move |_, _, _, _| desktop.schedule_icons()
    ));
    if let Some(display) = gdk::Display::default() {
        let monitors = display.monitors();
        monitors.connect_items_changed(glib::clone!(
            #[weak]
            desktop,
            move |model, _, _, _| desktop.monitors_changed(model)
        ));
        desktop.monitors_changed(&monitors);
    }
    plume::watch(
        &desktop.files,
        "wallpaper",
        glib::clone!(
            #[weak]
            desktop,
            move || desktop.update_wallpaper()
        ),
    );
    plume::watch(
        &desktop.files,
        "wallpaper.ini",
        glib::clone!(
            #[weak]
            desktop,
            move || desktop.update_wallpaper()
        ),
    );
    plume::watch(
        &desktop.files,
        "theme.ini",
        glib::clone!(
            #[weak]
            desktop,
            move || desktop.update_wallpaper()
        ),
    );
    plume::watch(
        &desktop.files,
        "panel.ini",
        glib::clone!(
            #[weak]
            desktop,
            move || desktop.position_icons()
        ),
    );
    plume::watch(
        &desktop.files,
        "desktop.ini",
        glib::clone!(
            #[weak]
            desktop,
            move || desktop.update_icons()
        ),
    );
    plume::watch(
        &desktop.files,
        "desktop-drop.ini",
        glib::clone!(
            #[weak]
            desktop,
            move || desktop.consume_drop_hints()
        ),
    );
    desktop.update_wallpaper();
    desktop.update_icons();
    desktop.consume_drop_hints();

    let weak_poll = Rc::downgrade(&desktop);
    glib::timeout_add_seconds_local(2, move || {
        let Some(d) = weak_poll.upgrade() else {
            return glib::ControlFlow::Break;
        };
        d.poll_wallpaper_state();
        glib::ControlFlow::Continue
    });

    slot.replace(Some(desktop.clone()));
    let weak_shutdown = Rc::downgrade(&desktop);
    let slot_shutdown = slot.clone();
    app.connect_shutdown(move |_| {
        if let Some(d) = weak_shutdown.upgrade() {
            if let Some(mut mp) = d.media_player.borrow_mut().take() {
                mp.stop_worker();
            }
            d.outputs.borrow_mut().clear();
        }
        slot_shutdown.borrow_mut().take();
    });
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::new(Some("org.plume.Desktop"), gio::ApplicationFlags::empty());
    let slot: Rc<RefCell<Option<Rc<Desktop>>>> = Rc::default();
    let slot_act = slot.clone();
    app.connect_activate(move |app| activate(app, &slot_act));
    app.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_margins_follow_panel_edge_and_clamp_scale() {
        assert_eq!(icon_margins(PanelEdge::Top, 100), (52, 82, 12));
        assert_eq!(icon_margins(PanelEdge::Top, 50), (42, 82, 12));
        assert_eq!(icon_margins(PanelEdge::Top, 200), (72, 82, 12));
        assert_eq!(icon_margins(PanelEdge::Bottom, 125), (82, 62, 12));
        assert_eq!(icon_margins(PanelEdge::Left, 100), (12, 12, 60));
        assert_eq!(icon_margins(PanelEdge::Right, 100), (12, 12, 82));
    }

    #[test]
    fn grid_snapping_and_positions_round_trip() {
        let metrics = GridMetrics::from_bounds(640, 480, 52, 82, 12);
        assert_eq!(metrics.pixel_to_cell(15.0, 55.0), GridCell { col: 0, row: 0 });
        assert_eq!(metrics.pixel_to_cell(240.0, 160.0), GridCell { col: 2, row: 1 });
        let occupied = HashSet::from([GridCell { col: 0, row: 0 }, GridCell { col: 0, row: 1 }]);
        assert_eq!(metrics.first_free_cell(&occupied), GridCell { col: 0, row: 2 });
        assert_eq!(
            metrics.nearest_free_cell(GridCell { col: 0, row: 0 }, &occupied),
            GridCell { col: 1, row: 0 }
        );
        let mut map = HashMap::new();
        map.insert(
            "builtin:home".to_owned(),
            IconPlacement {
                monitor: None,
                cell: GridCell { col: 2, row: 1 },
            },
        );
        map.insert(
            "builtin:trash".to_owned(),
            IconPlacement {
                monitor: Some("HDMI-A-1".to_owned()),
                cell: GridCell { col: 3, row: 0 },
            },
        );
        let text = format_positions(&map);
        assert!(text.contains("builtin:home=2,1\n"));
        assert!(text.contains("builtin:trash=3,0@HDMI-A-1\n"));
        assert_eq!(parse_positions(&text), map);
        assert_eq!(
            parse_positions("legacy=1,2\nwith_mon=4,5@DP-1\nbad=1,2@\n"),
            HashMap::from([
                (
                    "legacy".to_owned(),
                    IconPlacement {
                        monitor: None,
                        cell: GridCell { col: 1, row: 2 },
                    },
                ),
                (
                    "with_mon".to_owned(),
                    IconPlacement {
                        monitor: Some("DP-1".to_owned()),
                        cell: GridCell { col: 4, row: 5 },
                    },
                ),
                (
                    "bad".to_owned(),
                    IconPlacement {
                        monitor: None,
                        cell: GridCell { col: 1, row: 2 },
                    },
                ),
            ])
        );
        assert!(valid_entry_name("notes.txt"));
        assert!(!valid_entry_name("../oops"));
        assert!(!valid_entry_name("a/b"));
        assert!(!valid_entry_name(""));
    }

    #[test]
    fn desktop_entry_rename_preserves_target_and_strips_localized_names() {
        let src = "[Desktop Entry]\nType=Link\nName=Docs\nName[ru]=Документы\nIcon=folder\nURL=file:///home/u/Docs\n";
        let meta_default = parse_desktop_entry_meta_with_keys(src, &[]);
        assert!(meta_default.is_link);
        assert_eq!(meta_default.name.as_deref(), Some("Docs"));
        assert_eq!(meta_default.icon.as_deref(), Some("folder"));
        assert_eq!(meta_default.url.as_deref(), Some("file:///home/u/Docs"));
        let meta_ru = parse_desktop_entry_meta_with_keys(
            src,
            &["Name[ru_RU]".to_owned(), "Name[ru]".to_owned()],
        );
        assert_eq!(meta_ru.name.as_deref(), Some("Документы"));
        let updated = update_desktop_entry_name(src, "Проекты").unwrap();
        assert!(updated.contains("Name=Проекты\n"));
        assert!(!updated.contains("Name[ru]="));
        assert!(updated.contains("URL=file:///home/u/Docs\n"));
    }

    #[test]
    fn clipboard_uri_parser_handles_copy_and_cut() {
        let (cut, files) = parse_clipboard_uris("cut\nfile:///tmp/a\n#comment\n", true);
        assert!(cut);
        assert_eq!(files.len(), 1);
        let (cut2, files2) = parse_clipboard_uris("file:///tmp/b\r\n", false);
        assert!(!cut2);
        assert_eq!(files2.len(), 1);
    }

    #[test]
    fn drop_hint_parser_handles_valid_and_invalid_lines() {
        let hints = parse_drop_hints(
            "file:///tmp/app.desktop=512,260\nfile:///tmp/app2.desktop=100,200,DP-1\nbad\nfile:///tmp/neg.desktop=-1,10\n",
        );
        assert_eq!(
            hints,
            vec![
                ("file:///tmp/app.desktop".to_owned(), 512.0, 260.0, None),
                (
                    "file:///tmp/app2.desktop".to_owned(),
                    100.0,
                    200.0,
                    Some("DP-1".to_owned())
                ),
            ]
        );
        let rect = SelectionRect::from_points(200.0, 300.0, 50.0, 100.0);
        assert_eq!(
            rect,
            SelectionRect {
                x: 50.0,
                y: 100.0,
                w: 150.0,
                h: 200.0,
            }
        );
        assert!(rect.intersects(12.0, 52.0, 104.0, 96.0));
        assert!(!rect.intersects(400.0, 400.0, 104.0, 96.0));
    }

    #[test]
    fn trashinfo_parser_decodes_percent_encoded_paths() {
        let info = "[Trash Info]\nPath=/home/u/Desktop/docs%20(1).desktop\nDeletionDate=2026-12-21T17:30:00\n";
        assert_eq!(
            trashinfo_original_path(info),
            Some(PathBuf::from("/home/u/Desktop/docs (1).desktop"))
        );
        let ru = "[Trash Info]\nPath=/tmp/%D0%A4%D0%B0%D0%B9%D0%BB.txt\n";
        assert_eq!(
            trashinfo_original_path(ru),
            Some(PathBuf::from("/tmp/Файл.txt"))
        );
        assert_eq!(trashinfo_original_path("[Other]\nPath=/tmp/a\n"), None);
    }

    #[test]
    fn multimonitor_marquee_clipping_and_target_output_selection() {
        let left = OutputBounds {
            x: 0.0,
            y: 0.0,
            w: 800.0,
            h: 600.0,
        };
        let right = OutputBounds {
            x: 800.0,
            y: 100.0,
            w: 640.0,
            h: 480.0,
        };
        let rect = SelectionRect::from_points(700.0, 200.0, 950.0, 400.0);
        let c_left = clip_rect_to_output(rect, left).expect("left clip");
        assert_eq!(
            c_left,
            ClippedMarquee {
                rect: SelectionRect {
                    x: 700.0,
                    y: 200.0,
                    w: 100.0,
                    h: 200.0,
                },
                clip_left: false,
                clip_right: true,
                clip_top: false,
                clip_bottom: false,
            }
        );
        let c_right = clip_rect_to_output(rect, right).expect("right clip");
        assert_eq!(
            c_right,
            ClippedMarquee {
                rect: SelectionRect {
                    x: 0.0,
                    y: 100.0,
                    w: 150.0,
                    h: 200.0,
                },
                clip_left: true,
                clip_right: false,
                clip_top: false,
                clip_bottom: false,
            }
        );
        assert!(clip_rect_to_output(SelectionRect::from_points(10.0, 10.0, 50.0, 50.0), right).is_none());

        let bounds = [left, right];
        assert_eq!(choose_target_output_idx(&bounds, 799.0, 300.0), Some(0));
        assert_eq!(choose_target_output_idx(&bounds, 800.0, 300.0), Some(1));
        assert_eq!(choose_target_output_idx(&bounds, 1000.0, 20.0), Some(1));
        assert_eq!(choose_target_output_idx(&bounds, 400.0, 900.0), Some(0));

        let outputs = vec![
            (Some("HEADLESS-1".to_owned()), left),
            (Some("HEADLESS-2".to_owned()), right),
        ];
        let on_second = IconPlacement {
            monitor: Some("HEADLESS-2".to_owned()),
            cell: GridCell { col: 1, row: 1 },
        };
        let on_missing = IconPlacement {
            monitor: Some("DP-9".to_owned()),
            cell: GridCell { col: 1, row: 1 },
        };
        assert_eq!(resolve_output_idx(&outputs, Some(&on_second)), 1);
        assert_eq!(resolve_output_idx(&outputs, Some(&on_missing)), 0);
        assert_eq!(resolve_output_idx(&outputs, None), 0);
    }
}
