//! Clipboard history storage (pure Rust replacement for `plume-history.c`).

use crate::ui;
use gtk::glib;
use rustix::fs::OFlags;
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

const MAX_CLIPS: usize = 30;
const MAX_TEXT: usize = 64 * 1024;
const MAX_IMAGE: usize = 16 * 1024 * 1024;
const MAX_HISTORY: u64 = (MAX_CLIPS * (MAX_TEXT * 2 + 256)) as u64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClipItem {
    pub is_image: bool,
    pub data: String,
    pub pinned: bool,
}

impl ClipItem {
    fn same_content(&self, other: &Self) -> bool {
        self.is_image == other.is_image && self.data == other.data
    }
}

fn cache_dir() -> Option<PathBuf> {
    if env::var_os("PLUME_NESTED").as_deref() == Some("1".as_ref()) {
        let runtime = env::var_os("PLUME_RUNTIME")?;
        if runtime.is_empty() {
            return None;
        }
        return Some(PathBuf::from(runtime).join("clipboard"));
    }
    Some(glib::user_cache_dir().join("plume"))
}

pub fn enabled() -> bool {
    ui::pref_str("privacy.ini", "clipboard_history", "true") == "true"
}

fn is_valid_clip_filename(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("clip-") else {
        return false;
    };
    let Some(stem) = rest.strip_suffix(".png") else {
        return false;
    };
    (stem.len() == 64 && stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        || (stem.len() == 16 && stem.bytes().all(|b| b.is_ascii_digit()))
}

fn managed_image(dir: &Path, path_str: &str) -> bool {
    let path = Path::new(path_str);
    let Some(parent) = path.parent() else {
        return false;
    };
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if parent != dir || !is_valid_clip_filename(name) {
        return false;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    let uid = rustix::process::getuid().as_raw();
    meta.file_type().is_file()
        && meta.uid() == uid
        && meta.len() > 0
        && meta.len() <= MAX_IMAGE as u64
}

fn lock_cache(dir: &Path) -> Option<File> {
    ui::ensure_dir_0700(dir).ok()?;
    let lock_path = dir.join(".clipboard.lock");
    crate::runtime::open_lock_file(&lock_path).ok()
}

fn try_read_dir(dir: &Path) -> Option<Vec<ClipItem>> {
    let mut items = Vec::new();
    let path = dir.join("clipboard.ini");
    let file_handle = match OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::CLOEXEC).bits() as i32)
        .open(&path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Some(items),
        Err(_) => return None,
    };
    let meta = file_handle.metadata().ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_HISTORY {
        return None;
    }
    let mut raw = Vec::new();
    let mut chunk = [0u8; 16384];
    let mut reader = file_handle;
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if (raw.len() + n) as u64 > MAX_HISTORY {
                    return None;
                }
                raw.extend_from_slice(&chunk[..n]);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    let file = glib::KeyFile::new();
    if file
        .load_from_bytes(&glib::Bytes::from_owned(raw), glib::KeyFileFlags::NONE)
        .is_err()
    {
        return None;
    }
    let count = file
        .integer("History", "count")
        .unwrap_or(0)
        .clamp(0, MAX_CLIPS as i32) as usize;
    for i in 0..count {
        let group = format!("Item{i}");
        let is_image = file.boolean(&group, "image").unwrap_or(false);
        let pinned = file.boolean(&group, "pinned").unwrap_or(false);
        let Ok(value) = file.string(&group, "data") else {
            continue;
        };
        let value = value.to_string();
        if value.is_empty() {
            continue;
        }
        if is_image {
            if !managed_image(dir, &value) {
                continue;
            }
        } else if value.len() > MAX_TEXT {
            continue;
        }
        items.push(ClipItem {
            is_image,
            data: value,
            pinned,
        });
    }
    items.sort_by_key(|it| !it.pinned);
    Some(items)
}

pub fn read() -> Vec<ClipItem> {
    cache_dir().and_then(|dir| try_read_dir(&dir)).unwrap_or_default()
}

fn save(dir: &Path, items: &[ClipItem]) -> bool {
    let file = glib::KeyFile::new();
    file.set_integer("History", "count", items.len() as i32);
    for (i, item) in items.iter().enumerate() {
        let group = format!("Item{i}");
        file.set_boolean(&group, "image", item.is_image);
        file.set_string(&group, "data", &item.data);
        if item.pinned {
            file.set_boolean(&group, "pinned", true);
        }
    }
    let text = file.to_data();
    let path = dir.join("clipboard.ini");
    if ui::atomic_write_0600(&path, text.as_bytes()).is_err() {
        return false;
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).is_ok()
}

fn remove_image(dir: &Path, item: &ClipItem) {
    if item.is_image && managed_image(dir, &item.data) {
        let _ = fs::remove_file(&item.data);
    }
}

