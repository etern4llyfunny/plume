//! Bluetooth D-Bus management widget (pure Rust replacement for `plume-bluetooth.c`).

use crate::{label, ui};
use gtk::{
    gio,
    glib::{self, translate::ToGlibPtrMut},
    pango,
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";

struct Bluetooth {
    root: glib::WeakRef<gtk::Box>,
    power: gtk::Switch,
    status: gtk::Label,
    list: gtk::Box,
    scan: gtk::Button,
    error: gtk::Label,
    manager: RefCell<Option<gio::DBusObjectManagerClient>>,
    adapter: RefCell<Option<gio::DBusProxy>>,
    redraw_id: RefCell<Option<glib::SourceId>>,
    scan_timeout: RefCell<Option<glib::SourceId>>,
    busy: Cell<bool>,
    syncing: Cell<bool>,
    compact: bool,
    starting_scan: Cell<bool>,
    scan_pending: Cell<bool>,
    scan_gen: Cell<u64>,
    connecting: Cell<bool>,
}

impl Drop for Bluetooth {
    fn drop(&mut self) {
        if let Some(id) = self.redraw_id.borrow_mut().take() {
            id.remove();
        }
        self.stop_scan();
    }
}

fn flag(proxy: Option<&gio::DBusProxy>, name: &str) -> bool {
    proxy
        .and_then(|p| p.cached_property(name))
        .and_then(|v| v.get::<bool>())
        .unwrap_or(false)
}

fn text_property(proxy: &gio::DBusProxy, name: &str) -> Option<String> {
    proxy
        .cached_property(name)
        .and_then(|v| v.get::<String>())
}

impl Bluetooth {
    fn stop_discovery(&self) {
        self.scan_pending.set(false);
        self.scan_timeout.borrow_mut().take();
        if let Some(adapter) = self.adapter.borrow().as_ref() {
            adapter.call(
                "StopDiscovery",
                None,
                gio::DBusCallFlags::NONE,
                3000,
                gio::Cancellable::NONE,
                |_| {},
            );
        }
    }

    fn stop_scan(&self) {
        self.scan_gen.set(self.scan_gen.get().wrapping_add(1));
        let had_timer = self.scan_timeout.borrow_mut().take();
        let was_pending = self.scan_pending.replace(false);
        let discovering = flag(self.adapter.borrow().as_ref(), "Discovering");
        if let Some(id) = had_timer {
            id.remove();
            self.stop_discovery();
        } else if was_pending || discovering {
            self.stop_discovery();
        }
    }

    fn queue_redraw(self: &Rc<Self>) {
        if self.redraw_id.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(180), move || {
            if let Some(bt) = weak.upgrade() {
                bt.redraw_id.borrow_mut().take();
                bt.render();
            }
        });
        *self.redraw_id.borrow_mut() = Some(id);
    }

    fn request(
        self: &Rc<Self>,
        proxy: &gio::DBusProxy,
        method: &str,
        args: Option<&glib::Variant>,
    ) {
        self.busy.set(true);
        self.error.set_visible(false);
        self.list.set_sensitive(false);
        self.power.set_sensitive(false);
        self.scan.set_sensitive(false);
        self.status.set_text("Подождите…");

        let timeout = if method == "Pair" { 60000 } else { 15000 };
        let req_scan = self.starting_scan.replace(false);
        let req_gen = self.scan_gen.get();
        let bt = self.clone();
        let source_proxy = proxy.clone();
        proxy.call(
            method,
            args,
            gio::DBusCallFlags::NONE,
            timeout,
            gio::Cancellable::NONE,
            move |res| {
                bt.busy.set(false);
                if req_scan && res.is_ok() {
                    let same_adapter = bt
                        .adapter
                        .borrow()
                        .as_ref()
                        .is_some_and(|a| a == &source_proxy);
                    if same_adapter
                        && bt.scan_gen.get() == req_gen
                        && bt.root.upgrade().is_some_and(|r| r.is_mapped())
                    {
                        bt.scan_pending.set(true);
                        let weak = Rc::downgrade(&bt);
                        let id = glib::timeout_add_seconds_local_once(12, move || {
                            if let Some(bt) = weak.upgrade() {
                                bt.stop_discovery();
                            }
                        });
                        if let Some(old) = bt.scan_timeout.borrow_mut().replace(id) {
                            old.remove();
                        }
                    } else {
                        source_proxy.call(
                            "StopDiscovery",
                            None,
                            gio::DBusCallFlags::NONE,
                            3000,
                            gio::Cancellable::NONE,
                            |_| {},
                        );
                    }
                }
                if let Err(mut err) = res {
                    let msg = strip_remote_error(&mut err);
                    bt.error.set_text(&msg);
                    bt.error.set_visible(true);
                }
                bt.render();
            },
        );
    }

    fn add_device(self: &Rc<Self>, device: &gio::DBusProxy) {
        let connected = flag(Some(device), "Connected");
        let paired = flag(Some(device), "Paired");
        let Some(alias) = text_property(device, "Alias").filter(|a| !a.is_empty()) else {
            return;
        };
        if !paired && !connected && self.compact {
            return;
        }
        let icon_name = text_property(device, "Icon")
            .map(|i| format!("{i}-symbolic"))
            .filter(|sym| {
                self.root
                    .upgrade()
                    .is_some_and(|r| gtk::IconTheme::for_display(&r.display()).has_icon(sym))
            })
            .unwrap_or_else(|| "bluetooth-symbolic".to_owned());

        let button = gtk::Button::with_label(if connected {
            "Отключить"
        } else if paired {
            "Подключить"
        } else {
            "Создать пару"
        });
        let bt = Rc::downgrade(self);
        let dev = device.clone();
        button.connect_clicked(move |_| {
            let Some(bt) = bt.upgrade() else { return };
            if !bt.busy.get() {
                let method = if flag(Some(&dev), "Connected") {
                    "Disconnect"
                } else if flag(Some(&dev), "Paired") {
                    "Connect"
                } else {
                    "Pair"
                };
                bt.request(&dev, method, None);
            }
        });

        let detail = if connected {
            "Подключено"
        } else if paired {
            "Сопряжено"
        } else {
            "Доступно"
        };
        let row = ui::device_row(&icon_name, &alias, Some(detail), Some(&button));
        if connected {
            row.add_css_class("connected");
            self.list.prepend(&row);
        } else {
            self.list.append(&row);
        }
    }

    fn render(self: &Rc<Self>) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let objects = self
            .manager
            .borrow()
            .as_ref()
            .map(|m| m.objects())
            .unwrap_or_default();

        let mut adapter: Option<gio::DBusProxy> = None;
        for obj in &objects {
            if let Some(iface) = gio::prelude::DBusObjectExt::interface(obj, ADAPTER)
                && let Ok(proxy) = iface.downcast::<gio::DBusProxy>()
            {
                let powered = flag(Some(&proxy), "Powered");
                adapter = Some(proxy);
                if powered {
                    break;
                }
            }
        }

        let adapter_changed = *self.adapter.borrow() != adapter;
        if adapter_changed {
            self.stop_scan();
            *self.adapter.borrow_mut() = adapter.clone();
        }

        let on = flag(adapter.as_ref(), "Powered");
        let scanning = flag(adapter.as_ref(), "Discovering");
        if scanning {
            self.scan_pending.set(false);
        }
        if (!on || (!scanning && !self.scan_pending.get()))
            && !self.busy.get()
            && let Some(id) = self.scan_timeout.borrow_mut().take()
        {
            self.scan_pending.set(false);
            id.remove();
        }
        self.syncing.set(true);
        self.power.set_active(on);
        self.power.set_state(on);
        self.syncing.set(false);

        let busy = self.busy.get();
        self.power.set_sensitive(!busy && adapter.is_some());
        self.scan
            .set_sensitive(!busy && on && !scanning && self.scan_timeout.borrow().is_none());
        self.list.set_sensitive(!busy && on);
        self.status.set_text(if adapter.is_none() {
            "Адаптер не найден"
        } else if !on {
            "Выключено"
        } else if scanning {
            "Поиск устройств…"
        } else {
            "Включено"
        });

        if on && let Some(adapter) = adapter.as_ref() {
            let prefix = format!("{}/", adapter.object_path());
            for obj in &objects {
                if !obj.object_path().starts_with(&prefix) {
                    continue;
                }
                if let Some(iface) = gio::prelude::DBusObjectExt::interface(obj, DEVICE)
                    && let Ok(proxy) = iface.downcast::<gio::DBusProxy>()
                {
                    self.add_device(&proxy);
                }
            }
            if self.list.first_child().is_none() {
                self.list.append(&label(
                    if self.compact {
                        "Нет сопряжённых устройств"
                    } else {
                        "Устройства не найдены"
                    },
                    "plume-muted",
                ));
            }
        }
    }

    fn connect_bus(self: &Rc<Self>) {
        if self.manager.borrow().is_some() || self.connecting.get() {
            return;
        }
        self.connecting.set(true);
        let bt_ready = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let res = gio::DBusObjectManagerClient::new_for_bus_future(
                gio::BusType::System,
                gio::DBusObjectManagerClientFlags::DO_NOT_AUTO_START,
                "org.bluez",
                "/",
            )
            .await;
            let Some(bt_ready) = bt_ready.upgrade() else {
                return;
            };
            bt_ready.connecting.set(false);
            if let Ok(manager) = res {
                let weak_prop = Rc::downgrade(&bt_ready);
                manager.connect_local(
                    "interface-proxy-properties-changed",
                    false,
                    move |values| {
                        let proxy = values.get(2).and_then(|v| v.get::<gio::DBusProxy>().ok())?;
                        let iface = proxy.interface_name();
                        if iface != DEVICE && iface != ADAPTER {
                            return None;
                        }
                        let changes = values.get(3).and_then(|v| v.get::<glib::Variant>().ok());
                        let invalid = values
                            .get(4)
                            .and_then(|v| v.get::<Vec<String>>().ok())
                            .unwrap_or_default();
                        let dict = changes.as_ref().map(|c| glib::VariantDict::new(Some(c)));
                        for prop in ["Alias", "Icon", "Connected", "Paired", "Powered", "Discovering"] {
                            if dict.as_ref().is_some_and(|d| d.contains(prop))
                                || invalid.iter().any(|s| s == prop)
                            {
                                if let Some(bt) = weak_prop.upgrade() {
                                    bt.queue_redraw();
                                }
                                return None;
                            }
                        }
                        None
                    },
                );
                for sig in [
                    "object-added",
                    "object-removed",
                    "interface-added",
                    "interface-removed",
                ] {
                    let weak_sig = Rc::downgrade(&bt_ready);
                    manager.connect_local(sig, false, move |_| {
                        if let Some(bt) = weak_sig.upgrade() {
                            bt.queue_redraw();
                        }
                        None
                    });
                }
                *bt_ready.manager.borrow_mut() = Some(manager);
            }
            bt_ready.render();
        });
    }
}

