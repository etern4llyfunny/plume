#![deny(unsafe_code)]

#[allow(unsafe_code)]
mod layer;
mod modules;
mod mpris;
mod tray;

use gtk::{Align, Orientation, gdk, gio, glib, prelude::*};
use layer::Edge;
use modules::{PanelWidgets, SharedData, build_module, clock_needs_seconds, init_time_locale, update_clock, update_widgets};
use plume::{
    json::Value,
    panel::{PanelConfig, build_panel_css, load_custom_css, load_dock_hidden, load_panel_palette},
    runtime::{receive_event, receive_message, send_message, wayfire_socket},
};
use std::{
    cell::{OnceCell, RefCell},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[allow(unsafe_code)]
mod signals {
    use std::{
        cell::RefCell,
        ffi::{c_int, c_uint, c_void},
    };

    const SIGUSR1: c_int = 10;
    const SIGUSR2: c_int = 12;

    type Callback = Box<dyn Fn()>;

    thread_local! {
        static ON_REFRESH: RefCell<Option<Callback>> = const { RefCell::new(None) };
        static ON_RELOAD: RefCell<Option<Callback>> = const { RefCell::new(None) };
    }

    unsafe extern "C" {
        fn g_unix_signal_add(
            signum: c_int,
            handler: unsafe extern "C" fn(*mut c_void) -> c_int,
            user_data: *mut c_void,
        ) -> c_uint;
        fn g_source_remove(tag: c_uint) -> c_int;
    }

    unsafe extern "C" fn on_usr1(_: *mut c_void) -> c_int {
        ON_REFRESH.with(|cb| {
            if let Some(f) = cb.borrow().as_ref() {
                f();
            }
        });
        1 // G_SOURCE_CONTINUE
    }

    unsafe extern "C" fn on_usr2(_: *mut c_void) -> c_int {
        ON_RELOAD.with(|cb| {
            if let Some(f) = cb.borrow().as_ref() {
                f();
            }
        });
        1 // G_SOURCE_CONTINUE
    }

    pub struct Guard {
        usr1: c_uint,
        usr2: c_uint,
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                if self.usr1 != 0 {
                    g_source_remove(self.usr1);
                }
                if self.usr2 != 0 {
                    g_source_remove(self.usr2);
                }
            }
            ON_REFRESH.with(|cb| cb.borrow_mut().take());
            ON_RELOAD.with(|cb| cb.borrow_mut().take());
        }
    }

    pub fn install(on_refresh: impl Fn() + 'static, on_reload: impl Fn() + 'static) -> Guard {
        ON_REFRESH.with(|cb| *cb.borrow_mut() = Some(Box::new(on_refresh)));
        ON_RELOAD.with(|cb| *cb.borrow_mut() = Some(Box::new(on_reload)));
        // SAFETY: g_unix_signal_add dispatches callbacks on the GLib main thread.
        let usr1 = unsafe { g_unix_signal_add(SIGUSR1, on_usr1, std::ptr::null_mut()) };
        let usr2 = unsafe { g_unix_signal_add(SIGUSR2, on_usr2, std::ptr::null_mut()) };
        Guard { usr1, usr2 }
    }
}

struct BarWindow {
    window: gtk::ApplicationWindow,
    widgets: RefCell<PanelWidgets>,
}

struct PanelHost {
    app: gtk::Application,
    _hold: gio::ApplicationHoldGuard,
    shared: Rc<SharedData>,
    css: gtk::CssProvider,
    custom_css: gtk::CssProvider,
    bars: RefCell<Vec<BarWindow>>,
    clock_timer: RefCell<Option<glib::SourceId>>,
    _dock_monitor: RefCell<Option<gio::FileMonitor>>,
    _signals: RefCell<Option<signals::Guard>>,
    ipc_dirty: Arc<AtomicBool>,
    stop_ipc: Arc<AtomicBool>,
}

fn is_compact(cfg: &PanelConfig, palette: &std::collections::HashMap<String, String>, monitor: &gdk::Monitor) -> bool {
    let area = monitor.geometry();
    let vertical = matches!(cfg.position.as_str(), "left" | "right");
    let length = if vertical { area.height() } else { area.width() } as f64;
    if length <= 0.0 {
        return false;
    }
    let pixels: i64 = palette
        .get("pixels")
        .and_then(|s| s.parse().ok())
        .unwrap_or(14);
    let mut normal = if vertical {
        330 + 12 * pixels
    } else {
        270 + 37 * pixels
    };
    if cfg.contains_module("memory") {
        normal += if vertical { 5 } else { 12 } * pixels;
    }
    length < (normal as f64) * (cfg.scale as f64) / 100.0
}