pub fn toggle_pin(target: &ClipItem) -> bool {
    let Some(dir) = cache_dir() else {
        return false;
    };
    let Some(_lock) = lock_cache(&dir) else {
        return false;
    };
    let Some(mut items) = try_read_dir(&dir) else {
        return false;
    };
    let mut changed = false;
    for entry in &mut items {
        if entry.same_content(target) {
            entry.pinned = !entry.pinned;
            changed = true;
            break;
        }
    }
    if !changed {
        return false;
    }
    items.sort_by_key(|it| !it.pinned);
    save(&dir, &items)
}

pub fn remove(item: Option<&ClipItem>) -> bool {
    let Some(dir) = cache_dir() else {
        return false;
    };
    let Some(_lock) = lock_cache(&dir) else {
        return false;
    };
    let Some(mut items) = try_read_dir(&dir) else {
        return false;
    };
    let mut removed = Vec::new();
    let mut kept = Vec::with_capacity(items.len());
    for entry in items.drain(..) {
        let should_remove = match item {
            Some(target) => entry.same_content(target),
            None => !entry.pinned,
        };
        if should_remove {
            removed.push(entry);
        } else {
            kept.push(entry);
        }
    }
    if !save(&dir, &kept) {
        return false;
    }
    for entry in &removed {
        remove_image(&dir, entry);
    }
    true
}

fn valid_png(data: &[u8]) -> bool {
    if data.len() < 45
        || &data[0..8] != b"\x89PNG\r\n\x1a\n"
        || &data[12..16] != b"IHDR"
        || &data[data.len() - 8..data.len() - 4] != b"IEND"
    {
        return false;
    }
    let w = u32::from_be_bytes([data[16], data[17], data[18], data[19]]) as u64;
    let h = u32::from_be_bytes([data[20], data[21], data[22], data[23]]) as u64;
    let pixels = w.saturating_mul(h);
    pixels > 0 && pixels <= 48_000_000
}

fn read_limited(mut reader: impl Read, limit: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut chunk = [0u8; 16384];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if out.len() + n > limit {
                    return None;
                }
                out.extend_from_slice(&chunk[..n]);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

pub fn bytes(item: &ClipItem) -> Option<glib::Bytes> {
    if !item.is_image {
        return Some(glib::Bytes::from(item.data.as_bytes()));
    }
    let dir = cache_dir()?;
    if !managed_image(&dir, &item.data) {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::CLOEXEC).bits() as i32)
        .open(&item.data)
        .ok()?;
    let data = read_limited(file, MAX_IMAGE)?;
    if !valid_png(&data) {
        return None;
    }
    Some(glib::Bytes::from_owned(data))
}

pub fn store(image: bool) -> bool {
    if let Some(state) = env::var_os("CLIPBOARD_STATE")
        && state != "data"
    {
        return true;
    }
    if !enabled() {
        return true;
    }
    let limit = if image { MAX_IMAGE } else { MAX_TEXT };
    let Some(data) = read_limited(io::stdin(), limit) else {
        return true;
    };
    if image {
        if !valid_png(&data) {
            return true;
        }
    } else if data.contains(&0) || std::str::from_utf8(&data).is_err() {
        return true;
    }

    let Some(dir) = cache_dir() else {
        return false;
    };
    let Some(_lock) = lock_cache(&dir) else {
        return false;
    };
    if !enabled() {
        return true;
    }
    let Some(mut items) = try_read_dir(&dir) else {
        return false;
    };
    let value = if image {
        let Some(mut sum) = glib::Checksum::new(glib::ChecksumType::Sha256) else {
            return false;
        };
        sum.update(&data);
        let Some(hash) = sum.string() else {
            return false;
        };
        format!("{}/clip-{hash}.png", dir.display())
    } else {
        // SAFETY: validated as UTF-8 above.
        String::from_utf8(data.clone()).unwrap()
    };

    let mut incoming = ClipItem {
        is_image: image,
        data: value,
        pinned: false,
    };
    if let Some(pos) = items.iter().position(|entry| entry.same_content(&incoming)) {
        incoming.pinned = items[pos].pinned;
        if pos == 0 {
            return true;
        }
        items.remove(pos);
    }

    let created = image && !managed_image(&dir, &incoming.data);
    if created && ui::atomic_write_0600(Path::new(&incoming.data), &data).is_err() {
        return false;
    }
    let created_item = created.then(|| incoming.clone());

    let insert_pos = if incoming.pinned {
        0
    } else {
        items.iter().position(|it| !it.pinned).unwrap_or(items.len())
    };
    items.insert(insert_pos, incoming);
    let evicted = if items.len() > MAX_CLIPS {
        let victim = items
            .iter()
            .rposition(|it| !it.pinned)
            .unwrap_or(items.len() - 1);
        Some(items.remove(victim))
    } else {
        None
    };

    let saved = save(&dir, &items);
    if !saved
        && let Some(ref item) = created_item
    {
        remove_image(&dir, item);
    }
    if let Some(evicted) = evicted
        && saved
    {
        remove_image(&dir, &evicted);
    }
    saved
}
