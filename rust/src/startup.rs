//! XDG autostart management (pure Rust replacement for `plume-startup.c`).

use crate::{StartupEntry, StartupItem, desktop, ui};
use gtk::{
    gio,
    glib::{self, translate::*},
    prelude::*,
};
use std::{
    collections::{HashMap, HashSet},
    ffi::c_char,
    fs,
    path::Path,
    ptr,
};

const GROUP: &str = "Desktop Entry";
const ENABLED: &str = "X-GNOME-Autostart-enabled";
const MASK: &str = "[Desktop Entry]\nType=Application\nHidden=true\n";

unsafe extern "C" {
    fn g_desktop_app_info_new_from_keyfile(
        key_file: *mut glib::ffi::GKeyFile,
    ) -> *mut gio::ffi::GAppInfo;
    fn g_desktop_app_info_get_is_hidden(app: *mut gio::ffi::GAppInfo) -> glib::ffi::gboolean;
    fn g_desktop_app_info_has_key(
        app: *mut gio::ffi::GAppInfo,
        key: *const c_char,
    ) -> glib::ffi::gboolean;
    fn g_desktop_app_info_get_boolean(
        app: *mut gio::ffi::GAppInfo,
        key: *const c_char,
    ) -> glib::ffi::gboolean;
    fn g_desktop_app_info_get_show_in(
        app: *mut gio::ffi::GAppInfo,
        desktop_env: *const c_char,
    ) -> glib::ffi::gboolean;
}

struct Entry {
    filename: String,
    app: gio::AppInfo,
    system: bool,
    enabled: bool,
}

fn is_enabled(app: &gio::AppInfo) -> bool {
    let ptr = app.to_glib_none().0;
    unsafe {
        if g_desktop_app_info_get_is_hidden(ptr) != 0 {
            return false;
        }
        g_desktop_app_info_has_key(ptr, c"X-GNOME-Autostart-enabled".as_ptr()) == 0
            || g_desktop_app_info_get_boolean(ptr, c"X-GNOME-Autostart-enabled".as_ptr()) != 0
    }
}

fn collect(
    entries: &mut HashMap<String, Entry>,
    seen: &mut Option<HashSet<String>>,
    base: &Path,
    system: bool,
) {
    let dir = base.join("autostart");
    let Ok(read_dir) = fs::read_dir(&dir) else {
        return;
    };
    for item in read_dir.flatten() {
        let name_os = item.file_name();
        let Some(filename) = name_os.to_str() else {
            continue;
        };
        if !filename.ends_with(".desktop") {
            continue;
        }
        let path = item.path();
        if !path.is_file() {
            continue;
        }
        if system
            && let Some(seen_set) = seen.as_mut()
            && !seen_set.insert(filename.to_owned())
        {
            continue;
        }

        if !system && let Some(existing) = entries.get_mut(filename) {
            if let Ok(contents) = fs::read_to_string(&path)
                && contents == MASK
            {
                existing.enabled = false;
                continue;
            }
            entries.remove(filename);
        }

        let Some(app) = desktop::desktop_app_from_path(&path) else {
            continue;
        };
        let show_in = unsafe { g_desktop_app_info_get_show_in(app.to_glib_none().0, ptr::null()) };
        if show_in == 0 {
            continue;
        }
        let enabled = is_enabled(&app);
        if system && !enabled {
            continue;
        }
        let exec = app.executable();
        if exec
            .as_deref()
            .and_then(Path::to_str)
            .is_some_and(|s| s.ends_with("polkit-gnome-authentication-agent-1"))
        {
            continue;
        }
        entries.insert(
            filename.to_owned(),
            Entry {
                filename: filename.to_owned(),
                app,
                system,
                enabled,
            },
        );
    }
}

fn load_all() -> Vec<Entry> {
    let mut entries = HashMap::new();
    let mut seen = Some(HashSet::new());
    for base in glib::system_config_dirs() {
        collect(&mut entries, &mut seen, &base, true);
    }
    let mut no_seen = None;
    collect(&mut entries, &mut no_seen, &glib::user_config_dir(), false);

    let mut list: Vec<Entry> = entries.into_values().collect();
    list.sort_by(|a, b| {
        let la = a.app.display_name();
        let lb = b.app.display_name();
        let cmp = unsafe {
            glib::ffi::g_utf8_collate(la.as_str().to_glib_none().0, lb.as_str().to_glib_none().0)
        };
        cmp.cmp(&0)
    });
    list
}