fn strip_remote_error(err: &mut glib::Error) -> String {
    let raw = err.to_glib_none_mut().0;
    // SAFETY: g_dbus_error_strip_remote_error mutates the message in place.
    unsafe { gio::ffi::g_dbus_error_strip_remote_error(raw) };
    err.message().to_owned()
}

pub fn widget(compact: bool) -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.add_css_class(if compact { "net-section" } else { "ps-card" });

    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 4);
    text.set_hexpand(true);
    text.append(&label(
        if compact { "Bluetooth" } else { "Устройства" },
        "plume-title",
    ));
    let status = label("Проверка…", "plume-muted");
    text.append(&status);
    line.append(&text);

    let scan = ui::icon_button("view-refresh-symbolic", "Найти устройства");
    scan.set_sensitive(false);
    scan.set_visible(!compact);
    line.append(&scan);

    let power = gtk::Switch::new();
    power.set_sensitive(false);
    power.set_valign(gtk::Align::Center);
    power.update_property(&[gtk::accessible::Property::Label("Bluetooth")]);
    line.append(&power);
    root.append(&line);

    let error = label("", "error");
    error.set_wrap(true);
    error.set_wrap_mode(pango::WrapMode::WordChar);
    error.set_max_width_chars(if compact { 32 } else { 60 });
    error.set_visible(false);
    root.append(&error);

    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    root.append(&list);

    let root_weak = glib::WeakRef::new();
    root_weak.set(Some(&root));
    let bt = Rc::new(Bluetooth {
        root: root_weak,
        power: power.clone(),
        status,
        list,
        scan: scan.clone(),
        error,
        manager: RefCell::new(None),
        adapter: RefCell::new(None),
        redraw_id: RefCell::new(None),
        scan_timeout: RefCell::new(None),
        busy: Cell::new(false),
        syncing: Cell::new(false),
        compact,
        starting_scan: Cell::new(false),
        scan_pending: Cell::new(false),
        scan_gen: Cell::new(0),
        connecting: Cell::new(false),
    });

    let weak_unmap = Rc::downgrade(&bt);
    root.connect_unmap(move |_| {
        if let Some(bt) = weak_unmap.upgrade() {
            bt.stop_scan();
        }
    });

    let weak_scan = Rc::downgrade(&bt);
    scan.connect_clicked(move |_| {
        if let Some(bt) = weak_scan.upgrade() {
            if bt.busy.get() || bt.scan_timeout.borrow().is_some() {
                return;
            }
            if let Some(adapter) = bt.adapter.borrow().clone() {
                bt.starting_scan.set(true);
                bt.request(&adapter, "StartDiscovery", None);
            }
        }
    });

    let weak_power = Rc::downgrade(&bt);
    power.connect_state_set(move |_, enabled| {
        let Some(bt) = weak_power.upgrade() else {
            return glib::Propagation::Proceed;
        };
        if bt.syncing.get() {
            return glib::Propagation::Proceed;
        }
        if bt.busy.get() {
            return glib::Propagation::Stop;
        }
        let Some(adapter) = bt.adapter.borrow().clone() else {
            return glib::Propagation::Stop;
        };
        if !enabled {
            bt.stop_scan();
        }
        let args = (ADAPTER, "Powered", glib::Variant::from(enabled)).to_variant();
        bt.request(&adapter, "org.freedesktop.DBus.Properties.Set", Some(&args));
        glib::Propagation::Stop
    });

    let weak_map = Rc::downgrade(&bt);
    root.connect_map(move |_| {
        if let Some(bt) = weak_map.upgrade() {
            bt.connect_bus();
        }
    });
    bt.connect_bus();

    // SAFETY: keeps Bluetooth state alive for `root`'s lifetime; steal on destroy to break cycle.
    unsafe { root.set_data("plume-bluetooth", bt) };
    root.connect_destroy(|w| unsafe {
        let _ = w.steal_data::<Rc<Bluetooth>>("plume-bluetooth");
    });
    root.upcast()
}
