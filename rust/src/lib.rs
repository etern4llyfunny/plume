//! Typed access to the same UI helpers used by the C applications.

mod desktop;
pub mod history;
pub mod sound;
pub mod terminal;
pub use desktop::{
    app_runs_in_terminal, desktop_app, desktop_app_filename, desktop_app_from_path, keywords,
    read_pins, toggle_pin, watch,
};

use gtk::{
    ffi, gdk, gio,
    glib::{self, translate::*},
    prelude::*,
};
use std::{
    cell::LazyCell,
    ffi::{CStr, OsStr, c_char, c_void},
    path::PathBuf,
    ptr,
};

pub enum PanelEdge {
    Top,
    Bottom,
    Left,
    Right,
}

unsafe extern "C" {
    fn plume_style_install(app: *mut ffi::GtkApplication);
    fn plume_stylesheet(name: *const c_char);
    fn plume_app_window(app: *mut ffi::GtkApplication) -> *mut ffi::GtkWidget;
    fn plume_dialog_window(
        parent: *mut ffi::GtkWidget,
        title: *const c_char,
        width: i32,
        height: i32,
    ) -> *mut ffi::GtkWidget;
    fn plume_header_bar() -> *mut ffi::GtkWidget;
    fn plume_center_popup(
        window: *mut ffi::GtkWidget,
        card: *mut ffi::GtkWidget,
        name: *const c_char,
    );
    fn plume_clock_popup(
        window: *mut ffi::GtkWidget,
        card: *mut ffi::GtkWidget,
        name: *const c_char,
    );
    fn plume_status_popup(
        window: *mut ffi::GtkWidget,
        card: *mut ffi::GtkWidget,
        name: *const c_char,
    );
    fn plume_apps_popup(
        window: *mut ffi::GtkWidget,
        card: *mut ffi::GtkWidget,
        name: *const c_char,
    );
    fn plume_notification_list() -> *mut ffi::GtkWidget;
    fn plume_quiet_switch(status: *mut ffi::GtkWidget) -> *mut ffi::GtkWidget;
    fn plume_icon_button(icon: *const c_char, label: *const c_char) -> *mut ffi::GtkWidget;
    fn plume_action(
        icon: *const c_char,
        title: *const c_char,
        hint: *const c_char,
    ) -> *mut ffi::GtkWidget;
    fn plume_pref(
        file: *const c_char,
        key: *const c_char,
        fallback: *const c_char,
    ) -> *mut c_char;
    fn plume_set_pref(
        file: *const c_char,
        key: *const c_char,
        value: *const c_char,
        error: *mut *mut glib::ffi::GError,
    ) -> glib::ffi::gboolean;
    fn plume_panel_edge() -> i32;
    fn plume_default_wallpaper(light: glib::ffi::gboolean) -> *mut c_char;
    fn plume_set_wallpaper(
        path: *const c_char,
        error: *mut *mut glib::ffi::GError,
    ) -> glib::ffi::gboolean;
    fn plume_start(program: *const c_char, arg: *const c_char) -> glib::ffi::gboolean;
    fn plume_mixer_new(view: i32) -> *mut ffi::GtkWidget;
    fn plume_brightness_new(compact: glib::ffi::gboolean) -> *mut ffi::GtkWidget;
    fn plume_brightness_percent(output: *const c_char) -> i32;
    fn plume_network_new(
        wireless: glib::ffi::gboolean,
        compact: glib::ffi::gboolean,
    ) -> *mut ffi::GtkWidget;
    fn plume_bluetooth_new(compact: glib::ffi::gboolean) -> *mut ffi::GtkWidget;
    fn plume_desktop_layer_init(window: *mut ffi::GtkWidget, monitor: *mut gdk::ffi::GdkMonitor);
    fn plume_osd_layer_init(window: *mut ffi::GtkWidget);
    fn plume_cmdline_printerr(
        cmdline: *mut gio::ffi::GApplicationCommandLine,
        message: *const c_char,
    );
    fn plume_file_transfer_bridge(
        source: *mut gio::ffi::GFile,
        destination: *mut gio::ffi::GFile,
        is_move: glib::ffi::gboolean,
        cancel: *mut gio::ffi::GCancellable,
        callback: Option<unsafe extern "C" fn(*mut c_void, i64, i64)>,
        data: *mut c_void,
        error: *mut *mut glib::ffi::GError,
    ) -> glib::ffi::gboolean;
    fn plume_thumbnail_texture(path: *const c_char, size: i32) -> *mut gdk::ffi::GdkTexture;
    fn plume_load_texture_async(
        path: *const c_char,
        source: *mut glib::gobject_ffi::GObject,
        callback: gio::ffi::GAsyncReadyCallback,
        user_data: *mut c_void,
    );
    fn plume_load_texture_finish(
        result: *mut gio::ffi::GAsyncResult,
        error: *mut *mut glib::ffi::GError,
    ) -> *mut gdk::ffi::GdkTexture;
    fn plume_startup_for_each(
        visitor: unsafe extern "C" fn(
            *mut c_void,
            *mut gio::ffi::GAppInfo,
            *const c_char,
            glib::ffi::gboolean,
        ),
        data: *mut c_void,
    );
    fn plume_startup_list_for_each(
        visitor: unsafe extern "C" fn(
            *mut c_void,
            *const c_char,
            *mut gio::ffi::GAppInfo,
            glib::ffi::gboolean,
            glib::ffi::gboolean,
        ),
        data: *mut c_void,
    );
    fn plume_startup_create(
        filename: *const c_char,
        name: *const c_char,
        command: *const c_char,
        terminal: glib::ffi::gboolean,
        error: *mut *mut glib::ffi::GError,
    ) -> glib::ffi::gboolean;
    fn plume_startup_toggle(
        filename: *const c_char,
        system: glib::ffi::gboolean,
        enable: glib::ffi::gboolean,
        error: *mut *mut glib::ffi::GError,
    ) -> glib::ffi::gboolean;
    fn plume_display_page() -> *mut ffi::GtkWidget;
    fn plume_display_refresh(page: *mut ffi::GtkWidget);
    fn plume_ui_fonts() -> *mut *mut c_char;
    fn plume_ui_font() -> *mut c_char;
    fn plume_root() -> *mut c_char;
    fn plume_valid_color(hex: *const c_char) -> glib::ffi::gboolean;
    fn plume_spawn_group(
        argv: *const *const c_char,
        error: *mut *mut glib::ffi::GError,
    ) -> *mut gio::ffi::GSubprocess;
    fn plume_kill_group(process: *mut gio::ffi::GSubprocess);
    fn plume_list_box_tab_item(list: *mut ffi::GtkWidget);
}

