//! Safe wrappers around VTE and the shared terminal C modules.

use gtk::{
    ffi, gio,
    glib::{self, translate::*},
    prelude::*,
};
use std::{
    ffi::{CStr, CString, c_char, c_void},
    ptr::{self, NonNull},
};

#[repr(C)]
struct RawPrefs {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn plume_term_prefs_load() -> *mut RawPrefs;
    fn plume_term_prefs_free(prefs: *mut RawPrefs);
    fn plume_term_prefs_padding(prefs: *const RawPrefs) -> i32;
    fn plume_term_prefs_shell(prefs: *const RawPrefs) -> *const c_char;
    fn plume_term_prefs_directory(prefs: *const RawPrefs) -> *const c_char;
    fn plume_term_prefs_inherit_directory(prefs: *const RawPrefs) -> glib::ffi::gboolean;
    fn plume_term_prefs_confirm_close(prefs: *const RawPrefs) -> glib::ffi::gboolean;
    fn plume_term_prefs_apply(
        prefs: *const RawPrefs,
        terminal: *mut ffi::GtkWidget,
        page: *mut ffi::GtkWidget,
    );
    fn plume_term_prefs_show(app: *mut ffi::GtkApplication, parent: *mut ffi::GtkWidget);
    fn plume_term_new(menu: *mut gio::ffi::GMenuModel) -> *mut ffi::GtkWidget;
    fn plume_term_user_shell() -> *mut c_char;
    fn plume_term_font_scale(terminal: *mut ffi::GtkWidget) -> f64;
    fn plume_term_set_font_scale(terminal: *mut ffi::GtkWidget, scale: f64);
    fn plume_term_copy(terminal: *mut ffi::GtkWidget);
    fn plume_term_paste(terminal: *mut ffi::GtkWidget);
    fn plume_term_select_all(terminal: *mut ffi::GtkWidget);
    fn plume_term_feed(terminal: *mut ffi::GtkWidget, text: *const c_char);
    fn plume_term_set_input_enabled(terminal: *mut ffi::GtkWidget, enabled: glib::ffi::gboolean);
    fn plume_term_search_clear(terminal: *mut ffi::GtkWidget);
    fn plume_term_search(
        terminal: *mut ffi::GtkWidget,
        text: *const c_char,
        backwards: glib::ffi::gboolean,
    ) -> glib::ffi::gboolean;
    fn plume_term_is_busy(
        terminal: *mut ffi::GtkWidget,
        pid: i32,
        is_command: glib::ffi::gboolean,
    ) -> glib::ffi::gboolean;
    fn plume_term_connect_exit(
        terminal: *mut ffi::GtkWidget,
        callback: unsafe extern "C" fn(*mut c_void, i32),
        destroy: unsafe extern "C" fn(*mut c_void),
        data: *mut c_void,
    );
    fn plume_term_connect_title(
        terminal: *mut ffi::GtkWidget,
        callback: unsafe extern "C" fn(*mut c_void, *const c_char),
        destroy: unsafe extern "C" fn(*mut c_void),
        data: *mut c_void,
    );
    fn plume_term_spawn(
        terminal: *mut ffi::GtkWidget,
        directory: *const c_char,
        argv: *const *const c_char,
        callback: unsafe extern "C" fn(*mut c_void, i32, *const c_char),
        destroy: unsafe extern "C" fn(*mut c_void),
        data: *mut c_void,
    );
}

pub struct Prefs(NonNull<RawPrefs>);

impl Prefs {
    pub fn load() -> Self {
        // SAFETY: terminal_prefs_load returns a newly allocated TerminalPrefs.
        let raw = unsafe { plume_term_prefs_load() };
        Self(NonNull::new(raw).expect("terminal_prefs_load must return valid prefs"))
    }

    pub fn padding(&self) -> i32 {
        // SAFETY: self.0 is live until Drop.
        unsafe { plume_term_prefs_padding(self.0.as_ptr()) }
    }

