//! Native StatusNotifierWatcher + StatusNotifierItem host over GIO D-Bus.

#![allow(deprecated)]

use gtk::{gdk, gio, glib, prelude::*};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::Path,
    rc::Rc,
};

const WATCHER_NAME: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const WATCHER_IFACE: &str = "org.kde.StatusNotifierWatcher";
const ITEM_IFACE: &str = "org.kde.StatusNotifierItem";
const MENU_IFACE: &str = "com.canonical.dbusmenu";

const WATCHER_XML: &str = r#"
<node>
  <interface name="org.kde.StatusNotifierWatcher">
    <method name="RegisterStatusNotifierItem">
      <arg type="s" name="service" direction="in"/>
    </method>
    <method name="RegisterStatusNotifierHost">
      <arg type="s" name="service" direction="in"/>
    </method>
    <property name="RegisteredStatusNotifierItems" type="as" access="read"/>
    <property name="IsStatusNotifierHostRegistered" type="b" access="read"/>
    <property name="ProtocolVersion" type="i" access="read"/>
    <signal name="StatusNotifierItemRegistered">
      <arg type="s" name="service"/>
    </signal>
    <signal name="StatusNotifierItemUnregistered">
      <arg type="s" name="service"/>
    </signal>
    <signal name="StatusNotifierHostRegistered"/>
  </interface>
</node>
"#;

#[derive(Clone, Debug)]
pub struct TrayItem {
    pub key: String,
    pub bus_name: String,
    pub object_path: String,
    pub title: String,
    pub tooltip: String,
    pub status: String,
    pub icon_name: String,
    pub icon_theme_path: String,
    pub pixmap: Option<(i32, i32, Vec<u8>)>,
    pub menu_path: Option<String>,
    pub item_is_menu: bool,
}

#[derive(Default)]
struct Inner {
    conn: Option<gio::DBusConnection>,
    items: Vec<TrayItem>,
    generation: u64,
    item_subs: HashMap<String, Vec<gio::SignalSubscriptionId>>,
    registered_ids: Vec<String>,
    watchers: Vec<String>,
    own_name_id: Option<gio::OwnerId>,
    watcher_reg_id: Option<gio::RegistrationId>,
    host_name_id: Option<gio::OwnerId>,
    is_watcher_owner: bool,
    on_change: Vec<Box<dyn Fn()>>,
    _watcher_sigs: Vec<gio::SignalSubscriptionId>,
    _owner_sig: Option<gio::SignalSubscriptionId>,
}

pub struct TrayHost {
    inner: RefCell<Inner>,
}

thread_local! {
    static OPEN_POPOVER: RefCell<Option<glib::WeakRef<gtk::Popover>>> =
        const { RefCell::new(None) };
}

fn self_inner_pop_replace(pop: &gtk::Popover) -> Option<gtk::Popover> {
    OPEN_POPOVER.with(|slot| {
        let prev = slot.borrow_mut().take().and_then(|w| w.upgrade());
        *slot.borrow_mut() = Some(pop.downgrade());
        prev
    })
}

impl TrayHost {
    pub fn is_menu_open(&self) -> bool {
        OPEN_POPOVER.with(|slot| {
            slot.borrow()
                .as_ref()
                .and_then(|w| w.upgrade())
                .is_some_and(|p| p.is_visible())
        })
    }
}

fn valid_bus_name(bus: &str) -> bool {
    !bus.is_empty()
        && bus.len() <= 255
        && bus
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':'))
        && (bus.starts_with(':') || bus.contains('.'))
        && !bus.contains("..")
}

fn valid_object_path(path: &str) -> bool {
    if !path.starts_with('/') || path.contains("//") {
        return false;
    }
    if path.len() > 1 && path.ends_with('/') {
        return false;
    }
    path.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_'))
}

fn split_service_and_path(raw: &str, sender: Option<&str>) -> (String, String, String) {
    if raw.starts_with('/') {
        let bus = sender.unwrap_or("").to_owned();
        let key = format!("{bus}{raw}");
        (key, bus, raw.to_owned())
    } else if let Some((bus, path)) = raw.split_once('/') {
        let obj = format!("/{path}");
        let key = format!("{bus}{obj}");
        (key, bus.to_owned(), obj)
    } else {
        let obj = "/StatusNotifierItem".to_owned();
        let key = format!("{raw}{obj}");
        (key, raw.to_owned(), obj)
    }
}