pub fn app_window(app: &gtk::Application) -> gtk::ApplicationWindow {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: the application owns the new window; take a separate GTK reference.
    let widget: gtk::Widget = unsafe { from_glib_none(plume_app_window(app.to_glib_none().0)) };
    widget
        .downcast()
        .expect("plume_app_window must return a GtkApplicationWindow")
}

pub fn dialog_window(
    parent: &impl IsA<gtk::Widget>,
    title: &str,
    width: i32,
    height: i32,
) -> gtk::Window {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: plume_dialog_window returns a newly created GtkWindow (floating or owned).
    let widget: gtk::Widget = unsafe {
        from_glib_none(plume_dialog_window(
            parent.as_ref().to_glib_none().0,
            title.to_glib_none().0,
            width,
            height,
        ))
    };
    widget
        .downcast()
        .expect("plume_dialog_window must return a GtkWindow")
}

pub fn transfer_file<F: FnMut(i64, i64)>(
    source: &gio::File,
    destination: &gio::File,
    is_move: bool,
    cancel: &gio::Cancellable,
    mut progress: F,
) -> Result<(), glib::Error> {
    unsafe extern "C" fn trampoline<F: FnMut(i64, i64)>(data: *mut c_void, bytes: i64, total: i64) {
        // SAFETY: synchronous call while `progress` is mutably borrowed on this thread.
        unsafe { (&mut *data.cast::<F>())(bytes, total) };
    }
    let mut error = ptr::null_mut();
    let ok: bool = unsafe {
        from_glib(plume_file_transfer_bridge(
            source.to_glib_none().0,
            destination.to_glib_none().0,
            is_move.into(),
            cancel.to_glib_none().0,
            Some(trampoline::<F>),
            (&mut progress as *mut F).cast(),
            &mut error,
        ))
    };
    if ok {
        Ok(())
    } else {
        Err(unsafe { from_glib_full(error) })
    }
}