    pub fn shell(&self) -> Option<String> {
        // SAFETY: borrowed string owned by self.0.
        unsafe { from_glib_none(plume_term_prefs_shell(self.0.as_ptr())) }
    }

    pub fn directory(&self) -> Option<String> {
        // SAFETY: borrowed string owned by self.0.
        unsafe { from_glib_none(plume_term_prefs_directory(self.0.as_ptr())) }
    }

    pub fn inherit_directory(&self) -> bool {
        // SAFETY: self.0 is live until Drop.
        unsafe { from_glib(plume_term_prefs_inherit_directory(self.0.as_ptr())) }
    }

    pub fn confirm_close(&self) -> bool {
        // SAFETY: self.0 is live until Drop.
        unsafe { from_glib(plume_term_prefs_confirm_close(self.0.as_ptr())) }
    }

    pub fn apply(&self, terminal: &gtk::Widget, page: &gtk::ScrolledWindow) {
        // SAFETY: both widgets are live on GTK's main thread.
        unsafe {
            plume_term_prefs_apply(
                self.0.as_ptr(),
                terminal.to_glib_none().0,
                page.upcast_ref::<gtk::Widget>().to_glib_none().0,
            );
        }
    }
}

impl Drop for Prefs {
    fn drop(&mut self) {
        // SAFETY: self.0 was allocated by terminal_prefs_load.
        unsafe { plume_term_prefs_free(self.0.as_ptr()) };
    }
}

pub fn show_prefs(app: &gtk::Application, parent: Option<&gtk::ApplicationWindow>) {
    assert!(gtk::is_initialized_main_thread());
    let parent_ptr = parent.map_or(ptr::null_mut(), |w| w.upcast_ref::<gtk::Widget>().to_glib_none().0);
    // SAFETY: called on GTK main thread with live app and optional parent window.
    unsafe { plume_term_prefs_show(app.to_glib_none().0, parent_ptr) };
}

pub fn new_widget(menu: &gio::Menu) -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: sink the new VteTerminal widget's floating reference.
    unsafe {
        from_glib_none(plume_term_new(
            menu.upcast_ref::<gio::MenuModel>().to_glib_none().0,
        ))
    }
}

pub fn user_shell() -> Option<String> {
    // SAFETY: vte_get_user_shell returns a newly allocated string or NULL.
    unsafe { from_glib_full(plume_term_user_shell()) }
}

pub fn font_scale(terminal: &gtk::Widget) -> f64 {
    // SAFETY: terminal was created by new_widget.
    unsafe { plume_term_font_scale(terminal.to_glib_none().0) }
}

pub fn set_font_scale(terminal: &gtk::Widget, scale: f64) {
    // SAFETY: terminal was created by new_widget.
    unsafe { plume_term_set_font_scale(terminal.to_glib_none().0, scale) };
}

pub fn copy(terminal: &gtk::Widget) {
    // SAFETY: terminal was created by new_widget.
    unsafe { plume_term_copy(terminal.to_glib_none().0) };
}

pub fn paste(terminal: &gtk::Widget) {
    // SAFETY: terminal was created by new_widget.
    unsafe { plume_term_paste(terminal.to_glib_none().0) };
}

pub fn select_all(terminal: &gtk::Widget) {
    // SAFETY: terminal was created by new_widget.
    unsafe { plume_term_select_all(terminal.to_glib_none().0) };
}

pub fn feed(terminal: &gtk::Widget, text: &str) {
    // SAFETY: terminal was created by new_widget and text is borrowed for the call.
    unsafe { plume_term_feed(terminal.to_glib_none().0, text.to_glib_none().0) };
}

pub fn set_input_enabled(terminal: &gtk::Widget, enabled: bool) {
    // SAFETY: terminal was created by new_widget.
    unsafe { plume_term_set_input_enabled(terminal.to_glib_none().0, enabled.into()) };
}

