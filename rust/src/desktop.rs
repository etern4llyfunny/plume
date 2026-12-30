//! Desktop entries and the pin file shared by the launcher and dock.

use crate::ui;
use gtk::{
    gio,
    glib::{self, translate::*},
    prelude::*,
};
use std::{cell::Cell, ffi::c_char, fs, rc::Rc, time::Duration};

unsafe extern "C" {
    // GDesktopAppInfo is a Unix-specific implementation of GAppInfo. The
    // cross-platform gio bindings don't expose its constructor or keywords.
    fn g_desktop_app_info_new(id: *const c_char) -> *mut gio::ffi::GAppInfo;
    fn g_desktop_app_info_new_from_filename(filename: *const c_char) -> *mut gio::ffi::GAppInfo;
    fn g_desktop_app_info_get_type() -> glib::ffi::GType;
    fn g_desktop_app_info_get_keywords(app: *mut gio::ffi::GAppInfo) -> *const *const c_char;
    fn g_desktop_app_info_get_boolean(
        app: *mut gio::ffi::GAppInfo,
        key: *const c_char,
    ) -> glib::ffi::gboolean;
    fn g_desktop_app_info_get_filename(app: *mut gio::ffi::GAppInfo) -> *const c_char;
}

fn valid_id(id: &str) -> bool {
    id.ends_with(".desktop") && !id.contains(['/', '\n', '\r', '\0'])
}

pub fn desktop_app(id: &str) -> Option<gio::AppInfo> {
    if !valid_id(id) {
        return None;
    }
    // SAFETY: the constructor takes a borrowed string and returns an owned
    // GDesktopAppInfo (implements GAppInfo) or NULL if the entry is missing.
    unsafe { from_glib_full(g_desktop_app_info_new(id.to_glib_none().0)) }
}

pub fn desktop_app_from_path(path: &std::path::Path) -> Option<gio::AppInfo> {
    // SAFETY: borrows the path and returns an owned GDesktopAppInfo or NULL.
    unsafe { from_glib_full(g_desktop_app_info_new_from_filename(path.to_glib_none().0)) }
}

pub fn keywords(app: &gio::AppInfo) -> Vec<glib::GString> {
    // SAFETY: check the concrete GObject type before calling the desktop API.
    // The optional string vector belongs to app, so copy it while borrowed.
    unsafe {
        if !app.type_().is_a(from_glib(g_desktop_app_info_get_type())) {
            return Vec::new();
        }
        let words = g_desktop_app_info_get_keywords(app.to_glib_none().0);
        if words.is_null() {
            return Vec::new();
        }
        FromGlibPtrContainer::from_glib_none(words)
    }
}

pub fn desktop_app_filename(app: &gio::AppInfo) -> Option<std::path::PathBuf> {
    // SAFETY: check concrete GDesktopAppInfo type before reading its borrowed filename.
    unsafe {
        if !app.type_().is_a(from_glib(g_desktop_app_info_get_type())) {
            return None;
        }
        let filename = g_desktop_app_info_get_filename(app.to_glib_none().0);
        if filename.is_null() {
            return None;
        }
        let text: String = from_glib_none(filename);
        Some(std::path::PathBuf::from(text))
    }
}

pub fn app_runs_in_terminal(app: &gio::AppInfo) -> bool {
    // SAFETY: check concrete GDesktopAppInfo type before calling its getter.
    unsafe {
        app.type_().is_a(from_glib(g_desktop_app_info_get_type()))
            && from_glib(g_desktop_app_info_get_boolean(
                app.to_glib_none().0,
                c"Terminal".as_ptr(),
            ))
    }
}

pub fn read_pins() -> Vec<String> {
    let path = glib::user_config_dir().join("plume/pinned");
    let Ok(content) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for line in content.split('\n') {
        let id = line.trim();
        if valid_id(id) && !ids.iter().any(|existing| existing == id) {
            ids.push(id.to_owned());
        }
    }
    ids
}

pub fn toggle_pin(id: &str) -> Result<(), glib::Error> {
    if !valid_id(id) {
        return Err(glib::Error::new(
            gio::IOErrorEnum::InvalidArgument,
            "Неверный идентификатор приложения",
        ));
    }
    let dir = glib::user_config_dir().join("plume");
    ui::ensure_dir_0700(&dir)?;
    let _lock = crate::runtime::open_lock_file(&dir.join(".pinned.lock")).map_err(|e| {
        glib::Error::new(gio::IOErrorEnum::Failed, &e.to_string())
    })?;
    let mut ids = read_pins();
    if let Some(pos) = ids.iter().position(|existing| existing == id) {
        ids.remove(pos);
    } else {
        ids.push(id.to_owned());
    }
    let mut text = String::new();
    for item in &ids {
        text.push_str(item);
        text.push('\n');
    }
    ui::atomic_write_0600(&dir.join("pinned"), text.as_bytes())
}

/// Watch the directory so an atomic rename over the file also updates the UI.
/// The caller should capture the owner weakly in the callback.
pub fn watch(owner: &impl IsA<glib::Object>, name: &'static str, callback: impl Fn() + 'static) {
    let dir = gio::File::for_path(glib::user_config_dir().join("plume"));
    let file = dir.child(name);
    let monitor =
        match dir.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) {
            Ok(monitor) => monitor,
            Err(error) => {
                eprintln!("Plume: {name}: {error}");
                return;
            }
        };
    let pending = Rc::new(Cell::new(None::<glib::SourceId>));
    let timer = pending.clone();
    let callback = Rc::new(callback);
    monitor.connect_changed(move |_, source, dest, _| {
        if !source.equal(&file) && !dest.is_some_and(|dest| dest.equal(&file)) {
            return;
        }
        if let Some(id) = pending.take() {
            id.remove();
        }
        let timer = pending.clone();
        let notify = callback.clone();
        pending.set(Some(glib::timeout_add_local_once(
            Duration::from_millis(60),
            move || {
                timer.take();
                notify();
            },
        )));
    });
    owner.add_weak_ref_notify_local(move || {
        monitor.cancel();
        if let Some(id) = timer.take() {
            id.remove();
        }
    });
}
