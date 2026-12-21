#![forbid(unsafe_code)]

use gtk::{Align, ContentFit, Orientation, gdk, gio, glib, pango, prelude::*};
use plume::PanelEdge;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    ffi::{CStr, CString, OsString},
    fs,
    io::Write,
    os::unix::{ffi::OsStringExt, fs::PermissionsExt},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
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

fn parse_desktop_entry_meta(content: &str) -> DesktopEntryMeta {
    let mut meta = DesktopEntryMeta::default();
    let mut in_main = false;
    let mut fallback_name = None;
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
            _ if key.starts_with("Name[") && key.ends_with(']') && fallback_name.is_none() => {
                fallback_name = Some(val.to_owned());
            }
            _ => {}
        }
    }
    if meta.name.is_none() {
        meta.name = fallback_name;
    }
    meta
}

fn update_desktop_entry_name(content: &str, new_name: &str) -> String {
    let mut out = Vec::new();
    let mut in_main = false;
    let mut wrote_name = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_main && !wrote_name {
                out.push(format!("Name={new_name}"));
                wrote_name = true;
            }
            in_main = trimmed == "[Desktop Entry]";
            out.push(line.to_owned());
            continue;
        }
        if in_main {
            if trimmed.starts_with("Name=") {
                if !wrote_name {
                    out.push(format!("Name={new_name}"));
                    wrote_name = true;
                }
                continue;
            }
            if trimmed.starts_with("Name[") && trimmed.contains('=') {
                continue;
            }
        }
        out.push(line.to_owned());
    }
    if in_main && !wrote_name {
        out.push(format!("Name={new_name}"));
    }
    let mut text = out.join("\n");
    if content.ends_with('\n') || !text.is_empty() {
        text.push('\n');
    }
    text
}

fn unique_dest_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if fs::symlink_metadata(&candidate).is_err() {
        return candidate;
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
            return next;
        }
    }
    candidate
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
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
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

fn find_new_trash_item(
    before: &HashSet<OsString>,
    orig_path: &Path,
    key: String,
    cell: Option<GridCell>,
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
        let name_str = name.to_string_lossy();
        let Some(stem) = name_str.strip_suffix(".trashinfo") else {
            continue;
        };
        return Some(TrashedItem {
            trash_file: files_dir.join(stem),
            trash_info: info_path,
            orig_path: orig_path.to_path_buf(),
            key,
            cell,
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
            && source.parent().is_some_and(|p| p == gio::File::for_path(&dir))
        {
            continue;
        } else {
            unique_dest_path(&dir, &base_str)
        };
        let dest = gio::File::for_path(&dest_path);
        if is_shortcut && !is_move {
            let src = src_path.unwrap();
            fs::copy(&src, &dest_path).map_err(|e| e.to_string())?;
            if let Ok(meta) = fs::metadata(&dest_path) {
                let mut perms = meta.permissions();
                perms.set_mode(perms.mode() | 0o111);
                let _ = fs::set_permissions(&dest_path, perms);
            }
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

fn parse_drop_hints(text: &str) -> Vec<(String, f64, f64)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((key, value)) = line.rsplit_once('=') else {
            continue;
        };
        let Some((xs, ys)) = value.split_once(',') else {
            continue;
        };
        if let (Ok(x), Ok(y)) = (xs.trim().parse::<f64>(), ys.trim().parse::<f64>())
            && x.is_finite()
            && y.is_finite()
            && x >= 0.0
            && y >= 0.0
        {
            out.push((key.to_owned(), x, y));
        }
    }
    out
}

fn positions_path() -> PathBuf {
    glib::user_config_dir()
        .join("plume")
        .join("desktop-positions.ini")
}

fn parse_positions(text: &str) -> HashMap<String, GridCell> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
            continue;
        }
        let Some((key, value)) = line.rsplit_once('=') else {
            continue;
        };
        let Some((c, r)) = value.split_once(',') else {
            continue;
        };
        if let (Ok(col), Ok(row)) = (c.trim().parse::<i32>(), r.trim().parse::<i32>())
            && col >= 0
            && row >= 0
        {
            map.insert(key.to_owned(), GridCell { col, row });
        }
    }
    map
}