fn argb_be_to_rgba(width: i32, height: i32, data: &[u8]) -> Option<Vec<u8>> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    if data.len() < expected {
        return None;
    }
    let mut out = vec![0u8; expected];
    for (src, dst) in data[..expected].as_chunks::<4>().0.iter().zip(out.as_chunks_mut::<4>().0) {
        dst[0] = src[1]; // R
        dst[1] = src[2]; // G
        dst[2] = src[3]; // B
        dst[3] = src[0]; // A
    }
    Some(out)
}

fn child_at(v: &glib::Variant, idx: usize) -> Option<glib::Variant> {
    (v.is_container() && idx < v.n_children()).then(|| v.child_value(idx))
}

fn unescape_dbusmenu_label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '_' {
            if chars.peek() == Some(&'_') {
                chars.next();
                out.push('_');
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn pick_pixmap(variant: &glib::Variant, target_size: i32) -> Option<(i32, i32, Vec<u8>)> {
    if !variant.is_container() {
        return None;
    }
    let mut best: Option<(i32, i32, Vec<u8>, i32)> = None;
    for i in 0..variant.n_children() {
        let entry = variant.child_value(i);
        let w = child_at(&entry, 0).and_then(|v| v.get::<i32>()).unwrap_or(0);
        let h = child_at(&entry, 1).and_then(|v| v.get::<i32>()).unwrap_or(0);
        if w <= 0 || h <= 0 || w > 512 || h > 512 {
            continue;
        }
        let Some(bytes_var) = child_at(&entry, 2) else {
            continue;
        };
        let expected = (w as usize) * (h as usize) * 4;
        if !bytes_var.is_container() {
            continue;
        }
        let n = bytes_var.n_children();
        if n < expected || n > 512 * 512 * 4 {
            continue;
        }
        let raw: Vec<u8> = bytes_var.get::<Vec<u8>>().unwrap_or_default();
        if raw.len() < expected {
            continue;
        }
        let score = (w.max(h) - target_size).abs();
        if best.as_ref().is_none_or(|b| score < b.3) {
            best = Some((w, h, raw, score));
        }
    }
    let (w, h, raw, _) = best?;
    let rgba = argb_be_to_rgba(w, h, &raw)?;
    Some((w, h, rgba))
}

fn parse_tooltip(variant: &glib::Variant) -> String {
    if variant.is_container() && variant.n_children() >= 3 {
        let title = child_at(variant, 2)
            .and_then(|v| v.get::<String>())
            .unwrap_or_default();
        let desc = child_at(variant, 3)
            .and_then(|v| v.get::<String>())
            .unwrap_or_default();
        if !title.is_empty() && !desc.is_empty() {
            return format!("{title}\n{desc}");
        }
        if !title.is_empty() {
            return title;
        }
        if !desc.is_empty() {
            return desc;
        }
    }
    String::new()
}

fn parse_item_props(
    key: String,
    bus_name: String,
    object_path: String,
    dict: &glib::Variant,
) -> TrayItem {
    let mut item = TrayItem {
        key,
        bus_name,
        object_path,
        title: String::new(),
        tooltip: String::new(),
        status: "Active".to_owned(),
        icon_name: String::new(),
        icon_theme_path: String::new(),
        pixmap: None,
        menu_path: None,
        item_is_menu: false,
    };
    if !dict.is_container() {
        return item;
    }
    for i in 0..dict.n_children() {
        let entry = dict.child_value(i);
        let Some(k) = child_at(&entry, 0).and_then(|v| v.get::<String>()) else {
            continue;
        };
        let Some(raw_v) = child_at(&entry, 1) else {
            continue;
        };
        let v = raw_v.as_variant().unwrap_or(raw_v);
        match k.as_str() {
            "Title" => {
                if let Some(s) = v.get::<String>() {
                    item.title = s.chars().take(512).collect();
                }
            }
            "Status" => {
                if let Some(s) = v.get::<String>() {
                    item.status = s;
                }
            }
            "IconName" => {
                if let Some(s) = v.get::<String>() {
                    item.icon_name = s.chars().take(512).collect();
                }
            }
            "IconThemePath" => {
                if let Some(s) = v.get::<String>() {
                    item.icon_theme_path = s.chars().take(1024).collect();
                }
            }
            "IconPixmap" => {
                item.pixmap = pick_pixmap(&v, 24);
            }
            "ToolTip" => {
                item.tooltip = parse_tooltip(&v).chars().take(512).collect();
            }
            "Menu" => {
                if let Some(p) = v.get::<glib::variant::ObjectPath>() {
                    let s = p.as_str();
                    if !s.is_empty() && s != "/" {
                        item.menu_path = Some(s.to_owned());
                    }
                }
            }
            "ItemIsMenu" => {
                item.item_is_menu = v.get::<bool>().unwrap_or(false);
            }
            _ => {}
        }
    }
    item
}

impl TrayHost {
    pub fn new() -> Rc<Self> {
        let host = Rc::new(Self {
            inner: RefCell::new(Inner::default()),
        });
        if let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
            host.inner.borrow_mut().conn = Some(conn.clone());
            host.setup_watcher(&conn);
            host.setup_owner_watch(&conn);
            host.register_host(&conn);
        }
        host
    }

    pub fn on_change(&self, cb: impl Fn() + 'static) {
        self.inner.borrow_mut().on_change.push(Box::new(cb));
    }

    pub fn items(&self) -> Vec<TrayItem> {
        self.inner
            .borrow()
            .items
            .iter()
            .filter(|it| it.status != "Passive" || !it.icon_name.is_empty() || it.pixmap.is_some())
            .cloned()
            .collect()
    }

    pub fn generation(&self) -> u64 {
        self.inner.borrow().generation
    }

    fn notify_rc(self: &Rc<Self>) {
        {
            let mut inner = self.inner.borrow_mut();
            inner.generation = inner.generation.wrapping_add(1);
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(host) = weak.upgrade() else {
                return;
            };
            // Swap out callbacks temporarily to allow re-entrant `items()` calls.
            let cbs = std::mem::take(&mut host.inner.borrow_mut().on_change);
            for cb in &cbs {
                cb();
            }
            let mut inner = host.inner.borrow_mut();
            let extra = std::mem::take(&mut inner.on_change);
            inner.on_change = cbs;
            inner.on_change.extend(extra);
        });
    }

    fn setup_watcher(self: &Rc<Self>, conn: &gio::DBusConnection) {
        let Ok(node_info) = gio::DBusNodeInfo::for_xml(WATCHER_XML) else {
            return;
        };
        let Some(iface) = node_info.lookup_interface(WATCHER_IFACE) else {
            return;
        };
        let weak = Rc::downgrade(self);
        let weak_prop = Rc::downgrade(self);
        let reg_id = conn
            .register_object(WATCHER_PATH, &iface)
            .method_call(move |connection, sender, _path, _iface, method, params, invocation| {
                let Some(host) = weak.upgrade() else {
                    invocation.return_value(None);
                    return;
                };
                match method {
                    "RegisterStatusNotifierItem" => {
                        let service = child_at(&params, 0)
                            .and_then(|v| v.get::<String>())
                            .unwrap_or_default();
                        let (key, bus, obj) = split_service_and_path(&service, sender);
                        if valid_bus_name(&bus) && valid_object_path(&obj) {
                            let added = {
                                let mut inner = host.inner.borrow_mut();
                                if inner.registered_ids.contains(&key) {
                                    false
                                } else {
                                    inner.registered_ids.push(key.clone());
                                    true
                                }
                            };
                            if added {
                                let _ = connection.emit_signal(
                                    None::<&str>,
                                    WATCHER_PATH,
                                    WATCHER_IFACE,
                                    "StatusNotifierItemRegistered",
                                    Some(&(key.clone(),).to_variant()),
                                );
                                host.track_item(key, bus, obj);
                            }
                        }
                        invocation.return_value(None);
                    }
                    "RegisterStatusNotifierHost" => {
                        let svc = child_at(&params, 0)
                            .and_then(|v| v.get::<String>())
                            .unwrap_or_default();
                        let mut inner = host.inner.borrow_mut();
                        if !inner.watchers.contains(&svc) {
                            inner.watchers.push(svc);
                        }
                        drop(inner);
                        let _ = connection.emit_signal(
                            None::<&str>,
                            WATCHER_PATH,
                            WATCHER_IFACE,
                            "StatusNotifierHostRegistered",
                            None,
                        );
                        invocation.return_value(None);
                    }
                    _ => invocation.return_value(None),
                }
            })
            .property(move |_conn, _sender, _path, _iface, prop| {
                let Some(host) = weak_prop.upgrade() else {
                    return 0i32.to_variant();
                };
                let inner = host.inner.borrow();
                match prop {
                    "RegisteredStatusNotifierItems" => inner.registered_ids.to_variant(),
                    "IsStatusNotifierHostRegistered" => true.to_variant(),
                    "ProtocolVersion" => 0i32.to_variant(),
                    _ => "".to_variant(),
                }
            })
            .build();
        if let Ok(id) = reg_id {
            self.inner.borrow_mut().watcher_reg_id = Some(id);
        }

        let weak_acq = Rc::downgrade(self);
        let weak_lost = Rc::downgrade(self);
        let owner_id = gio::bus_own_name_on_connection(
            conn,
            WATCHER_NAME,
            gio::BusNameOwnerFlags::NONE,
            move |conn, _name| {
                if let Some(host) = weak_acq.upgrade() {
                    let mut inner = host.inner.borrow_mut();
                    inner.is_watcher_owner = true;
                    for old in inner._watcher_sigs.drain(..) {
                        conn.signal_unsubscribe(old);
                    }
                }
            },
            move |conn, _name| {
                // Another watcher already owns the name: subscribe to its signals.
                if let Some(host) = weak_lost.upgrade() {
                    host.inner.borrow_mut().is_watcher_owner = false;
                    host.subscribe_external_watcher(&conn);
                }
            },
        );
        self.inner.borrow_mut().own_name_id = Some(owner_id);
    }

    fn subscribe_external_watcher(self: &Rc<Self>, conn: &gio::DBusConnection) {
        {
            let mut inner = self.inner.borrow_mut();
            for old in inner._watcher_sigs.drain(..) {
                conn.signal_unsubscribe(old);
            }
        }
        let weak_reg = Rc::downgrade(self);
        let s1 = conn.signal_subscribe(
            Some(WATCHER_NAME),
            Some(WATCHER_IFACE),
            Some("StatusNotifierItemRegistered"),
            Some(WATCHER_PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |_, _, _, _, _, params| {
                if let Some(host) = weak_reg.upgrade()
                    && let Some(service) = child_at(params, 0).and_then(|v| v.get::<String>())
                {
                    let (key, bus, obj) = split_service_and_path(&service, None);
                    if !bus.is_empty() {
                        host.track_item(key, bus, obj);
                    }
                }
            },
        );
        let weak_unreg = Rc::downgrade(self);
        let s2 = conn.signal_subscribe(
            Some(WATCHER_NAME),
            Some(WATCHER_IFACE),
            Some("StatusNotifierItemUnregistered"),
            Some(WATCHER_PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |_, _, _, _, _, params| {
                if let Some(host) = weak_unreg.upgrade()
                    && let Some(service) = child_at(params, 0).and_then(|v| v.get::<String>())
                {
                    let (key, _, _) = split_service_and_path(&service, None);
                    host.remove_item(&key);
                }
            },
        );
        let mut inner = self.inner.borrow_mut();
        inner._watcher_sigs.push(s1);
        inner._watcher_sigs.push(s2);
        drop(inner);

        let weak_list = Rc::downgrade(self);
        conn.call(
            Some(WATCHER_NAME),
            WATCHER_PATH,
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&(WATCHER_IFACE, "RegisteredStatusNotifierItems").to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            3000,
            gio::Cancellable::NONE,
            move |res| {
                if let Ok(val) = res
                    && let Some(host) = weak_list.upgrade()
                    && let Some(inner) = child_at(&val, 0).and_then(|v| v.as_variant())
                    && let Some(list) = inner.get::<Vec<String>>()
                {
                    for service in list {
                        let (key, bus, obj) = split_service_and_path(&service, None);
                        if !bus.is_empty() {
                            host.track_item(key, bus, obj);
                        }
                    }
                }
            },
        );
    }

    fn setup_owner_watch(self: &Rc<Self>, conn: &gio::DBusConnection) {
        let weak = Rc::downgrade(self);
        let sig = conn.signal_subscribe(
            Some("org.freedesktop.DBus"),
            Some("org.freedesktop.DBus"),
            Some("NameOwnerChanged"),
            Some("/org/freedesktop/DBus"),
            None,
            gio::DBusSignalFlags::NONE,
            move |conn, _, _, _, _, params| {
                let Some(host) = weak.upgrade() else {
                    return;
                };
                let name = child_at(params, 0)
                    .and_then(|v| v.get::<String>())
                    .unwrap_or_default();
                let new_owner = child_at(params, 2)
                    .and_then(|v| v.get::<String>())
                    .unwrap_or_default();
                if new_owner.is_empty() && !name.is_empty() {
                    let prefix = format!("{name}/");
                    let (removed, is_owner): (Vec<String>, bool) = {
                        let inner = host.inner.borrow();
                        let mut keys = Vec::new();
                        for it in &inner.items {
                            if it.bus_name == name && !keys.contains(&it.key) {
                                keys.push(it.key.clone());
                            }
                        }
                        for k in &inner.registered_ids {
                            if k.starts_with(&prefix) && !keys.contains(k) {
                                keys.push(k.clone());
                            }
                        }
                        for k in inner.item_subs.keys() {
                            if k.starts_with(&prefix) && !keys.contains(k) {
                                keys.push(k.clone());
                            }
                        }
                        (keys, inner.is_watcher_owner)
                    };
                    for key in removed {
                        host.remove_item(&key);
                        if is_owner {
                            let _ = conn.emit_signal(
                                None::<&str>,
                                WATCHER_PATH,
                                WATCHER_IFACE,
                                "StatusNotifierItemUnregistered",
                                Some(&(key,).to_variant()),
                            );
                        }
                    }
                }
            },
        );
        self.inner.borrow_mut()._owner_sig = Some(sig);
    }

    fn register_host(self: &Rc<Self>, conn: &gio::DBusConnection) {
        let host_name = format!("org.kde.StatusNotifierHost-{}", std::process::id());
        let id = gio::bus_own_name_on_connection(
            conn,
            &host_name,
            gio::BusNameOwnerFlags::NONE,
            |_c, _n| {},
            |_c, _n| {},
        );
        self.inner.borrow_mut().host_name_id = Some(id);
        conn.call(
            Some(WATCHER_NAME),
            WATCHER_PATH,
            WATCHER_IFACE,
            "RegisterStatusNotifierHost",
            Some(&(host_name,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            2000,
            gio::Cancellable::NONE,
            |_| {},
        );
    }

    fn track_item(self: &Rc<Self>, key: String, bus: String, obj: String) {
        if !valid_bus_name(&bus) || !valid_object_path(&obj) {
            return;
        }
        let Some(conn) = self.inner.borrow().conn.clone() else {
            return;
        };
        if self.inner.borrow().item_subs.contains_key(&key) {
            self.fetch_item(key, bus, obj);
            return;
        }
        let mut subs = Vec::new();
        for sig in ["NewIcon", "NewTitle", "NewToolTip", "NewStatus"] {
            let weak = Rc::downgrade(self);
            let k = key.clone();
            let b = bus.clone();
            let o = obj.clone();
            let id = conn.signal_subscribe(
                Some(&bus),
                Some(ITEM_IFACE),
                Some(sig),
                Some(&obj),
                None,
                gio::DBusSignalFlags::NONE,
                move |_, _, _, _, _, _| {
                    if let Some(host) = weak.upgrade() {
                        host.fetch_item(k.clone(), b.clone(), o.clone());
                    }
                },
            );
            subs.push(id);
        }
        self.inner.borrow_mut().item_subs.insert(key.clone(), subs);
        self.fetch_item(key, bus, obj);
    }

    fn fetch_item(self: &Rc<Self>, key: String, bus: String, obj: String) {
        let Some(conn) = self.inner.borrow().conn.clone() else {
            return;
        };
        let weak = Rc::downgrade(self);
        let k = key.clone();
        let b = bus.clone();
        let o = obj.clone();
        conn.call(
            Some(&bus),
            &obj,
            "org.freedesktop.DBus.Properties",
            "GetAll",
            Some(&(ITEM_IFACE,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            3000,
            gio::Cancellable::NONE,
            move |res| {
                let Some(host) = weak.upgrade() else {
                    return;
                };
                let Ok(reply) = res else {
                    return;
                };
                let Some(dict) = child_at(&reply, 0) else {
                    return;
                };
                let item = parse_item_props(k.clone(), b, o, &dict);
                let updated = {
                    let mut inner = host.inner.borrow_mut();
                    if !inner.item_subs.contains_key(&k) {
                        false
                    } else if let Some(existing) = inner.items.iter_mut().find(|it| it.key == k) {
                        *existing = item;
                        true
                    } else {
                        inner.items.push(item);
                        true
                    }
                };
                if updated {
                    host.notify_rc();
                }
            },
        );
    }

    fn remove_item(self: &Rc<Self>, key: &str) {
        let mut inner = self.inner.borrow_mut();
        inner.registered_ids.retain(|k| k != key);
        inner.items.retain(|it| it.key != key);
        if let Some(subs) = inner.item_subs.remove(key)
            && let Some(ref conn) = inner.conn
        {
            for id in subs {
                conn.signal_unsubscribe(id);
            }
        }
        drop(inner);
        self.notify_rc();
    }

    pub fn activate(self: &Rc<Self>, item: &TrayItem, anchor: &gtk::Widget, x: i32, y: i32) {
        if item.item_is_menu {
            self.context_menu(item, anchor, x, y);
        } else {
            self.call_item(item, "Activate", Some(&(x, y).to_variant()));
        }
    }

    pub fn secondary_activate(&self, item: &TrayItem, x: i32, y: i32) {
        self.call_item(item, "SecondaryActivate", Some(&(x, y).to_variant()));
    }

    pub fn context_menu(self: &Rc<Self>, item: &TrayItem, anchor: &gtk::Widget, x: i32, y: i32) {
        if let Some(ref menu_path) = item.menu_path {
            self.open_dbus_menu(item, menu_path, anchor, x, y);
        } else {
            self.call_item(item, "ContextMenu", Some(&(x, y).to_variant()));
        }
    }

    fn call_item(&self, item: &TrayItem, method: &str, params: Option<&glib::Variant>) {
        let Some(conn) = self.inner.borrow().conn.clone() else {
            return;
        };
        conn.call(
            Some(&item.bus_name),
            &item.object_path,
            ITEM_IFACE,
            method,
            params,
            None,
            gio::DBusCallFlags::NONE,
            2000,
            gio::Cancellable::NONE,
            |_| {},
        );
    }

    fn open_dbus_menu(
        self: &Rc<Self>,
        item: &TrayItem,
        menu_path: &str,
        anchor: &gtk::Widget,
        x: i32,
        y: i32,
    ) {
        let Some(conn) = self.inner.borrow().conn.clone() else {
            return;
        };
        let host_c = Rc::downgrade(self);
        let bus = item.bus_name.clone();
        let path = menu_path.to_owned();
        let bus_pre = bus.clone();
        let path_pre = path.clone();
        let anchor_weak = anchor.downgrade();
        let fallback_item = item.clone();
        let conn_next = conn.clone();
        // Notify the app before reading the layout so dynamic menus (Electron, Telegram, etc.)
        // populate their items; proceed to GetLayout even if AboutToShow is unsupported.
        conn.call(
            Some(&bus_pre),
            &path_pre,
            MENU_IFACE,
            "AboutToShow",
            Some(&(0i32,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            1000,
            gio::Cancellable::NONE,
            move |_| {
                let bus_call = bus.clone();
                let path_call = path.clone();
                let conn_click = conn_next.clone();
                conn_next.call(
                    Some(&bus_call),
                    &path_call,
                    MENU_IFACE,
                    "GetLayout",
                    Some(&(0i32, -1i32, Vec::<String>::new()).to_variant()),
                    None,
                    gio::DBusCallFlags::NONE,
                    2500,
                    gio::Cancellable::NONE,
                    move |res| {
                        let Some(anchor) = anchor_weak.upgrade() else {
                            return;
                        };
                        if !anchor.is_mapped() {
                            return;
                        }
                        let Ok(val) = res else {
                            conn_click.call(
                                Some(&fallback_item.bus_name),
                                &fallback_item.object_path,
                                ITEM_IFACE,
                                "ContextMenu",
                                Some(&(x, y).to_variant()),
                                None,
                                gio::DBusCallFlags::NONE,
                                2000,
                                gio::Cancellable::NONE,
                                |_| {},
                            );
                            return;
                        };
                        let call_fallback = || {
                            conn_click.call(
                                Some(&fallback_item.bus_name),
                                &fallback_item.object_path,
                                ITEM_IFACE,
                                "ContextMenu",
                                Some(&(x, y).to_variant()),
                                None,
                                gio::DBusCallFlags::NONE,
                                2000,
                                gio::Cancellable::NONE,
                                |_| {},
                            );
                        };
                        let Some(root_node) = child_at(&val, 1) else {
                            call_fallback();
                            return;
                        };
                        let Some(children) = child_at(&root_node, 2) else {
                            call_fallback();
                            return;
                        };
                        let pop = gtk::Popover::new();
                        pop.add_css_class("dock-menu");
                        pop.set_has_arrow(false);
                        let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
                        let mut added = 0;
                        if children.is_container() {
                            for i in 0..children.n_children().min(200) {
                                let raw_node = children.child_value(i);
                                let node = raw_node.as_variant().unwrap_or(raw_node);
                                let item_id = child_at(&node, 0)
                                    .and_then(|v| v.get::<i32>())
                                    .unwrap_or(-1);
                                let Some(props) = child_at(&node, 1) else {
                                    continue;
                                };
                                let mut label = String::new();
                                let mut visible = true;
                                let mut enabled = true;
                                let mut is_sep = false;
                                if props.is_container() {
                                    for j in 0..props.n_children() {
                                        let kv = props.child_value(j);
                                        let key = child_at(&kv, 0)
                                            .and_then(|v| v.get::<String>())
                                            .unwrap_or_default();
                                        let Some(raw_vv) = child_at(&kv, 1) else {
                                            continue;
                                        };
                                        let vv = raw_vv.as_variant().unwrap_or(raw_vv);
                                        match key.as_str() {
                                            "label" => {
                                                label = unescape_dbusmenu_label(
                                                    &vv.get::<String>().unwrap_or_default(),
                                                )
                                                .chars()
                                                .take(128)
                                                .collect();
                                            }
                                            "visible" => visible = vv.get::<bool>().unwrap_or(true),
                                            "enabled" => enabled = vv.get::<bool>().unwrap_or(true),
                                            "type" => {
                                                is_sep =
                                                    vv.get::<String>().as_deref() == Some("separator")
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                                if !visible {
                                    continue;
                                }
                                if is_sep {
                                    list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
                                    continue;
                                }
                                if label.is_empty() {
                                    continue;
                                }
                                let btn = gtk::Button::with_label(&label);
                                btn.add_css_class("plume-action");
                                btn.set_sensitive(enabled);
                                if let Some(lbl) = btn.child().and_downcast::<gtk::Label>() {
                                    lbl.set_xalign(0.0);
                                }
                                let c = conn_click.clone();
                                let b = bus.clone();
                                let p = path.clone();
                                let pop_w = pop.downgrade();
                                btn.connect_clicked(move |_| {
                                    if let Some(pop) = pop_w.upgrade() {
                                        pop.popdown();
                                    }
                                    let ts = (glib::monotonic_time() / 1000) as u32;
                                    let empty = 0i32.to_variant();
                                    c.call(
                                        Some(&b),
                                        &p,
                                        MENU_IFACE,
                                        "Event",
                                        Some(&(item_id, "clicked", empty, ts).to_variant()),
                                        None,
                                        gio::DBusCallFlags::NONE,
                                        2000,
                                        gio::Cancellable::NONE,
                                        |_| {},
                                    );
                                });
                                list.append(&btn);
                                added += 1;
                            }
                        }
                        if added == 0 {
                            conn_click.call(
                                Some(&fallback_item.bus_name),
                                &fallback_item.object_path,
                                ITEM_IFACE,
                                "ContextMenu",
                                Some(&(x, y).to_variant()),
                                None,
                                gio::DBusCallFlags::NONE,
                                2000,
                                gio::Cancellable::NONE,
                                |_| {},
                            );
                            return;
                        }
                        if let Some(prev) = self_inner_pop_replace(&pop) {
                            prev.popdown();
                            if prev.parent().is_some() {
                                prev.unparent();
                            }
                        }
                        pop.set_child(Some(&list));
                        pop.set_parent(&anchor);
                        let pop_destroy = pop.downgrade();
                        let destroy_id: Rc<RefCell<Option<glib::SignalHandlerId>>> =
                            Rc::new(RefCell::new(None));
                        let id = anchor.connect_destroy(move |_| {
                            if let Some(p) = pop_destroy.upgrade() {
                                p.popdown();
                                if p.parent().is_some() {
                                    p.unparent();
                                }
                            }
                        });
                        *destroy_id.borrow_mut() = Some(id);
                        let anchor_closed = anchor.downgrade();
                        let host_closed = host_c.clone();
                        pop.connect_closed(move |p| {
                            if let (Some(a), Some(id)) =
                                (anchor_closed.upgrade(), destroy_id.borrow_mut().take())
                            {
                                a.disconnect(id);
                            }
                            if p.parent().is_some() {
                                p.unparent();
                            }
                            if let Some(h) = host_closed.upgrade() {
                                h.notify_rc();
                            }
                        });
                        pop.popup();
                    },
                );
            },
        );
    }
}

impl Drop for TrayHost {
    fn drop(&mut self) {
        let mut inner = self.inner.borrow_mut();
        if let Some(conn) = inner.conn.take() {
            for id in inner._watcher_sigs.drain(..) {
                conn.signal_unsubscribe(id);
            }
            if let Some(id) = inner._owner_sig.take() {
                conn.signal_unsubscribe(id);
            }
            for (_, subs) in inner.item_subs.drain() {
                for id in subs {
                    conn.signal_unsubscribe(id);
                }
            }
            if let Some(id) = inner.watcher_reg_id.take() {
                let _ = conn.unregister_object(id);
            }
        }
        if let Some(id) = inner.own_name_id.take() {
            gio::bus_unown_name(id);
        }
        if let Some(id) = inner.host_name_id.take() {
            gio::bus_unown_name(id);
        }
    }
}

pub fn item_image(item: &TrayItem, size: i32) -> gtk::Image {
    if let Some((w, h, ref rgba)) = item.pixmap {
        let bytes = glib::Bytes::from(rgba);
        let tex = gdk::MemoryTexture::new(
            w,
            h,
            gdk::MemoryFormat::R8g8b8a8,
            &bytes,
            (w as usize) * 4,
        );
        let img = gtk::Image::from_paintable(Some(&tex));
        img.set_pixel_size(size);
        return img;
    }
    if !item.icon_name.is_empty() {
        if !item.icon_theme_path.is_empty()
            && Path::new(&item.icon_theme_path).is_absolute()
            && Path::new(&item.icon_theme_path).is_dir()
            && let Some(display) = gdk::Display::default()
        {
            let theme = gtk::IconTheme::for_display(&display);
            let theme_path = Path::new(&item.icon_theme_path);
            let current_paths = theme.search_path();
            if current_paths.len() < 64 && !current_paths.iter().any(|p| p == theme_path) {
                theme.add_search_path(theme_path);
            }
            if theme.has_icon(&item.icon_name) {
                let img = gtk::Image::from_icon_name(&item.icon_name);
                img.set_pixel_size(size);
                return img;
            }
        }
        if item.icon_name.starts_with('/')
            && std::fs::metadata(&item.icon_name)
                .is_ok_and(|m| m.is_file() && m.len() <= 16 * 1024 * 1024)
            && let Some(tex) = plume::thumbnail_texture(&item.icon_name, size)
        {
            let img = gtk::Image::from_paintable(Some(&tex));
            img.set_pixel_size(size);
            return img;
        }
        let img = gtk::Image::from_icon_name(&item.icon_name);
        img.set_pixel_size(size);
        return img;
    }
    let img = gtk::Image::from_icon_name("application-x-executable-symbolic");
    img.set_pixel_size(size);
    img
}