pub fn search_clear(terminal: &gtk::Widget) {
    // SAFETY: terminal was created by new_widget.
    unsafe { plume_term_search_clear(terminal.to_glib_none().0) };
}

pub fn search(terminal: &gtk::Widget, text: &str, backwards: bool) -> bool {
    // SAFETY: terminal was created by new_widget.
    unsafe { from_glib(plume_term_search(terminal.to_glib_none().0, text.to_glib_none().0, backwards.into())) }
}

pub fn is_busy(terminal: &gtk::Widget, pid: i32, is_command: bool) -> bool {
    // SAFETY: terminal was created by new_widget.
    unsafe { from_glib(plume_term_is_busy(terminal.to_glib_none().0, pid, is_command.into())) }
}

pub fn connect_exit(terminal: &gtk::Widget, callback: impl Fn(i32) + 'static) {
    type Cb = Box<dyn Fn(i32)>;
    unsafe extern "C" fn trampoline(data: *mut c_void, code: i32) {
        // SAFETY: data stays valid until destroy runs.
        unsafe { (&*data.cast::<Cb>())(code) };
    }
    unsafe extern "C" fn destroy(data: *mut c_void) {
        // SAFETY: invoked once by GLib when the signal handler disconnects.
        unsafe { drop(Box::from_raw(data.cast::<Cb>())) };
    }
    let data: Box<Cb> = Box::new(Box::new(callback));
    unsafe { plume_term_connect_exit(terminal.to_glib_none().0, trampoline, destroy, Box::into_raw(data).cast()) };
}

pub fn connect_title(terminal: &gtk::Widget, callback: impl Fn(&str) + 'static) {
    type Cb = Box<dyn Fn(&str)>;
    unsafe extern "C" fn trampoline(data: *mut c_void, title: *const c_char) {
        // SAFETY: title is a borrowed NUL-terminated string for the callback duration.
        let text = if title.is_null() {
            ""
        } else {
            unsafe { CStr::from_ptr(title) }.to_str().unwrap_or("")
        };
        unsafe { (&*data.cast::<Cb>())(text) };
    }
    unsafe extern "C" fn destroy(data: *mut c_void) {
        // SAFETY: invoked once by GLib when the signal handler disconnects.
        unsafe { drop(Box::from_raw(data.cast::<Cb>())) };
    }
    let data: Box<Cb> = Box::new(Box::new(callback));
    unsafe { plume_term_connect_title(terminal.to_glib_none().0, trampoline, destroy, Box::into_raw(data).cast()) };
}

pub fn spawn(
    terminal: &gtk::Widget,
    directory: &CString,
    argv: &[CString],
    callback: impl FnOnce(Result<i32, String>) + 'static,
) {
    type Cb = Box<dyn FnOnce(Result<i32, String>)>;
    unsafe extern "C" fn trampoline(data: *mut c_void, pid: i32, error: *const c_char) {
        let cb = unsafe { Box::from_raw(data.cast::<Cb>()) };
        let result = if error.is_null() {
            Ok(pid)
        } else {
            Err(unsafe { CStr::from_ptr(error) }.to_string_lossy().into_owned())
        };
        cb(result);
    }
    unsafe extern "C" fn destroy(data: *mut c_void) {
        // SAFETY: invoked by terminal.c if the tab unrooted before spawning finished.
        unsafe { drop(Box::from_raw(data.cast::<Cb>())) };
    }
    let mut ptrs: Vec<*const c_char> = argv.iter().map(|s| s.as_ptr()).collect();
    ptrs.push(ptr::null());
    let data: Box<Cb> = Box::new(Box::new(callback));
    // SAFETY: VTE copies directory and argv before returning; terminal.c invokes
    // either trampoline or destroy exactly once.
    unsafe {
        plume_term_spawn(
            terminal.to_glib_none().0,
            directory.as_ptr(),
            ptrs.as_ptr(),
            trampoline,
            destroy,
            Box::into_raw(data).cast(),
        );
    }
}