fn zone_lists(cfg: &PanelConfig, vertical: bool, dock_hidden: bool) -> (Vec<String>, Vec<String>, Vec<String>) {
    let (mut left, center, right) = if cfg.custom_layout {
        (
            cfg.modules_left.clone(),
            cfg.modules_center.clone(),
            cfg.modules_right.clone(),
        )
    } else {
        let mut l = cfg.modules_left.clone();
        let c = cfg.modules_center.clone();
        let mut r: Vec<String> = cfg
            .modules_right
            .iter()
            .filter(|m| m.as_str() != "tray")
            .cloned()
            .collect();
        if vertical {
            l.push("tray".to_owned());
        } else {
            r.insert(0, "tray".to_owned());
        }
        if !l.iter().chain(c.iter()).chain(r.iter()).any(|m| m == "mpris") {
            r.insert(0, "mpris".to_owned());
        }
        (l, c, r)
    };
    let has_tb = left.iter().any(|m| m == "taskbar")
        || center.iter().any(|m| m == "taskbar")
        || right.iter().any(|m| m == "taskbar");
    if cfg.taskbar_only_when_dock_hidden && dock_hidden && !has_tb {
        let pos = left
            .iter()
            .position(|m| m == "workspaces")
            .or_else(|| left.iter().position(|m| m == "launcher"))
            .map(|i| i + 1)
            .unwrap_or(left.len());
        left.insert(pos, "taskbar".to_owned());
    }
    (left, center, right)
}

impl PanelHost {
    fn new(app: &gtk::Application) -> Rc<Self> {
        init_time_locale();
        plume::install_style(app);
        let display = gdk::Display::default().expect("plume-panel requires a GTK display");
        let css = gtk::CssProvider::new();
        let custom_css = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_USER + 6,
        );
        gtk::style_context_add_provider_for_display(
            &display,
            &custom_css,
            gtk::STYLE_PROVIDER_PRIORITY_USER + 7,
        );
        let tray = tray::TrayHost::new();
        let mpris = mpris::MprisClient::new();
        let shared = Rc::new(SharedData::new(tray, mpris));
        let host = Rc::new(Self {
            app: app.clone(),
            _hold: app.hold(),
            shared,
            css,
            custom_css,
            bars: RefCell::new(Vec::new()),
            clock_timer: RefCell::new(None),
            _dock_monitor: RefCell::new(None),
            _signals: RefCell::new(None),
            ipc_dirty: Arc::new(AtomicBool::new(false)),
            stop_ipc: Arc::new(AtomicBool::new(false)),
        });