fn format_positions(map: &HashMap<String, GridCell>) -> String {
    let mut entries: Vec<(&String, &GridCell)> = map.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    let mut out = String::from("[Positions]\n");
    for (key, cell) in entries {
        out.push_str(&format!("{key}={},{}\n", cell.col, cell.row));
    }
    out
}

fn load_positions() -> HashMap<String, GridCell> {
    fs::read_to_string(positions_path())
        .map(|text| parse_positions(&text))
        .unwrap_or_default()
}

fn save_positions(map: &HashMap<String, GridCell>) {
    let path = positions_path();
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("ini.tmp");
    if let Ok(mut file) = fs::File::create(&tmp)
        && file.write_all(format_positions(map).as_bytes()).is_ok()
    {
        let _ = fs::rename(&tmp, &path);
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
    cell: Option<GridCell>,
}

enum UndoAction {
    MoveIcon {
        key: String,
        from: GridCell,
    },
    RestoreDesktopEntry {
        path: PathBuf,
        old_content: String,
    },
    RenamePath {
        old_path: PathBuf,
        new_path: PathBuf,
        old_key: String,
        old_cell: Option<GridCell>,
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
    file: gio::File,
    directory: bool,
    builtin: bool,
    desktop_entry: bool,
    symlink: bool,
    widget: gtk::Box,
    cell: GridCell,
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

enum DragState {
    Icon {
        index: usize,
        start_x: f64,
        start_y: f64,
        dragging: bool,
    },
    Marquee {
        origin_x: f64,
        origin_y: f64,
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

struct Output {
    window: gtk::ApplicationWindow,
    monitor: gdk::Monitor,
    picture: gtk::Picture,
    canvas: gtk::Fixed,
    marquee: gtk::Box,
    popover: RefCell<Option<gtk::Popover>>,
    menu_point: Cell<(f64, f64)>,
    items: RefCell<Vec<IconEntry>>,
    selected: RefCell<HashSet<String>>,
    drag: RefCell<Option<DragState>>,
    pending_open: RefCell<Option<(gio::File, bool)>>,
}

impl Drop for Output {
    fn drop(&mut self) {
        if let Some(popover) = self.popover.take()
            && popover.parent().is_some()
        {
            popover.unparent();
        }
        self.window.destroy();
    }
}

impl Output {
    fn new(desktop: &Rc<Desktop>, monitor: &gdk::Monitor, primary: bool) -> Rc<Self> {
        let window = gtk::ApplicationWindow::new(&desktop.app);
        window.add_css_class("plume-desktop-bg");
        plume::desktop_layer_init(&window, monitor);

        let area = gtk::Overlay::new();
        window.set_child(Some(&area));
        let picture = gtk::Picture::new();
        picture.set_can_shrink(true);
        picture.set_content_fit(ContentFit::Cover);
        area.set_child(Some(&picture));

        let canvas = gtk::Fixed::new();
        canvas.set_hexpand(true);
        canvas.set_vexpand(true);
        area.add_overlay(&canvas);

        let marquee_layer = gtk::Fixed::new();
        marquee_layer.set_hexpand(true);
        marquee_layer.set_vexpand(true);
        marquee_layer.set_can_target(false);
        let marquee = gtk::Box::new(Orientation::Vertical, 0);
        marquee.add_css_class("desktop-marquee");
        marquee.set_can_target(false);
        marquee.set_visible(false);
        marquee_layer.put(&marquee, 0.0, 0.0);
        area.add_overlay(&marquee_layer);

        let output = Rc::new(Self {
            window,
            monitor: monitor.clone(),
            picture,
            canvas,
            marquee,
            popover: RefCell::new(None),
            menu_point: Cell::new((0.0, 0.0)),
            items: RefCell::new(Vec::new()),
            selected: RefCell::new(HashSet::new()),
            drag: RefCell::new(None),
            pending_open: RefCell::new(None),
        });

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
                    output.select_single(Some(&entry.key));
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    output.show_item_menu(&desktop, &area, x, y, entry);
                } else {
                    output.select_single(None);
                    output.show_menu(&desktop, &area, x, y);
                }
            }
        ));
        area.add_controller(right);

        if primary {
            let drop_target = gtk::DropTarget::new(
                gdk::FileList::static_type(),
                gdk::DragAction::COPY | gdk::DragAction::MOVE,
            );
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
                    let is_move = target
                        .current_drop()
                        .is_some_and(|drop| drop.actions() == gdk::DragAction::MOVE);
                    let cell = output.metrics(desktop.margins.get()).pixel_to_cell(x, y);
                    desktop.handle_paste_or_drop(files, is_move, Some(cell));
                    true
                }
            ));
            output.canvas.add_controller(drop_target);
            let click = gtk::GestureClick::new();
            click.set_button(1);
            click.connect_pressed(glib::clone!(
                #[weak]
                output,
                move |_, n_press, x, y| {
                    let hit = output.hit_test(x, y);
                    match hit {
                        None => {
                            output.pending_open.replace(None);
                            output.select_keys(HashSet::new());
                        }
                        Some((idx, _)) => {
                            let (key, file, directory) = {
                                let items = output.items.borrow();
                                let item = &items[idx];
                                (item.key.clone(), item.file.clone(), item.directory)
                            };
                            output.select_single(Some(&key));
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
                move |_, x, y| {
                    match output.hit_test(x, y) {
                        Some((idx, (sx, sy))) => {
                            let key = output.items.borrow()[idx].key.clone();
                            output.select_single(Some(&key));
                            output.drag.replace(Some(DragState::Icon {
                                index: idx,
                                start_x: sx,
                                start_y: sy,
                                dragging: false,
                            }));
                        }
                        None => {
                            output.select_keys(HashSet::new());
                            output.drag.replace(Some(DragState::Marquee {
                                origin_x: x,
                                origin_y: y,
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
                    let mut slot = output.drag.borrow_mut();
                    let Some(state) = slot.as_mut() else {
                        return;
                    };
                    match state {
                        DragState::Icon {
                            index,
                            start_x,
                            start_y,
                            dragging,
                        } => {
                            if !*dragging && dx.hypot(dy) < DRAG_THRESHOLD {
                                return;
                            }
                            *dragging = true;
                            output.pending_open.replace(None);
                            let metrics = output.metrics(desktop.margins.get());
                            let max_x = f64::from(metrics.left + (metrics.cols - 1) * CELL_W);
                            let max_y = f64::from(metrics.top + (metrics.rows - 1) * CELL_H);
                            let nx = (*start_x + dx).clamp(f64::from(metrics.left), max_x);
                            let ny = (*start_y + dy).clamp(f64::from(metrics.top), max_y);
                            if let Some(item) = output.items.borrow().get(*index) {
                                item.widget.add_css_class("dragging");
                                output.canvas.move_(&item.widget, nx, ny);
                            }
                        }
                        DragState::Marquee {
                            origin_x,
                            origin_y,
                            active,
                        } => {
                            if !*active && dx.hypot(dy) < DRAG_THRESHOLD {
                                return;
                            }
                            *active = true;
                            output.pending_open.replace(None);
                            let rect = SelectionRect::from_points(
                                *origin_x,
                                *origin_y,
                                *origin_x + dx,
                                *origin_y + dy,
                            );
                            if let Some(layer) = output.marquee.parent().and_downcast::<gtk::Fixed>()
                            {
                                layer.move_(&output.marquee, rect.x, rect.y);
                            }
                            output
                                .marquee
                                .set_size_request(rect.w.round() as i32, rect.h.round() as i32);
                            output.marquee.set_visible(true);
                            let hits: HashSet<String> = output
                                .items
                                .borrow()
                                .iter()
                                .filter(|item| {
                                    let (ix, iy) = output.canvas.child_position(&item.widget);
                                    rect.intersects(ix, iy, f64::from(ICON_W), f64::from(ICON_H))
                                })
                                .map(|item| item.key.clone())
                                .collect();
                            output.select_keys(hits);
                        }
                    }
                }
            ));
            drag.connect_drag_end(glib::clone!(
                #[weak]
                output,
                #[weak]
                desktop,
                move |_, dx, dy| {
                    let Some(state) = output.drag.take() else {
                        return;
                    };
                    match state {
                        DragState::Marquee { .. } => {
                            output.marquee.set_visible(false);
                        }
                        DragState::Icon {
                            index,
                            start_x,
                            start_y,
                            dragging,
                        } => {
                            let metrics = output.metrics(desktop.margins.get());
                            let mut items = output.items.borrow_mut();
                            let Some(item) = items.get(index) else {
                                return;
                            };
                            item.widget.remove_css_class("dragging");
                            if !dragging {
                                return;
                            }
                            let occupied: HashSet<GridCell> = items
                                .iter()
                                .enumerate()
                                .filter(|(i, _)| *i != index)
                                .map(|(_, entry)| entry.cell)
                                .collect();
                            let desired = metrics.pixel_to_cell(start_x + dx, start_y + dy);
                            let target = metrics.nearest_free_cell(desired, &occupied);
                            let (px, py) = metrics.cell_to_pixel(target);
                            output.canvas.move_(&item.widget, px, py);
                            let key = item.key.clone();
                            let old_cell = item.cell;
                            items[index].cell = target;
                            drop(items);
                            if target != old_cell {
                                let mut positions = desktop.positions.borrow_mut();
                                positions.insert(key.clone(), target);
                                save_positions(&positions);
                                drop(positions);
                                desktop.push_undo(UndoAction::MoveIcon { key, from: old_cell });
                            }
                        }
                    }
                }
            ));
            output.canvas.add_controller(drag);

            let keys = gtk::EventControllerKey::new();
            keys.connect_key_pressed(glib::clone!(
                #[weak]
                output,
                #[weak]
                desktop,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, key, _, modifiers| {
                    if modifiers.contains(gdk::ModifierType::CONTROL_MASK)
                        && !modifiers.contains(gdk::ModifierType::SHIFT_MASK)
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
                    let entries = output.selected_deletable_entries();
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
        }

        output.window.present();
        output
    }

    fn metrics(&self, margins: (i32, i32, i32)) -> GridMetrics {
        let (top, bottom, left) = margins;
        let geom = self.monitor.geometry();
        let width = if self.canvas.width() > 0 {
            self.canvas.width()
        } else {
            geom.width()
        };
        let height = if self.canvas.height() > 0 {
            self.canvas.height()
        } else {
            geom.height()
        };
        GridMetrics::from_bounds(width, height, top, bottom, left)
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

    fn select_keys(&self, keys: HashSet<String>) {
        for item in self.items.borrow().iter() {
            if keys.contains(&item.key) {
                item.widget.add_css_class("selected");
            } else {
                item.widget.remove_css_class("selected");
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
        self.items
            .borrow()
            .iter()
            .filter(|item| !item.builtin && selected.contains(&item.key))
            .cloned()
            .collect()
    }

    fn clear_icons(&self) {
        let keep_marquee = matches!(*self.drag.borrow(), Some(DragState::Marquee { .. }));
        if !keep_marquee {
            self.drag.replace(None);
            self.marquee.set_visible(false);
        }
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
                    desktop.trash_entries(&[trash_entry.clone()]);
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
        let pop_cleanup = pop.clone();
        pop.connect_closed(move |_| {
            if pop_cleanup.parent().is_some() {
                pop_cleanup.unparent();
            }
        });
        pop.popup();
    }

    fn show_menu(&self, desktop: &Rc<Desktop>, anchor: &gtk::Overlay, x: f64, y: f64) {
        self.menu_point.set((x, y));
        let mut slot = self.popover.borrow_mut();
        let popover = slot.get_or_insert_with(|| {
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
            pop
        });
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.popup();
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
    outputs: RefCell<Vec<Rc<Output>>>,
    files: gtk::DirectoryList,
    background: RefCell<Option<gdk::Texture>>,
    path: RefCell<Option<PathBuf>>,
    show_icons: Cell<bool>,
    margins: Cell<(i32, i32, i32)>,
    positions: RefCell<HashMap<String, GridCell>>,
    undo_stack: RefCell<Vec<UndoAction>>,
    clipboard_provider: RefCell<Option<gdk::ContentProvider>>,
    pending: RefCell<Option<glib::SourceId>>,
}

impl Drop for Desktop {
    fn drop(&mut self) {
        if let Some(id) = self.pending.borrow_mut().take() {
            id.remove();
        }
    }
}

impl Desktop {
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
                if let Err(err) = fs::write(&path, old_content) {
                    self.show_error(&err.to_string());
                } else {
                    self.schedule_icons();
                }
            }
            UndoAction::RenamePath {
                old_path,
                new_path,
                old_key,
                old_cell,
            } => {
                if fs::symlink_metadata(&old_path).is_ok() {
                    self.show_error("Не удалось отменить переименование: исходное имя уже занято.");
                    return;
                }
                if let Err(err) = fs::rename(&new_path, &old_path) {
                    self.show_error(&err.to_string());
                    return;
                }
                let new_uri = gio::File::for_path(&new_path).uri().to_string();
                let mut positions = self.positions.borrow_mut();
                positions.remove(&new_uri);
                if let Some(cell) = old_cell {
                    positions.insert(old_key, cell);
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
                    let res = fs::rename(&dest_path, &orig_path).or_else(|_| {
                        plume::transfer_file(
                            &gio::File::for_path(&dest_path),
                            &gio::File::for_path(&orig_path),
                            true,
                            &cancel,
                            |_, _| {},
                        )
                        .map_err(|e| std::io::Error::other(e.message().to_owned()))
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
                    let res = fs::rename(&item.trash_file, &item.orig_path).or_else(|_| {
                        plume::transfer_file(
                            &gio::File::for_path(&item.trash_file),
                            &gio::File::for_path(&item.orig_path),
                            true,
                            &cancel,
                            |_, _| {},
                        )
                        .map_err(|e| std::io::Error::other(e.message().to_owned()))
                    });
                    match res {
                        Ok(()) => {
                            let _ = fs::remove_file(&item.trash_info);
                            if let Some(cell) = item.cell {
                                self.positions.borrow_mut().insert(item.key, cell);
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

    fn position_icons(&self) {
        let scale = plume::pref(c"panel.ini", c"scale", c"100")
            .parse::<i32>()
            .unwrap_or(100);
        self.margins.set(icon_margins(plume::panel_edge(), scale));
        self.refresh_icons();
    }

    fn refresh_icons(&self) {
        let outputs = self.outputs.borrow();
        let Some(first) = outputs.first() else {
            return;
        };
        let prev_selected = first.selected.borrow().clone();
        first.clear_icons();
        if !self.show_icons.get() {
            return;
        }
        let metrics = first.metrics(self.margins.get());
        let mut raw_items: Vec<(String, gio::File, String, gio::Icon, bool, bool, bool, bool)> = vec![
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

        let positions = self.positions.borrow();
        let mut occupied = HashSet::new();
        let mut placed: Vec<(usize, GridCell)> = Vec::with_capacity(raw_items.len());
        let mut unplaced = Vec::new();
        for (idx, item) in raw_items.iter().enumerate() {
            if let Some(&saved) = positions.get(&item.0) {
                let cell = metrics.nearest_free_cell(saved, &occupied);
                occupied.insert(cell);
                placed.push((idx, cell));
            } else {
                unplaced.push(idx);
            }
        }
        for idx in unplaced {
            let cell = metrics.first_free_cell(&occupied);
            occupied.insert(cell);
            placed.push((idx, cell));
        }
        drop(positions);
        placed.sort_by_key(|(idx, _)| *idx);

        let mut entries = Vec::with_capacity(raw_items.len());
        for (idx, cell) in placed {
            let (key, file, name, icon, directory, builtin, desktop_entry, symlink) =
                raw_items[idx].clone();
            let widget = Output::build_icon_widget(&name, &icon);
            if prev_selected.contains(&key) {
                widget.add_css_class("selected");
            }
            let (px, py) = metrics.cell_to_pixel(cell);
            first.canvas.put(&widget, px, py);
            entries.push(IconEntry {
                key,
                name,
                file,
                directory,
                builtin,
                desktop_entry,
                symlink,
                widget,
                cell,
            });
        }
        first.items.replace(entries);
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
        desired_cell: Option<GridCell>,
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
                    if let Some(cell) = desired_cell {
                        let mut positions = desktop.positions.borrow_mut();
                        let occupied: HashSet<GridCell> = positions.values().copied().collect();
                        let metrics = desktop
                            .outputs
                            .borrow()
                            .first()
                            .map(|o| o.metrics(desktop.margins.get()));
                        let mut used = occupied;
                        for (_, file) in &created {
                            let target = metrics.map_or(cell, |m| m.nearest_free_cell(cell, &used));
                            used.insert(target);
                            positions.insert(file.uri().to_string(), target);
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
        let desired_cell = self.outputs.borrow().first().map(|out| {
            let (x, y) = out.menu_point.get();
            out.metrics(self.margins.get()).pixel_to_cell(x, y)
        });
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
                let mut buf = Vec::with_capacity(64 * 1024);
                let _ = stream.read_all_async(
                    vec![0u8; 64 * 1024],
                    glib::Priority::DEFAULT,
                    gio::Cancellable::NONE,
                    move |read_res| {
                        let Ok((chunk, count, None)) = read_res else {
                            return;
                        };
                        buf.extend_from_slice(&chunk[..count]);
                        let Ok(text) = String::from_utf8(buf) else {
                            return;
                        };
                        let (is_move, files) = parse_clipboard_uris(&text, gnome_files);
                        if !files.is_empty()
                            && let Some(desktop) = desktop_ref.upgrade()
                        {
                            desktop.handle_paste_or_drop(files, is_move, desired_cell);
                        }
                    },
                );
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
                    error_label.set_text("Укажи допустимое имя без символа «/».");
                    error_label.set_visible(true);
                    return;
                }
                let result: Result<(), String> = if entry.desktop_entry {
                    fs::read_to_string(&old_path)
                        .and_then(|old_content| {
                            let updated = update_desktop_entry_name(&old_content, &name);
                            if updated == old_content {
                                return Ok(());
                            }
                            fs::write(&old_path, updated).map(|_| {
                                desktop.push_undo(UndoAction::RestoreDesktopEntry {
                                    path: old_path.clone(),
                                    old_content,
                                });
                            })
                        })
                        .map_err(|e| e.to_string())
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
                        // fs::rename renames symlinks themselves without touching their target.
                        fs::rename(&old_path, &new_path)
                            .map(|_| {
                                let new_uri = gio::File::for_path(&new_path).uri().to_string();
                                let mut positions = desktop.positions.borrow_mut();
                                let old_cell = positions.remove(&entry.key);
                                if let Some(cell) = old_cell {
                                    positions.insert(new_uri, cell);
                                    save_positions(&positions);
                                }
                                drop(positions);
                                desktop.push_undo(UndoAction::RenamePath {
                                    old_path: old_path.clone(),
                                    new_path,
                                    old_key: entry.key.clone(),
                                    old_cell,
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
                let saved_cell = self.positions.borrow_mut().remove(&entry.key);
                if let Some(path) = orig_path
                    && let Some(item) =
                        find_new_trash_item(&before, &path, entry.key.clone(), saved_cell.or(Some(entry.cell)))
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
        let desired_cell = self.outputs.borrow().first().map(|out| {
            let (x, y) = out.menu_point.get();
            out.metrics(self.margins.get()).pixel_to_cell(x, y)
        });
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
                    error_label.set_text("Укажи допустимое имя без символа «/».");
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
                        if let Some(cell) = desired_cell {
                            let mut positions = desktop.positions.borrow_mut();
                            positions.insert(uri.clone(), cell);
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
        let Ok(text) = fs::read_to_string(&path) else {
            return;
        };
        let _ = fs::remove_file(&path);
        let hints = parse_drop_hints(&text);
        if hints.is_empty() {
            return;
        }
        let metrics = self
            .outputs
            .borrow()
            .first()
            .map(|o| o.metrics(self.margins.get()));
        let mut positions = self.positions.borrow_mut();
        let mut occupied: HashSet<GridCell> = positions.values().copied().collect();
        for (uri, x, y) in hints {
            let cell = match metrics {
                Some(m) => m.nearest_free_cell(m.pixel_to_cell(x, y), &occupied),
                None => GridCell { col: 0, row: 0 },
            };
            occupied.insert(cell);
            positions.insert(uri, cell);
        }
        save_positions(&positions);
        drop(positions);
        self.schedule_icons();
    }

    fn update_icons(self: &Rc<Self>) {
        let enabled = plume::pref(c"desktop.ini", c"show_icons", c"false") == "true";
        self.show_icons.set(enabled);
        let folder = enabled.then(desktop_dir).flatten().map(gio::File::for_path);
        self.files.set_file(folder.as_ref());
        self.schedule_icons();
    }

    fn load_background(self: &Rc<Self>, path: PathBuf) {
        if self.path.borrow().as_deref() == Some(path.as_path()) {
            return;
        }
        self.path.replace(Some(path.clone()));
        let path_str = path.to_string_lossy().into_owned();
        let weak = Rc::downgrade(self);
        plume::load_texture_async(&path_str, move |result| {
            let Some(desktop) = weak.upgrade() else {
                return;
            };
            if desktop.path.borrow().as_deref() != Some(path.as_path()) {
                return;
            }
            match result {
                Ok(texture) => {
                    desktop.background.replace(Some(texture));
                    desktop.paint();
                }
                Err(error) => {
                    eprintln!("Обои: {error}");
                    desktop.load_background(plume::default_wallpaper(plume::is_light_theme()));
                }
            }
        });
    }

    fn update_wallpaper(self: &Rc<Self>) {
        let pref_path = glib::user_config_dir().join("plume/wallpaper");
        let chosen = std::fs::read_to_string(pref_path)
            .ok()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .map(PathBuf::from)
            .filter(|path| Path::is_file(path));
        let path = chosen.unwrap_or_else(|| plume::default_wallpaper(plume::is_light_theme()));
        self.load_background(path);
    }

    fn monitors_changed(self: &Rc<Self>, monitors: &gio::ListModel) {
        self.outputs.borrow_mut().clear();
        let mut created = Vec::with_capacity(monitors.n_items() as usize);
        for index in 0..monitors.n_items() {
            if let Some(monitor) = monitors.item(index).and_downcast::<gdk::Monitor>() {
                created.push(Output::new(self, &monitor, index == 0));
            }
        }
        self.outputs.replace(created);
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
             .desktop-marquee { background: alpha(@plume_accent, 0.22); border: 1px solid alpha(@plume_accent, 0.85); border-radius: 4px; }\n",
        );
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_USER + 5,
        );
    }
}

fn activate(app: &gtk::Application) {
    if !app.windows().is_empty() {
        return;
    }
    std::mem::forget(app.hold());
    plume::install_style(app);
    install_desktop_css();

    let files = gtk::DirectoryList::new(Some("standard::*"), gio::File::NONE);
    let desktop = Rc::new(Desktop {
        app: app.clone(),
        outputs: RefCell::default(),
        files,
        background: RefCell::default(),
        path: RefCell::default(),
        show_icons: Cell::new(false),
        margins: Cell::new(icon_margins(plume::panel_edge(), 100)),
        positions: RefCell::new(load_positions()),
        undo_stack: RefCell::new(Vec::new()),
        clipboard_provider: RefCell::new(None),
        pending: RefCell::new(None),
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
    desktop.consume_drop_hints();
    desktop.update_wallpaper();
    desktop.update_icons();

    // Keep the Desktop controller alive until application shutdown.
    let keep = desktop.clone();
    app.connect_shutdown(move |_| {
        let _ = &keep;
    });
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::new(Some("org.plume.Desktop"), gio::ApplicationFlags::empty());
    app.connect_activate(activate);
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
        map.insert("builtin:home".to_owned(), GridCell { col: 2, row: 1 });
        let text = format_positions(&map);
        assert_eq!(parse_positions(&text), map);
        assert!(valid_entry_name("notes.txt"));
        assert!(!valid_entry_name("../oops"));
        assert!(!valid_entry_name("a/b"));
        assert!(!valid_entry_name(""));
    }

    #[test]
    fn desktop_entry_rename_preserves_target_and_strips_localized_names() {
        let src = "[Desktop Entry]\nType=Link\nName=Docs\nName[ru]=Документы\nIcon=folder\nURL=file:///home/u/Docs\n";
        let meta = parse_desktop_entry_meta(src);
        assert!(meta.is_link);
        assert_eq!(meta.name.as_deref(), Some("Docs"));
        assert_eq!(meta.icon.as_deref(), Some("folder"));
        assert_eq!(meta.url.as_deref(), Some("file:///home/u/Docs"));
        let updated = update_desktop_entry_name(src, "Проекты");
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
            "file:///tmp/app.desktop=512,260\nbad\nfile:///tmp/neg.desktop=-1,10\n",
        );
        assert_eq!(
            hints,
            vec![("file:///tmp/app.desktop".to_owned(), 512.0, 260.0)]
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
}