pub fn header_bar() -> gtk::HeaderBar {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: as with gtk_header_bar_new, sink the new widget's floating reference.
    let widget: gtk::Widget = unsafe { from_glib_none(plume_header_bar()) };
    widget
        .downcast()
        .expect("plume_header_bar must return a GtkHeaderBar")
}

pub fn label(text: &str, style: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    if !style.is_empty() {
        label.add_css_class(style);
    }
    label
}

pub enum PopupAnchor {
    Center,
    Clock,
    Status,
    Apps,
}

/// With --daemon, own the activation name immediately but defer connecting to
/// the display until the first request. Normal invocations also work standalone.
pub fn run_popup(
    id: &'static str,
    program: &'static str,
    activate: impl Fn(&gtk::Application, bool) + 'static,
) -> glib::ExitCode {
    if std::env::args_os().nth(1).as_deref() == Some(OsStr::new("--daemon")) {
        let service = gio::Application::new(Some(id), gio::ApplicationFlags::IS_SERVICE);
        let _hold = service.hold();
        let ui = LazyCell::new(|| {
            gtk::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE)
        });
        service.connect_activate(move |_| {
            if !ui.is_registered()
                && let Err(error) = ui.register(gio::Cancellable::NONE)
            {
                eprintln!("{program}: {error}");
                return;
            }
            activate(&ui, true);
        });
        service.run_with_args(&[program])
    } else {
        let app = gtk::Application::new(Some(id), gio::ApplicationFlags::empty());
        app.connect_activate(move |app| activate(app, false));
        app.run_with_args(&[program])
    }
}

pub fn install_style(app: &gtk::Application) {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: called from GTK's main thread with a live application and display.
    unsafe { plume_style_install(app.to_glib_none().0) };
}

pub fn stylesheet(name: &CStr) {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: borrows the stylesheet basename on GTK's main thread.
    unsafe { plume_stylesheet(name.as_ptr()) };
}

pub fn popup(
    app: &gtk::Application,
    card: &gtk::Box,
    name: &'static CStr,
    anchor: PopupAnchor,
) -> gtk::ApplicationWindow {
    install_style(app);
    let window = gtk::ApplicationWindow::new(app);
    let setup = match anchor {
        PopupAnchor::Center => plume_center_popup,
        PopupAnchor::Clock => plume_clock_popup,
        PopupAnchor::Status => plume_status_popup,
        PopupAnchor::Apps => plume_apps_popup,
    };
    // SAFETY: the window and card are live GTK widgets. GTK takes its own
    // reference to the card, and the namespace outlives the window.
    unsafe {
        setup(
            window.upcast_ref::<gtk::Widget>().to_glib_none().0,
            card.upcast_ref::<gtk::Widget>().to_glib_none().0,
            name.as_ptr(),
        );
    }
    window
}

pub fn notification_list() -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: sink the new widget's floating reference. Its C implementation
    // owns the notification state and releases the D-Bus subscription.
    unsafe { from_glib_none(plume_notification_list()) }
}

