//! Pure Rust shared library for all Plume desktop components.

mod bluetooth;
mod brightness;
mod desktop;
mod display_settings;
pub mod history;
pub mod json;
pub mod keybindings;
pub mod layer_shell;
mod mixer;
mod network;
mod notifications;
pub mod palette;
pub mod panel;
mod popup;
pub mod runtime;
pub mod shapes;
pub mod sound;
mod startup;
pub mod style;
pub mod terminal;
pub mod toplevel;
mod transfer;
mod ui;
pub mod wallpaper;

pub use desktop::{
    app_runs_in_terminal, desktop_app, desktop_app_filename, desktop_app_from_path, keywords,
    read_pins, toggle_pin, watch,
};

use gtk::{
    gdk, gio, glib,
    prelude::*,
};
use std::{
    cell::LazyCell,
    ffi::{CStr, OsStr},
    path::PathBuf,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PanelEdge {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PopupAnchor {
    Center,
    Clock,
    Status,
    Apps,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MixerView {
    Settings = 0,
    Popup = 1,
    Level = 2,
}

pub struct StartupEntry {
    pub app: gio::AppInfo,
    pub path: Option<PathBuf>,
    pub enabled: bool,
}

pub struct StartupItem {
    pub filename: String,
    pub app: gio::AppInfo,
    pub system: bool,
    pub enabled: bool,
}

pub fn app_window(app: &gtk::Application) -> gtk::ApplicationWindow {
    ui::app_window(app)
}

pub fn dialog_window(
    parent: &impl IsA<gtk::Widget>,
    title: &str,
    width: i32,
    height: i32,
) -> gtk::Window {
    ui::dialog_window(parent, title, width, height)
}

pub fn transfer_file<F: FnMut(i64, i64)>(
    source: &gio::File,
    destination: &gio::File,
    is_move: bool,
    cancel: &gio::Cancellable,
    progress: F,
) -> Result<(), glib::Error> {
    transfer::transfer_file(source, destination, is_move, cancel, progress)
}

pub fn sync_path(path: &std::path::Path) -> Result<(), glib::Error> {
    transfer::sync_path(path)
}

pub fn sync_dir(path: &std::path::Path) -> Result<(), glib::Error> {
    transfer::sync_dir(path)
}

pub fn header_bar() -> gtk::HeaderBar {
    ui::header_bar()
}

pub fn label(text: &str, style: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    if !style.is_empty() {
        label.add_css_class(style);
    }
    label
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
    ui::install_style(app);
}

pub fn stylesheet(name: &CStr) {
    ui::stylesheet_str(&name.to_string_lossy());
}

pub fn popup(
    app: &gtk::Application,
    card: &gtk::Box,
    name: &'static CStr,
    anchor: PopupAnchor,
) -> gtk::ApplicationWindow {
    install_style(app);
    let window = gtk::ApplicationWindow::new(app);
    popup::setup(&window, card, name, anchor);
    window
}

pub fn notification_list() -> gtk::Widget {
    notifications::notification_list()
}

pub fn quiet_switch(status: &gtk::Label) -> gtk::Widget {
    notifications::quiet_switch(status)
}

pub fn icon_button(icon: &CStr, label: &CStr) -> gtk::Button {
    ui::icon_button(&icon.to_string_lossy(), &label.to_string_lossy())
}

pub fn action(icon: &CStr, title: &CStr) -> gtk::Button {
    action_with_hint(icon, title, None)
}

pub fn action_with_hint(icon: &CStr, title: &CStr, hint: Option<&CStr>) -> gtk::Button {
    let hint_s = hint.map(|h| h.to_string_lossy());
    ui::action_with_hint(
        &icon.to_string_lossy(),
        &title.to_string_lossy(),
        hint_s.as_deref(),
    )
}

pub fn pref(file: &CStr, key: &CStr, fallback: &CStr) -> String {
    ui::pref_str(
        &file.to_string_lossy(),
        &key.to_string_lossy(),
        &fallback.to_string_lossy(),
    )
}

pub fn is_light_theme() -> bool {
    ui::theme().light
}

pub fn theme_mode() -> String {
    ui::theme().mode
}

pub fn theme_tint() -> String {
    ui::theme().tint
}

pub fn theme_style() -> String {
    ui::theme().style
}

pub fn theme_dynamic_wallpaper() -> bool {
    ui::theme().dynamic_wallpaper
}

pub fn wallpaper_seed() -> Option<String> {
    let t = ui::theme();
    ui::wallpaper_seed_for(&t)
}

pub fn effective_ui_font(style_id: &str) -> String {
    ui::effective_ui_font(style_id)
}

pub fn panel_edge() -> PanelEdge {
    ui::panel_edge()
}

pub fn default_wallpaper(light: bool) -> PathBuf {
    ui::default_wallpaper(light)
}

pub fn default_wallpaper_for(light: bool, accent: &str) -> PathBuf {
    ui::default_wallpaper_for(light, accent)
}

pub fn default_wallpaper_for_mode(mode: &str, accent: &str) -> PathBuf {
    ui::default_wallpaper_for_mode(mode, accent)
}

pub fn theme_wallpaper() -> PathBuf {
    ui::theme_wallpaper()
}

pub fn is_builtin_flight_wallpaper(path: &str) -> bool {
    ui::is_builtin_flight_wallpaper(path)
}

pub fn sync_wallpaper_for_mode(light: bool) -> Result<(), glib::Error> {
    ui::sync_wallpaper_for_mode(light)
}

pub fn set_wallpaper(path: &str) -> Result<(), glib::Error> {
    ui::set_wallpaper(path)
}

pub fn stop_gammastep() {
    runtime::stop_gammastep();
}

pub fn start(program: &CStr, arg: Option<&CStr>) -> bool {
    let arg_s = arg.map(|a| a.to_string_lossy());
    ui::start(&program.to_string_lossy(), arg_s.as_deref())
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
    let timeout: std::rc::Rc<std::cell::Cell<Option<glib::SourceId>>> =
        std::rc::Rc::new(std::cell::Cell::new(None));
    let timeout_fire = timeout.clone();
    timeout.set(Some(glib::timeout_add_seconds_local_once(5, move || {
        timeout_fire.take();
        timed.force_exit();
    })));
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

/// Like `query`, but always invokes `complete` even if `owner` was unrooted while the
/// subprocess ran so callers can reliably reset in-flight state flags.
pub fn query_always(
    owner: &impl IsA<gtk::Widget>,
    argv: &[&str],
    complete: impl FnOnce(Option<String>, bool) + 'static,
) {
    let Some(&program) = argv.first() else {
        complete(None, owner.root().is_some());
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
        complete(None, owner.root().is_some());
        return;
    };
    let weak = owner.downgrade();
    let timed = process.clone();
    let timeout: std::rc::Rc<std::cell::Cell<Option<glib::SourceId>>> =
        std::rc::Rc::new(std::cell::Cell::new(None));
    let timeout_fire = timeout.clone();
    timeout.set(Some(glib::timeout_add_seconds_local_once(5, move || {
        timeout_fire.take();
        timed.force_exit();
    })));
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
        let rooted = weak.upgrade().is_some_and(|w| w.root().is_some());
        complete(output, rooted);
    });
}

pub fn set_pref(file: &CStr, key: &CStr, value: &CStr) -> Result<(), glib::Error> {
    ui::set_pref_str(
        &file.to_string_lossy(),
        &key.to_string_lossy(),
        &value.to_string_lossy(),
    )
}

pub fn mixer(view: MixerView) -> gtk::Widget {
    mixer::widget(view)
}

pub fn brightness(compact: bool) -> gtk::Widget {
    brightness::widget(compact)
}

pub fn brightness_percent(output: &str) -> Option<i32> {
    brightness::percent(output)
}

pub fn network(wireless: bool, compact: bool) -> gtk::Widget {
    network::widget(wireless, compact)
}

pub fn bluetooth(compact: bool) -> gtk::Widget {
    bluetooth::widget(compact)
}

pub fn osd_layer_init(window: &gtk::ApplicationWindow) {
    layer_shell::init_osd(window);
}

pub fn cmdline_printerr(cmdline: &gio::ApplicationCommandLine, message: &CStr) {
    ui::cmdline_printerr(cmdline, message);
}

pub fn desktop_layer_init(window: &gtk::ApplicationWindow, monitor: &gdk::Monitor) {
    layer_shell::init_desktop(window, monitor);
}

pub fn thumbnail_texture(path: &str, size: i32) -> Option<gdk::Texture> {
    ui::thumbnail_texture(path, size)
}

pub fn svg_texture(svg: &str, size: i32) -> Option<gdk::Texture> {
    ui::svg_texture(svg, size)
}

pub fn load_texture_async<F>(path: &str, callback: F)
where
    F: FnOnce(Result<gdk::Texture, glib::Error>) + 'static,
{
    ui::load_texture_async(path, callback);
}

pub fn startup_entries() -> Vec<StartupEntry> {
    startup::entries()
}

pub fn startup_items() -> Vec<StartupItem> {
    startup::items()
}

pub fn startup_create(
    filename: &str,
    name: &str,
    command: &str,
    terminal: bool,
) -> Result<(), glib::Error> {
    startup::create(filename, name, command, terminal)
}

pub fn startup_toggle(filename: &str, system: bool, enable: bool) -> Result<(), glib::Error> {
    startup::toggle(filename, system, enable)
}

pub fn display_page() -> gtk::Widget {
    display_settings::page()
}

pub fn display_refresh(page: &gtk::Widget) {
    display_settings::refresh_page(page);
}

pub fn ui_fonts() -> Vec<String> {
    ui::ui_fonts()
}

pub fn ui_font() -> String {
    ui::ui_font()
}

pub fn root_dir() -> PathBuf {
    ui::root_dir()
}

pub fn valid_color(hex: &str) -> bool {
    ui::valid_color(hex)
}

pub fn spawn_group(argv: &[&str]) -> Result<gio::Subprocess, glib::Error> {
    ui::spawn_group(argv)
}

pub fn kill_group(process: &gio::Subprocess) {
    ui::kill_group(process);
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
            if let Some(parsed) = parse_percent(val, 75, 150) {
                specific_scale = Some(parsed);
            }
        } else if use_individual
            && key == opacity_key
            && let Some(parsed) = parse_percent(val, 20, 100)
        {
            specific_opacity = Some(parsed);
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
    let display_weak = gdk::Display::default().map(|display| {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_USER + 5,
        );
        display.downgrade()
    });
    let provider_rm = provider.clone();
    window.connect_destroy(move |_| {
        if let Some(display) = display_weak.as_ref().and_then(glib::WeakRef::upgrade) {
            gtk::style_context_remove_provider_for_display(&display, &provider_rm);
        }
    });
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
    ui::list_box_tab_item(list);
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