        let weak_upd = Rc::downgrade(&host);
        let on_update: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(h) = weak_upd.upgrade() {
                h.update_all();
            }
        });
        host.shared.init_backends(on_update.clone());
        let weak_tray = Rc::downgrade(&host);
        host.shared.tray.on_change(move || {
            if let Some(h) = weak_tray.upgrade() {
                h.update_all();
            }
        });
        let weak_mpris = Rc::downgrade(&host);
        host.shared.mpris.on_change(move || {
            if let Some(h) = weak_mpris.upgrade() {
                h.update_all();
            }
        });

        host.shared.sample_fast();
        host.shared.sample_net_fallback();
        host.shared.refresh_workspace_and_kbd_async();
        host.rebuild();

        // Watch config files for instant live reload.
        for file in [
            "panel.ini",
            "panel-custom.css",
            "theme.ini",
            "typography.ini",
            "accessibility.ini",
        ] {
            let weak = Rc::downgrade(&host);
            plume::watch(app, file, move || {
                if let Some(h) = weak.upgrade() {
                    h.rebuild();
                }
            });
        }

        // Watch dock-state file in $PLUME_RUNTIME for Dock ↔ Panel taskbar coupling.
        if let Some(path) = plume::panel::dock_state_path() {
            let file = gio::File::for_path(&path);
            if let Ok(mon) = file.monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE) {
                let weak = Rc::downgrade(&host);
                mon.connect_changed(move |_, _, _, _| {
                    if let Some(h) = weak.upgrade() {
                        h.sync_dock_state();
                    }
                });
                host._dock_monitor.replace(Some(mon));
            }
        }

        // Hotplug monitors.
        let weak_mon = Rc::downgrade(&host);
        display.monitors().connect_items_changed(move |_, _, _, _| {
            if let Some(h) = weak_mon.upgrade() {
                h.rebuild();
            }
        });

        // Periodic lightweight stat sampling (memory/cpu/temp/disk/bat/backlight/privacy).
        let weak_stat = Rc::downgrade(&host);
        glib::timeout_add_seconds_local(2, move || {
            let Some(h) = weak_stat.upgrade() else {
                return glib::ControlFlow::Break;
            };
            h.sync_dock_state();
            h.shared.sample_fast();
            h.update_all();
            glib::ControlFlow::Continue
        });

        // Periodic async network status refresh.
        let weak_net = Rc::downgrade(&host);
        glib::timeout_add_seconds_local(4, move || {
            let Some(h) = weak_net.upgrade() else {
                return glib::ControlFlow::Break;
            };
            h.trigger_net_refresh();
            glib::ControlFlow::Continue
        });
        host.trigger_net_refresh();

        // Register GLib UNIX signal sources (no 80ms polling) + Wayfire event thread.
        let weak_r = Rc::downgrade(&host);
        let weak_l = Rc::downgrade(&host);
        let sig_guard = signals::install(
            move || {
                if let Some(h) = weak_r.upgrade() {
                    h.shared.refresh_workspace_and_kbd_async();
                }
            },
            move || {
                if let Some(h) = weak_l.upgrade() {
                    h.rebuild();
                }
            },
        );
        host._signals.replace(Some(sig_guard));
        host.spawn_wayfire_watcher();
        host
    }

    fn trigger_net_refresh(self: &Rc<Self>) {
        let owner = {
            let bars = self.bars.borrow();
            bars.first().map(|b| b.window.upcast_ref::<gtk::Widget>().clone())
        };
        if let Some(owner) = owner {
            let weak = Rc::downgrade(self);
            let done: Rc<dyn Fn()> = Rc::new(move || {
                if let Some(h) = weak.upgrade() {
                    h.update_all();
                }
            });
            self.shared.refresh_net_async(&owner, done);
        }
    }

    fn sync_dock_state(self: &Rc<Self>) {
        let cfg = self.shared.cfg.borrow().clone();
        let hidden = load_dock_hidden(&cfg);
        let prev = self.shared.dock_hidden.replace(hidden);
        if prev != hidden && cfg.taskbar_only_when_dock_hidden {
            if hidden && !cfg.contains_module("taskbar") {
                self.rebuild();
            } else {
                self.update_all();
            }
        }
    }

    fn schedule_clock(self: &Rc<Self>) {
        if let Some(id) = self.clock_timer.take() {
            id.remove();
        }
        let need_sec = clock_needs_seconds(&self.shared.cfg.borrow());
        let delay_ms = if need_sec {
            1000u64
        } else {
            let secs = glib::DateTime::now_local()
                .map(|dt| dt.second().clamp(0, 59) as u64)
                .unwrap_or(0);
            ((60 - secs).max(1)) * 1000
        };
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(delay_ms), move || {
            if let Some(h) = weak.upgrade() {
                h.clock_timer.replace(None);
                h.update_clock_all();
                h.schedule_clock();
            }
        });
        self.clock_timer.replace(Some(id));
    }

    fn spawn_wayfire_watcher(self: &Rc<Self>) {
        thread_local! {
            static PANEL_SHARED_TARGET: RefCell<std::rc::Weak<SharedData>> =
                const { RefCell::new(std::rc::Weak::new()) };
        }
        let stop = self.stop_ipc.clone();
        let dirty = self.ipc_dirty.clone();
        let ctx = glib::MainContext::default();
        PANEL_SHARED_TARGET.with(|slot| *slot.borrow_mut() = Rc::downgrade(&self.shared));
        // Dispatch directly onto the GTK main thread without a polling timer.
        let _ = std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let Ok(mut stream) = wayfire_socket() else {
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                };
                let data = Value::obj(vec![(
                    "events",
                    Value::Array(vec![
                        Value::Str("wset-workspace-changed".into()),
                        Value::Str("output-gain-focus".into()),
                        Value::Str("output-wset-changed".into()),
                    ]),
                )]);
                if send_message(&mut stream, "window-rules/events/watch", data).is_err() {
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
                // Discard the initial acknowledgement reply so it doesn't trigger a spurious refresh.
                match receive_message(&mut stream) {
                    Ok(reply)
                        if reply
                            .get("error")
                            .is_none_or(|e| matches!(e, Value::Null | Value::Bool(false))) => {}
                    _ => {
                        std::thread::sleep(Duration::from_secs(2));
                        continue;
                    }
                }
                let mut err_sleep = false;
                while !stop.load(Ordering::Relaxed) {
                    match receive_event(&mut stream) {
                        Ok(None) => continue,
                        Ok(Some(_)) => {}
                        Err(_) => {
                            err_sleep = true;
                            break;
                        }
                    }
                    if !dirty.swap(true, Ordering::AcqRel) {
                        let dirty_cb = dirty.clone();
                        ctx.invoke(move || {
                            dirty_cb.store(false, Ordering::Release);
                            if let Some(shared) =
                                PANEL_SHARED_TARGET.with(|slot| slot.borrow().upgrade())
                            {
                                shared.refresh_workspace_and_kbd_async();
                            }
                        });
                    }
                }
                if err_sleep && !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_secs(2));
                }
            }
        });
    }

    fn update_clock_all(&self) {
        let bars = self.bars.borrow();
        for bar in bars.iter() {
            update_clock(&self.shared, &bar.widgets.borrow());
        }
    }

    fn update_all(&self) {
        let bars = self.bars.borrow();
        for bar in bars.iter() {
            update_widgets(&self.shared, &bar.widgets.borrow());
        }
    }

    fn rebuild(self: &Rc<Self>) {
        let cfg = PanelConfig::load();
        let dock_hidden = load_dock_hidden(&cfg);
        self.shared.dock_hidden.set(dock_hidden);
        *self.shared.cfg.borrow_mut() = cfg.clone();

        let palette = load_panel_palette();
        let mode = palette.get("mode").map(String::as_str).unwrap_or("dark").to_owned();
        let edge = Edge::from_pref(&cfg.position);
        let vertical = edge.vertical();
        let spacing = cfg.spacing.clamp(0, 24) as i32;

        // Destroy previous windows cleanly before rebuilding on monitors.
        let old_bars = std::mem::take(&mut *self.bars.borrow_mut());
        for bar in old_bars {
            bar.window.close();
        }

        let Some(display) = gdk::Display::default() else {
            return;
        };
        let monitors = display.monitors();
        let mut new_bars = Vec::new();
        for i in 0..monitors.n_items() {
            let Some(monitor) = monitors.item(i).and_downcast::<gdk::Monitor>() else {
                continue;
            };
            let compact = is_compact(&cfg, &palette, &monitor);

            let window = gtk::ApplicationWindow::new(&self.app);
            window.add_css_class("plume-panel-win");
            window.set_decorated(false);
            layer::init(&window, &monitor);
            layer::apply_geometry(&window, edge, cfg.margin_x as i32, cfg.margin_y as i32);

            let bar = gtk::CenterBox::new();
            bar.add_css_class("plume-panel-bar");
            bar.add_css_class(cfg.position.as_str());
            if compact {
                bar.add_css_class("compact");
            }
            bar.set_orientation(if vertical {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            });
            bar.set_hexpand(!vertical);
            bar.set_vexpand(vertical);

            let orient = if vertical {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            };
            let start = gtk::Box::new(orient, spacing);
            let center = gtk::Box::new(orient, spacing);
            let end = gtk::Box::new(orient, spacing);
            if vertical {
                start.set_halign(Align::Center);
                center.set_halign(Align::Center);
                end.set_halign(Align::Center);
            } else {
                start.set_valign(Align::Center);
                center.set_valign(Align::Center);
                end.set_valign(Align::Center);
            }

            let mut widgets = PanelWidgets::empty(vertical, compact);
            let (left_ids, center_ids, right_ids) = zone_lists(&cfg, vertical, dock_hidden);
            for (target, ids) in [(&start, left_ids), (&center, center_ids), (&end, right_ids)] {
                for id in ids {
                    if let Some(w) =
                        build_module(&self.shared, &mut widgets, &id, &mode, vertical, compact)
                    {
                        target.append(&w);
                    }
                }
            }
            bar.set_start_widget(Some(&start));
            bar.set_center_widget(Some(&center));
            bar.set_end_widget(Some(&end));
            window.set_child(Some(&bar));
            window.present();

            update_widgets(&self.shared, &widgets);
            new_bars.push(BarWindow {
                window,
                widgets: RefCell::new(widgets),
            });
        }
        let css_text = build_panel_css(&cfg, &palette, false);
        self.css.load_from_string(&css_text);
        self.custom_css.load_from_string(&load_custom_css());
        self.bars.replace(new_bars);
        self.schedule_clock();
    }
}

impl Drop for PanelHost {
    fn drop(&mut self) {
        self.stop_ipc.store(true, Ordering::Relaxed);
        if let Some(id) = self.clock_timer.take() {
            id.remove();
        }
        self._signals.take();
    }
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::new(
        Some("org.ouvert.plume.panel"),
        gio::ApplicationFlags::empty(),
    );
    let host = Rc::new(OnceCell::new());
    app.connect_activate(glib::clone!(
        #[weak]
        host,
        move |app| {
            host.get_or_init(|| PanelHost::new(app));
        }
    ));
    app.run()
}