pub fn quiet_switch(status: &gtk::Label) -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: C stores a borrowed GtkLabel pointer under "status". Keep a
    // strong reference under a separate private key for the switch's lifetime.
    unsafe {
        let toggle: gtk::Widget = from_glib_none(plume_quiet_switch(
            status.upcast_ref::<gtk::Widget>().to_glib_none().0,
        ));
        toggle.set_data("plume-rust-quiet-status", status.clone());
        toggle
    }
}

pub fn icon_button(icon: &CStr, label: &CStr) -> gtk::Button {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: plume_icon_button copies both strings; sink the floating reference.
    let widget: gtk::Widget = unsafe { from_glib_none(plume_icon_button(icon.as_ptr(), label.as_ptr())) };
    widget
        .downcast()
        .expect("plume_icon_button must return a GtkButton")
}

pub fn action(icon: &CStr, title: &CStr) -> gtk::Button {
    action_with_hint(icon, title, None)
}

pub fn action_with_hint(icon: &CStr, title: &CStr, hint: Option<&CStr>) -> gtk::Button {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: plume_action copies the strings. As in gtk-rs constructors,
    // from_glib_none sinks the returned widget's floating reference.
    let widget: gtk::Widget = unsafe {
        from_glib_none(plume_action(
            icon.as_ptr(),
            title.as_ptr(),
            hint.map_or(ptr::null(), CStr::as_ptr),
        ))
    };
    widget
        .downcast()
        .expect("plume_action must return a GtkButton")
}

pub fn pref(file: &CStr, key: &CStr, fallback: &CStr) -> String {
    // SAFETY: plume_pref returns a newly allocated UTF-8 string.
    unsafe { from_glib_full(plume_pref(file.as_ptr(), key.as_ptr(), fallback.as_ptr())) }
}

pub fn is_light_theme() -> bool {
    pref(c"theme.ini", c"mode", c"dark") == "light"
}

pub fn panel_edge() -> PanelEdge {
    // SAFETY: plume_panel_edge matches the PlumeEdge enum in plume-ui.h.
    match unsafe { plume_panel_edge() } {
        1 => PanelEdge::Bottom,
        2 => PanelEdge::Left,
        3 => PanelEdge::Right,
        _ => PanelEdge::Top,
    }
}

pub fn default_wallpaper(light: bool) -> PathBuf {
    // SAFETY: returns a newly allocated path string.
    let path: String = unsafe { from_glib_full(plume_default_wallpaper(light.into())) };
    PathBuf::from(path)
}

pub fn set_wallpaper(path: &str) -> Result<(), glib::Error> {
    let mut error = ptr::null_mut();
    // SAFETY: borrows path and sets an owned GError on failure.
    unsafe {
        if from_glib(plume_set_wallpaper(path.to_glib_none().0, &mut error)) {
            Ok(())
        } else {
            Err(from_glib_full(error))
        }
    }
}

pub fn start(program: &CStr, arg: Option<&CStr>) -> bool {
    // SAFETY: borrows the NUL-terminated command strings for spawning.
    unsafe {
        from_glib(plume_start(
            program.as_ptr(),
            arg.map_or(ptr::null(), CStr::as_ptr),
        ))
    }
}

/// Run a short local status command with a 5-second timeout and deliver its
/// trimmed stdout if `owner` is still rooted in a window.
pub fn query(
    owner: &impl IsA<gtk::Widget>,
    argv: &[&str],
    complete: impl FnOnce(Option<String>) + 'static,
) {
    let Some(&program) = argv.first() else {
        complete(None);
        return;
    };
    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    );
    if !program.starts_with("plume-") {
        launcher.setenv("LC_ALL", "C", true);
    }
    let os_args: Vec<&OsStr> = argv.iter().map(OsStr::new).collect();
    let Ok(process) = launcher.spawn(&os_args) else {
        complete(None);
        return;
    };
    let weak = owner.downgrade();
    let timed = process.clone();
    let timeout = std::rc::Rc::new(std::cell::Cell::new(Some(
        glib::timeout_add_seconds_local_once(5, move || {
            timed.force_exit();
        }),
    )));
    let timer = timeout.clone();
    let done_proc = process.clone();
    process.communicate_utf8_async(None, gio::Cancellable::NONE, move |result| {
        if let Some(id) = timer.take() {
            id.remove();
        }
        let output = result
            .ok()
            .filter(|_| done_proc.is_successful())
            .and_then(|(stdout, _)| stdout)
            .map(|text| text.trim().to_owned());
        if weak.upgrade().is_some_and(|w| w.root().is_some()) {
            complete(output);
        }
    });
}