pub fn entries() -> Vec<StartupEntry> {
    load_all()
        .into_iter()
        .map(|entry| {
            let path = desktop::desktop_app_filename(&entry.app);
            StartupEntry {
                app: entry.app,
                path,
                enabled: entry.enabled,
            }
        })
        .collect()
}

pub fn items() -> Vec<StartupItem> {
    load_all()
        .into_iter()
        .map(|entry| StartupItem {
            filename: entry.filename,
            app: entry.app,
            system: entry.system,
            enabled: entry.enabled,
        })
        .collect()
}

fn user_file(filename: &str) -> Result<gio::File, glib::Error> {
    if !filename.ends_with(".desktop") || filename.contains(['/', '\0', '\n', '\r']) {
        return Err(glib::Error::new(
            gio::IOErrorEnum::InvalidFilename,
            "Некорректное имя файла",
        ));
    }
    let dir = glib::user_config_dir().join("autostart");
    ui::ensure_dir_0700(&dir)?;
    Ok(gio::File::for_path(dir.join(filename)))
}

fn create_new(file: &gio::File, body: &str) -> Result<(), glib::Error> {
    let stream = file.create(gio::FileCreateFlags::PRIVATE, gio::Cancellable::NONE)?;
    if let Err(err) = stream
        .write_all(body.as_bytes(), gio::Cancellable::NONE)
        .and_then(|(_, write_err)| write_err.map_or(Ok(()), Err))
        .and_then(|_| stream.close(gio::Cancellable::NONE))
    {
        let _ = file.delete(gio::Cancellable::NONE);
        return Err(err);
    }
    Ok(())
}

pub fn create(
    filename: &str,
    name: &str,
    command: &str,
    terminal: bool,
) -> Result<(), glib::Error> {
    let file = user_file(filename)?;
    let key = glib::KeyFile::new();
    key.set_string(GROUP, "Type", "Application");
    key.set_string(GROUP, "Name", name);
    key.set_string(GROUP, "Exec", command);
    key.set_string(GROUP, "OnlyShowIn", "Plume;");
    key.set_boolean(GROUP, "Terminal", terminal);
    let info: Option<gio::AppInfo> =
        unsafe { from_glib_full(g_desktop_app_info_new_from_keyfile(key.to_glib_none().0)) };
    if info.is_none() {
        return Err(glib::Error::new(
            gio::IOErrorEnum::InvalidArgument,
            "Проверьте команду и путь к приложению.",
        ));
    }
    let body = key.to_data();
    create_new(&file, body.as_str())
}

pub fn toggle(filename: &str, system: bool, enable: bool) -> Result<(), glib::Error> {
    let file = user_file(filename)?;
    if system && !enable {
        return create_new(&file, MASK);
    }
    let (contents, etag) = file.load_contents(gio::Cancellable::NONE)?;
    if system {
        if contents.as_slice() == MASK.as_bytes() {
            return file.delete(gio::Cancellable::NONE);
        }
        return Err(glib::Error::new(
            gio::IOErrorEnum::WrongEtag,
            "Настройки автозапуска уже изменились.",
        ));
    }
    let key = glib::KeyFile::new();
    key.load_from_bytes(
        &glib::Bytes::from(&contents),
        glib::KeyFileFlags::KEEP_COMMENTS | glib::KeyFileFlags::KEEP_TRANSLATIONS,
    )?;
    key.set_boolean(GROUP, "Hidden", !enable);
    if key.has_key(GROUP, ENABLED).unwrap_or(false) {
        key.set_boolean(GROUP, ENABLED, enable);
    }
    let body = key.to_data();
    file.replace_contents(
        body.as_bytes(),
        etag.as_deref(),
        false,
        gio::FileCreateFlags::PRIVATE | gio::FileCreateFlags::REPLACE_DESTINATION,
        gio::Cancellable::NONE,
    )?;
    Ok(())
}