pub enum MixerView {
    Settings = 0,
    Popup = 1,
    Level = 2,
}

pub fn set_pref(file: &CStr, key: &CStr, value: &CStr) -> Result<(), glib::Error> {
    let mut error = ptr::null_mut();
    // SAFETY: borrows the NUL-terminated strings and returns an owned GError on failure.
    unsafe {
        if from_glib(plume_set_pref(
            file.as_ptr(),
            key.as_ptr(),
            value.as_ptr(),
            &mut error,
        )) {
            Ok(())
        } else {
            Err(from_glib_full(error))
        }
    }
}

pub fn mixer(view: MixerView) -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: sink the new widget's floating reference; C owns the mixer lifetime.
    unsafe { from_glib_none(plume_mixer_new(view as i32)) }
}

pub fn brightness(compact: bool) -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: sink the new widget's floating reference.
    unsafe { from_glib_none(plume_brightness_new(compact.into())) }
}

pub fn brightness_percent(output: &str) -> Option<i32> {
    // SAFETY: plume_brightness_percent borrows output and returns -1 on invalid input.
    let value = unsafe { plume_brightness_percent(output.to_glib_none().0) };
    (value >= 0).then_some(value)
}

pub fn network(wireless: bool, compact: bool) -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: sink the new widget's floating reference.
    unsafe { from_glib_none(plume_network_new(wireless.into(), compact.into())) }
}

pub fn bluetooth(compact: bool) -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: sink the new widget's floating reference.
    unsafe { from_glib_none(plume_bluetooth_new(compact.into())) }
}

pub fn osd_layer_init(window: &gtk::ApplicationWindow) {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: window hasn't been mapped yet on GTK's main thread.
    unsafe { plume_osd_layer_init(window.upcast_ref::<gtk::Widget>().to_glib_none().0) };
}

pub fn cmdline_printerr(cmdline: &gio::ApplicationCommandLine, message: &CStr) {
    // SAFETY: bridge.c formats with "%s" so message cannot act as a format string.
    unsafe { plume_cmdline_printerr(cmdline.to_glib_none().0, message.as_ptr()) };
}

pub fn desktop_layer_init(window: &gtk::ApplicationWindow, monitor: &gdk::Monitor) {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: window hasn't been mapped yet and monitor is live on GTK's thread.
    unsafe {
        plume_desktop_layer_init(
            window.upcast_ref::<gtk::Widget>().to_glib_none().0,
            monitor.to_glib_none().0,
        );
    }
}

pub fn thumbnail_texture(path: &str, size: i32) -> Option<gdk::Texture> {
    // SAFETY: returns an owned GdkTexture (transfer full) or NULL.
    unsafe { from_glib_full(plume_thumbnail_texture(path.to_glib_none().0, size)) }
}

pub fn load_texture_async<F>(path: &str, callback: F)
where
    F: FnOnce(Result<gdk::Texture, glib::Error>) + 'static,
{
    assert!(gtk::is_initialized_main_thread());
    type Callback = Box<dyn FnOnce(Result<gdk::Texture, glib::Error>)>;
    unsafe extern "C" fn trampoline(
        _source: *mut glib::gobject_ffi::GObject,
        result: *mut gio::ffi::GAsyncResult,
        user_data: *mut c_void,
    ) {
        let mut error = ptr::null_mut();
        // SAFETY: GTask invokes this callback exactly once on the main thread
        // with the Box allocated below and returns transfer-full GdkTexture or GError.
        let outcome = unsafe {
            let texture = plume_load_texture_finish(result, &mut error);
            if !texture.is_null() {
                Ok(from_glib_full(texture))
            } else {
                Err(from_glib_full(error))
            }
        };
        let callback = unsafe { Box::from_raw(user_data.cast::<Callback>()) };
        callback(outcome);
    }
    let data: Box<Callback> = Box::new(Box::new(callback));
    unsafe {
        plume_load_texture_async(
            path.to_glib_none().0,
            ptr::null_mut(),
            Some(trampoline),
            Box::into_raw(data).cast(),
        );
    }
}

pub struct StartupEntry {
    pub app: gio::AppInfo,
    pub path: Option<PathBuf>,
    pub enabled: bool,
}

pub fn startup_entries() -> Vec<StartupEntry> {
    unsafe extern "C" fn visitor(
        data: *mut c_void,
        app: *mut gio::ffi::GAppInfo,
        path: *const c_char,
        enabled: glib::ffi::gboolean,
    ) {
        // SAFETY: plume_startup_for_each invokes visitor synchronously while
        // the caller's Vec is exclusively borrowed and the GAppInfo/path are live.
        let entries = unsafe { &mut *data.cast::<Vec<StartupEntry>>() };
        let app: gio::AppInfo = unsafe { from_glib_none(app) };
        let path: Option<String> = unsafe { from_glib_none(path) };
        entries.push(StartupEntry {
            app,
            path: path.map(PathBuf::from),
            enabled: unsafe { from_glib(enabled) },
        });
    }
    let mut entries = Vec::<StartupEntry>::new();
    // SAFETY: entries outlives the synchronous C traversal.
    unsafe {
        plume_startup_for_each(visitor, (&mut entries as *mut Vec<StartupEntry>).cast());
    }
    entries
}

pub struct StartupItem {
    pub filename: String,
    pub app: gio::AppInfo,
    pub system: bool,
    pub enabled: bool,
}

pub fn startup_items() -> Vec<StartupItem> {
    unsafe extern "C" fn visitor(
        data: *mut c_void,
        filename: *const c_char,
        app: *mut gio::ffi::GAppInfo,
        system: glib::ffi::gboolean,
        enabled: glib::ffi::gboolean,
    ) {
        // SAFETY: synchronous call while `items` is exclusively borrowed.
        let items = unsafe { &mut *data.cast::<Vec<StartupItem>>() };
        let filename: String = unsafe { from_glib_none(filename) };
        let app: gio::AppInfo = unsafe { from_glib_none(app) };
        items.push(StartupItem {
            filename,
            app,
            system: unsafe { from_glib(system) },
            enabled: unsafe { from_glib(enabled) },
        });
    }
    let mut items = Vec::<StartupItem>::new();
    // SAFETY: items outlives the synchronous C traversal.
    unsafe {
        plume_startup_list_for_each(visitor, (&mut items as *mut Vec<StartupItem>).cast());
    }
    items
}

pub fn startup_create(
    filename: &str,
    name: &str,
    command: &str,
    terminal: bool,
) -> Result<(), glib::Error> {
    let mut error = ptr::null_mut();
    let ok: bool = unsafe {
        from_glib(plume_startup_create(
            filename.to_glib_none().0,
            name.to_glib_none().0,
            command.to_glib_none().0,
            terminal.into(),
            &mut error,
        ))
    };
    if ok {
        Ok(())
    } else {
        Err(unsafe { from_glib_full(error) })
    }
}

pub fn startup_toggle(filename: &str, system: bool, enable: bool) -> Result<(), glib::Error> {
    let mut error = ptr::null_mut();
    let ok: bool = unsafe {
        from_glib(plume_startup_toggle(
            filename.to_glib_none().0,
            system.into(),
            enable.into(),
            &mut error,
        ))
    };
    if ok {
        Ok(())
    } else {
        Err(unsafe { from_glib_full(error) })
    }
}

pub fn display_page() -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: sink the new widget's floating reference.
    unsafe { from_glib_none(plume_display_page()) }
}

pub fn display_refresh(page: &gtk::Widget) {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: page was created by display_page() and is live on GTK's main thread.
    unsafe { plume_display_refresh(page.to_glib_none().0) };
}

pub fn ui_fonts() -> Vec<String> {
    // SAFETY: plume_ui_fonts returns a newly allocated NULL-terminated strv.
    unsafe { FromGlibPtrContainer::from_glib_full(plume_ui_fonts()) }
}

pub fn ui_font() -> String {
    // SAFETY: returns a newly allocated UTF-8 string.
    unsafe { from_glib_full(plume_ui_font()) }
}

pub fn root_dir() -> PathBuf {
    // SAFETY: returns a newly allocated path string.
    let path: String = unsafe { from_glib_full(plume_root()) };
    PathBuf::from(path)
}

pub fn valid_color(hex: &str) -> bool {
    // SAFETY: borrows hex for validation.
    unsafe { from_glib(plume_valid_color(hex.to_glib_none().0)) }
}

pub fn spawn_group(argv: &[&str]) -> Result<gio::Subprocess, glib::Error> {
    let mut error = ptr::null_mut();
    // SAFETY: to_glib_none() produces a NULL-terminated array of C strings valid for the call.
    let proc = unsafe { plume_spawn_group(argv.to_glib_none().0, &mut error) };
    if proc.is_null() {
        Err(unsafe { from_glib_full(error) })
    } else {
        Ok(unsafe { from_glib_full(proc) })
    }
}

pub fn kill_group(process: &gio::Subprocess) {
    // SAFETY: borrows a live GSubprocess.
    unsafe { plume_kill_group(process.to_glib_none().0) };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PopupAppearance {
    pub scale: u32,
    pub opacity: u32,
}

fn parse_percent(value: &str, low: u32, high: u32) -> Option<u32> {
    if value.is_empty() || value.len() > 9 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse::<u32>().ok().map(|v| v.clamp(low, high))
}

/// Return `true` when quick popups use per-window scale/opacity settings.
/// If `popup_mode` is missing, falls back to `true` when any per-window key is present.
pub fn parse_popup_individual_mode(text: &str) -> bool {
    let mut explicit = None;
    let mut has_override = false;
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if key == "popup_mode" {
            explicit = match val {
                "individual" => Some(true),
                "global" => Some(false),
                _ => explicit,
            };
        } else if matches!(
            key,
            "net_scale"
                | "net_opacity"
                | "audio_scale"
                | "audio_opacity"
                | "control_scale"
                | "control_opacity"
                | "power_scale"
                | "power_opacity"
        ) {
            has_override = true;
        }
    }
    explicit.unwrap_or(has_override)
}

/// Resolve scale (75..=150) and opacity (20..=100) for a popup from `panel.ini`.
/// `launcher` uses its own keys; quick popups use `popup_scale`/`popup_opacity` in
/// `global` mode, or `<name>_scale`/`<name>_opacity` (with global fallback) in
/// `individual` mode.
pub fn parse_popup_appearance(text: &str, name: &str) -> PopupAppearance {
    let use_individual = name == "launcher" || parse_popup_individual_mode(text);
    let mut global_scale = 100u32;
    let mut global_opacity = 100u32;
    let mut specific_scale = None;
    let mut specific_opacity = None;
    let scale_key = format!("{name}_scale");
    let opacity_key = format!("{name}_opacity");

    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if name != "launcher" && key == "popup_scale" {
            if let Some(parsed) = parse_percent(val, 75, 150) {
                global_scale = parsed;
            }
        } else if name != "launcher" && key == "popup_opacity" {
            if let Some(parsed) = parse_percent(val, 20, 100) {
                global_opacity = parsed;
            }
        } else if use_individual && key == scale_key {
            specific_scale = parse_percent(val, 75, 150);
        } else if use_individual && key == opacity_key {
            specific_opacity = parse_percent(val, 20, 100);
        }
    }
    PopupAppearance {
        scale: specific_scale.unwrap_or(global_scale),
        opacity: specific_opacity.unwrap_or(global_opacity),
    }
}

pub fn load_popup_appearance(name: &str) -> PopupAppearance {
    let path = glib::user_config_dir().join("plume/panel.ini");
    let text = std::fs::read_to_string(path).unwrap_or_default();
    parse_popup_appearance(&text, name)
}

pub fn watch_popup_style(
    window: &gtk::ApplicationWindow,
    name: &'static str,
    css_class: &'static str,
    base_width: i32,
    base_padding: i32,
    on_scale: impl Fn(u32) + 'static,
) {
    let provider = gtk::CssProvider::new();
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_USER + 5,
        );
    }
    let apply = std::rc::Rc::new(move || {
        let cfg = load_popup_appearance(name);
        let alpha = format!("{}.{:02}", cfg.opacity / 100, cfg.opacity % 100);
        let font_px = (14.0 * cfg.scale as f64 / 100.0).max(10.0);
        let width_px = (base_width * cfg.scale as i32 / 100).max(120);
        let pad_px = (base_padding * cfg.scale as i32 / 100).max(6);
        let css = format!(
            ".plume-surface.{css_class} {{\n\
               background: alpha(@plume_bg, {alpha});\n\
               font-size: {font_px:.1}px;\n\
               min-width: {width_px}px;\n\
               padding: {pad_px}px;\n\
             }}\n\
             .plume-surface.{css_class} button.control-tile:not(.selected):not(:disabled),\n\
             .plume-surface.{css_class} .audio-section,\n\
             .plume-surface.{css_class} .net-section {{\n\
               background: alpha(@plume_card, {alpha});\n\
             }}\n"
        );
        provider.load_from_string(&css);
        on_scale(cfg.scale);
    });
    apply();
    let apply_watch = apply.clone();
    watch(window, "panel.ini", move || apply_watch());
    let apply_show = apply;
    window.connect_show(move |_| apply_show());
}

pub fn list_box_tab_item(list: &gtk::ListBox) {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: borrows a live GtkListBox on GTK's main thread.
    unsafe { plume_list_box_tab_item(list.upcast_ref::<gtk::Widget>().to_glib_none().0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_appearance_inherits_global_and_isolates_launcher() {
        let ini = "popup_scale=120\npopup_opacity=65\naudio_scale=85\nlauncher_scale=135\nlauncher_opacity=80\n";
        assert!(parse_popup_individual_mode(ini));
        assert_eq!(
            parse_popup_appearance(ini, "net"),
            PopupAppearance { scale: 120, opacity: 65 }
        );
        assert_eq!(
            parse_popup_appearance(ini, "audio"),
            PopupAppearance { scale: 85, opacity: 65 }
        );
        assert_eq!(
            parse_popup_appearance(ini, "launcher"),
            PopupAppearance { scale: 135, opacity: 80 }
        );

        let global_ini = format!("popup_mode=global\n{ini}");
        assert!(!parse_popup_individual_mode(&global_ini));
        assert_eq!(
            parse_popup_appearance(&global_ini, "audio"),
            PopupAppearance { scale: 120, opacity: 65 }
        );
        assert_eq!(
            parse_popup_appearance(&global_ini, "launcher"),
            PopupAppearance { scale: 135, opacity: 80 }
        );

        assert!(!parse_popup_individual_mode("popup_scale=10\npopup_opacity=999\n"));
        assert_eq!(
            parse_popup_appearance("popup_scale=10\npopup_opacity=999\n", "power"),
            PopupAppearance { scale: 75, opacity: 100 }
        );
        assert_eq!(
            parse_popup_appearance("net_scale=abc\n", "launcher"),
            PopupAppearance { scale: 100, opacity: 100 }
        );
    }
}
