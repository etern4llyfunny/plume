//! NetworkManager GTK4 widget (pure Rust replacement for `plume-network.c`).

use crate::{label, ui};
use gtk::{
    gio,
    glib::{self, translate::*},
    pango,
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    ffi::{CStr, CString, c_char, c_int, c_void},
    ptr,
    rc::Rc,
    time::Duration,
};

const NM_DBUS_PATH: &CStr = c"/org/freedesktop/NetworkManager";
const NM_DBUS_INTERFACE: &CStr = c"org.freedesktop.NetworkManager";

const NM_802_11_AP_FLAGS_PRIVACY: u32 = 1;
const NM_802_11_AP_SEC_KEY_MGMT_PSK: u32 = 256;
const NM_802_11_AP_SEC_KEY_MGMT_802_1X: u32 = 512;
const NM_802_11_AP_SEC_KEY_MGMT_SAE: u32 = 1024;
const NM_802_11_AP_SEC_KEY_MGMT_OWE: u32 = 2048;
const NM_802_11_AP_SEC_KEY_MGMT_OWE_TM: u32 = 4096;
const NM_802_11_AP_SEC_KEY_MGMT_EAP_SUITE_B_192: u32 = 8192;

const NM_DEVICE_STATE_UNKNOWN: i32 = 0;
const NM_DEVICE_STATE_DISCONNECTED: i32 = 30;
const NM_DEVICE_STATE_ACTIVATED: i32 = 100;
const NM_DEVICE_STATE_FAILED: i32 = 120;

type GObject = glib::gobject_ffi::GObject;
type GAsyncResult = gio::ffi::GAsyncResult;
type GAsyncReadyCallback = gio::ffi::GAsyncReadyCallback;
type GCancellable = gio::ffi::GCancellable;
type GError = glib::ffi::GError;
type GPtrArray = glib::ffi::GPtrArray;
type GBytes = glib::ffi::GBytes;
type GVariant = glib::ffi::GVariant;
type GType = glib::ffi::GType;

unsafe extern "C" {
    fn nm_client_new_async(
        cancellable: *mut GCancellable,
        callback: GAsyncReadyCallback,
        user_data: *mut c_void,
    );
    fn nm_client_new_finish(
        result: *mut GAsyncResult,
        error: *mut *mut GError,
    ) -> *mut GObject;
    fn nm_client_get_nm_running(client: *mut GObject) -> glib::ffi::gboolean;
    fn nm_client_get_devices(client: *mut GObject) -> *const GPtrArray;
    fn nm_client_wireless_get_enabled(client: *mut GObject) -> glib::ffi::gboolean;
    fn nm_client_wireless_hardware_get_enabled(client: *mut GObject) -> glib::ffi::gboolean;
    fn nm_client_dbus_set_property(
        client: *mut GObject,
        object_path: *const c_char,
        interface_name: *const c_char,
        property_name: *const c_char,
        value: *mut GVariant,
        timeout_msec: c_int,
        cancellable: *mut GCancellable,
        callback: GAsyncReadyCallback,
        user_data: *mut c_void,
    );
    fn nm_client_dbus_set_property_finish(
        client: *mut GObject,
        result: *mut GAsyncResult,
        error: *mut *mut GError,
    ) -> glib::ffi::gboolean;
    fn nm_client_activate_connection_async(
        client: *mut GObject,
        connection: *mut GObject,
        device: *mut GObject,
        specific_object: *const c_char,
        cancellable: *mut GCancellable,
        callback: GAsyncReadyCallback,
        user_data: *mut c_void,
    );
    fn nm_client_activate_connection_finish(
        client: *mut GObject,
        result: *mut GAsyncResult,
        error: *mut *mut GError,
    ) -> *mut GObject;
    fn nm_client_add_and_activate_connection_async(
        client: *mut GObject,
        partial: *mut GObject,
        device: *mut GObject,
        specific_object: *const c_char,
        cancellable: *mut GCancellable,
        callback: GAsyncReadyCallback,
        user_data: *mut c_void,
    );
    fn nm_client_add_and_activate_connection_finish(
        client: *mut GObject,
        result: *mut GAsyncResult,
        error: *mut *mut GError,
    ) -> *mut GObject;
    fn nm_client_deactivate_connection_async(
        client: *mut GObject,
        active: *mut GObject,
        cancellable: *mut GCancellable,
        callback: GAsyncReadyCallback,
        user_data: *mut c_void,
    );
    fn nm_client_deactivate_connection_finish(
        client: *mut GObject,
        result: *mut GAsyncResult,
        error: *mut *mut GError,
    ) -> glib::ffi::gboolean;

    fn nm_device_wifi_get_type() -> GType;
    fn nm_device_ethernet_get_type() -> GType;
    fn nm_device_get_iface(device: *mut GObject) -> *const c_char;
    fn nm_device_get_state(device: *mut GObject) -> c_int;
    fn nm_device_get_active_connection(device: *mut GObject) -> *mut GObject;
    fn nm_device_get_available_connections(device: *mut GObject) -> *const GPtrArray;
    fn nm_device_get_ip4_config(device: *mut GObject) -> *mut GObject;
    fn nm_device_get_ip6_config(device: *mut GObject) -> *mut GObject;
    fn nm_device_wifi_get_active_access_point(device: *mut GObject) -> *mut GObject;
    fn nm_device_wifi_get_access_points(device: *mut GObject) -> *const GPtrArray;
    fn nm_device_wifi_request_scan_async(
        device: *mut GObject,
        cancellable: *mut GCancellable,
        callback: GAsyncReadyCallback,
        user_data: *mut c_void,
    );
    fn nm_device_wifi_request_scan_finish(
        device: *mut GObject,
        result: *mut GAsyncResult,
        error: *mut *mut GError,
    ) -> glib::ffi::gboolean;

    fn nm_object_get_path(object: *mut GObject) -> *const c_char;
    fn nm_active_connection_get_id(connection: *mut GObject) -> *const c_char;
    fn nm_ip_config_get_addresses(config: *mut GObject) -> *const GPtrArray;
    fn nm_ip_address_get_address(address: *mut c_void) -> *const c_char;

    fn nm_access_point_get_ssid(ap: *mut GObject) -> *mut GBytes;
    fn nm_access_point_get_strength(ap: *mut GObject) -> u8;
    fn nm_access_point_get_flags(ap: *mut GObject) -> u32;
    fn nm_access_point_get_wpa_flags(ap: *mut GObject) -> u32;
    fn nm_access_point_get_rsn_flags(ap: *mut GObject) -> u32;
    fn nm_access_point_connection_valid(
        ap: *mut GObject,
        connection: *mut GObject,
    ) -> glib::ffi::gboolean;

    fn nm_utils_ssid_to_utf8(ssid: *const u8, len: usize) -> *mut c_char;
    fn nm_utils_wpa_psk_valid(psk: *const c_char) -> glib::ffi::gboolean;

    fn nm_simple_connection_new() -> *mut GObject;
    fn nm_setting_wireless_new() -> *mut GObject;
    fn nm_setting_wireless_security_new() -> *mut GObject;
    fn nm_connection_add_setting(connection: *mut GObject, setting: *mut GObject);
}

#[derive(Clone)]
struct Obj(glib::Object);

impl Obj {
    unsafe fn from_none(ptr: *mut GObject) -> Option<Self> {
        if ptr.is_null() {
            None
        } else {
            Some(Self(unsafe { from_glib_none(ptr) }))
        }
    }

    unsafe fn from_full(ptr: *mut GObject) -> Option<Self> {
        if ptr.is_null() {
            None
        } else {
            Some(Self(unsafe { from_glib_full(ptr) }))
        }
    }

    fn ptr(&self) -> *mut GObject {
        self.0.as_ptr()
    }
}

impl PartialEq for Obj {
    fn eq(&self, other: &Self) -> bool {
        self.ptr() == other.ptr()
    }
}

unsafe fn ptr_array_objs(arr: *const GPtrArray) -> Vec<Obj> {
    if arr.is_null() {
        return Vec::new();
    }
    let len = unsafe { (*arr).len as usize };
    let pdata = unsafe { (*arr).pdata as *const *mut GObject };
    if pdata.is_null() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        if let Some(obj) = unsafe { Obj::from_none(*pdata.add(i)) } {
            out.push(obj);
        }
    }
    out
}

fn is_type(obj: &Obj, gtype: GType) -> bool {
    unsafe {
        glib::gobject_ffi::g_type_check_instance_is_a(obj.ptr().cast(), gtype) != 0
    }
}

fn network_name(ap: &Obj) -> Option<String> {
    let ssid = unsafe { nm_access_point_get_ssid(ap.ptr()) };
    if ssid.is_null() {
        return None;
    }
    let mut size = 0usize;
    let bytes = unsafe { glib::ffi::g_bytes_get_data(ssid, &mut size) };
    if bytes.is_null() || size == 0 {
        return None;
    }
    let raw = unsafe { nm_utils_ssid_to_utf8(bytes.cast(), size) };
    if raw.is_null() {
        return None;
    }
    let name: String = unsafe { from_glib_full(raw) };
    let clean: String = name
        .chars()
        .map(|c| if matches!(c, '\r' | '\n' | '\t') { ' ' } else { c })
        .collect();
    (!clean.is_empty()).then_some(clean)
}

fn security_label(ap: &Obj) -> &'static str {
    let rsn = unsafe { nm_access_point_get_rsn_flags(ap.ptr()) };
    let wpa = unsafe { nm_access_point_get_wpa_flags(ap.ptr()) };
    let flags = rsn | wpa;
    if flags & (NM_802_11_AP_SEC_KEY_MGMT_802_1X | NM_802_11_AP_SEC_KEY_MGMT_EAP_SUITE_B_192) != 0 {
        return "Корпоративная";
    }
    if flags & NM_802_11_AP_SEC_KEY_MGMT_SAE != 0 {
        return "WPA3";
    }
    if flags & NM_802_11_AP_SEC_KEY_MGMT_PSK != 0 {
        return if rsn != 0 { "WPA2" } else { "WPA" };
    }
    if flags & (NM_802_11_AP_SEC_KEY_MGMT_OWE | NM_802_11_AP_SEC_KEY_MGMT_OWE_TM) != 0 {
        return "OWE";
    }
    if unsafe { nm_access_point_get_flags(ap.ptr()) } & NM_802_11_AP_FLAGS_PRIVACY != 0 {
        "Защищённая"
    } else {
        "Открытая"
    }
}

struct Network {
    root: glib::WeakRef<gtk::Box>,
    list: gtk::Box,
    power: Option<gtk::Switch>,
    refresh: gtk::Button,
    status: gtk::Label,
    error: gtk::Label,
    prompt: Option<gtk::Box>,
    password: Option<gtk::PasswordEntry>,
    prompt_label: Option<gtk::Label>,
    client: RefCell<Option<Obj>>,
    adapter: RefCell<Option<Obj>>,
    adapter_signals: RefCell<Vec<glib::SignalHandlerId>>,
    device_signals: RefCell<Vec<(Obj, Vec<glib::SignalHandlerId>)>>,
    pending: RefCell<Option<Obj>>,
    wireless: bool,
    compact: bool,
    busy: Cell<bool>,
    syncing: Cell<bool>,
    refresh_id: RefCell<Option<glib::SourceId>>,
}

impl Drop for Network {
    fn drop(&mut self) {
        if let Some(id) = self.refresh_id.borrow_mut().take() {
            id.remove();
        }
        for (obj, ids) in self.device_signals.borrow_mut().drain(..) {
            for id in ids {
                obj.0.disconnect(id);
            }
        }
    }
}

impl Network {
    fn set_message(&self, text: Option<&str>) {
        self.error.set_text(text.unwrap_or(""));
        self.error
            .set_visible(text.is_some_and(|s| !s.is_empty()));
    }

    fn set_busy(&self, pending: bool) {
        self.busy.set(pending);
        self.list.set_sensitive(!pending);
        self.refresh.set_sensitive(!pending);
        if let Some(power) = self.power.as_ref() {
            power.set_sensitive(!pending);
        }
        if pending {
            self.set_message(None);
        }
    }

    fn queue_render(self: &Rc<Self>) {
        if self.refresh_id.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(120), move || {
            if let Some(net) = weak.upgrade() {
                net.refresh_id.borrow_mut().take();
                net.render();
            }
        });
        *self.refresh_id.borrow_mut() = Some(id);
    }

    fn watch_obj(self: &Rc<Self>, obj: &Obj, prop: &str) -> glib::SignalHandlerId {
        let weak = Rc::downgrade(self);
        obj.0.connect_notify_local(Some(prop), move |_, _| {
            if let Some(net) = weak.upgrade() {
                net.queue_render();
            }
        })
    }

    fn finish(self: &Rc<Self>, error: Option<glib::Error>) {
        self.set_busy(false);
        if self.root.upgrade().is_some_and(|r| r.root().is_some()) {
            self.render();
            if let Some(err) = error {
                self.set_message(Some(err.message()));
            }
        }
    }

    fn close_prompt(&self) {
        if let Some(p) = self.prompt.as_ref() {
            p.set_visible(false);
        }
        if let Some(pw) = self.password.as_ref() {
            pw.set_text("");
        }
        self.pending.borrow_mut().take();
    }

    fn profile(&self, ap: &Obj) -> Option<Obj> {
        let adapter = self.adapter.borrow();
        let adapter = adapter.as_ref()?;
        let profiles = unsafe { ptr_array_objs(nm_device_get_available_connections(adapter.ptr())) };
        profiles
            .into_iter()
            .find(|c| unsafe { nm_access_point_connection_valid(ap.ptr(), c.ptr()) != 0 })
    }

    fn disconnect_button(self: &Rc<Self>, active: Option<Obj>) -> Option<gtk::Button> {
        let active = active?;
        let button = gtk::Button::with_label("Отключить");
        let net = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            let Some(net) = net.upgrade() else { return };
            if net.busy.get() {
                return;
            }
            let Some(client) = net.client.borrow().clone() else {
                return;
            };
            net.set_busy(true);
            let ctx = Box::into_raw(Box::new(net.clone())).cast();
            unsafe {
                nm_client_deactivate_connection_async(
                    client.ptr(),
                    active.ptr(),
                    ptr::null_mut(),
                    Some(deactivated_cb),
                    ctx,
                );
            }
        });
        Some(button)
    }

    fn connect_network(self: &Rc<Self>, ap: &Obj, password: Option<&str>) {
        let Some(adapter) = self.adapter.borrow().clone() else {
            return;
        };
        let Some(client) = self.client.borrow().clone() else {
            return;
        };
        if self.busy.get() {
            return;
        }
        if password.is_none() {
            self.close_prompt();
        }
        let aps = unsafe { ptr_array_objs(nm_device_wifi_get_access_points(adapter.ptr())) };
        if !aps.iter().any(|item| item == ap) {
            self.set_message(Some("Сеть больше не видна. Обновите список."));
            return;
        }
        let path = unsafe { nm_object_get_path(ap.ptr()) };
        if let Some(saved) = self.profile(ap) {
            self.set_busy(true);
            let ctx = Box::into_raw(Box::new(self.clone())).cast();
            unsafe {
                nm_client_activate_connection_async(
                    client.ptr(),
                    saved.ptr(),
                    adapter.ptr(),
                    path,
                    ptr::null_mut(),
                    Some(activated_cb),
                    ctx,
                );
            }
            return;
        }

        let flags = unsafe {
            nm_access_point_get_rsn_flags(ap.ptr()) | nm_access_point_get_wpa_flags(ap.ptr())
        };
        let enterprise = (flags
            & (NM_802_11_AP_SEC_KEY_MGMT_802_1X | NM_802_11_AP_SEC_KEY_MGMT_EAP_SUITE_B_192))
            != 0;
        let personal = !enterprise
            && (flags & (NM_802_11_AP_SEC_KEY_MGMT_PSK | NM_802_11_AP_SEC_KEY_MGMT_SAE)) != 0;
        let owe = !enterprise
            && (flags & (NM_802_11_AP_SEC_KEY_MGMT_OWE | NM_802_11_AP_SEC_KEY_MGMT_OWE_TM)) != 0;
        let privacy = unsafe { nm_access_point_get_flags(ap.ptr()) } & NM_802_11_AP_FLAGS_PRIVACY != 0;
        if !personal && !owe && (flags != 0 || privacy) {
            self.set_message(Some(
                "Для этой сети нужен профиль. Настройте его в редакторе подключений.",
            ));
            return;
        }
        let Some(name) = network_name(ap) else { return };
        if personal && password.is_none() {
            *self.pending.borrow_mut() = Some(ap.clone());
            if let Some(lbl) = self.prompt_label.as_ref() {
                lbl.set_text(&format!("Пароль для «{name}»"));
            }
            if let Some(p) = self.prompt.as_ref() {
                p.set_visible(true);
            }
            if let Some(pw) = self.password.as_ref() {
                pw.grab_focus();
            }
            self.set_message(None);
            return;
        }

        unsafe {
            let connection = nm_simple_connection_new();
            let wireless = nm_setting_wireless_new();
            let ssid = nm_access_point_get_ssid(ap.ptr());
            if ssid.is_null() {
                glib::gobject_ffi::g_object_unref(connection);
                return;
            }
            let wireless_obj: glib::Object = from_glib_none(wireless);
            let ssid_bytes: glib::Bytes = from_glib_none(ssid);
            wireless_obj.set_property("ssid", ssid_bytes);
            nm_connection_add_setting(connection, wireless);

            if personal || owe {
                let security = nm_setting_wireless_security_new();
                let security_obj: glib::Object = from_glib_none(security);
                let has_psk = (flags & NM_802_11_AP_SEC_KEY_MGMT_PSK) != 0;
                let has_sae = (flags & NM_802_11_AP_SEC_KEY_MGMT_SAE) != 0;
                let raw_hex_psk = password.is_some_and(|pw| {
                    pw.len() == 64 && pw.bytes().all(|b| b.is_ascii_hexdigit())
                });
                let method = if has_sae && !(has_psk && raw_hex_psk) {
                    "sae"
                } else if personal {
                    "wpa-psk"
                } else {
                    "owe"
                };
                security_obj.set_property("key-mgmt", method);
                if let Some(pw) = password
                    && personal
                {
                    security_obj.set_property("psk", pw);
                }
                nm_connection_add_setting(connection, security);
            }
            self.set_busy(true);
            let ctx = Box::into_raw(Box::new(self.clone())).cast();
            nm_client_add_and_activate_connection_async(
                client.ptr(),
                connection,
                adapter.ptr(),
                path,
                ptr::null_mut(),
                Some(added_cb),
                ctx,
            );
            glib::gobject_ffi::g_object_unref(connection);
        }
    }

    fn submit_password(self: &Rc<Self>) {
        if self.busy.get() {
            return;
        }
        let Some(ap) = self.pending.borrow().clone() else {
            return;
        };
        let Some(pw_entry) = self.password.as_ref() else {
            return;
        };
        let password = pw_entry.text();
        let flags = unsafe {
            nm_access_point_get_rsn_flags(ap.ptr()) | nm_access_point_get_wpa_flags(ap.ptr())
        };
        let is_sae = (flags & NM_802_11_AP_SEC_KEY_MGMT_SAE) != 0;
        let psk_ok = CString::new(password.as_str())
            .is_ok_and(|c| unsafe { nm_utils_wpa_psk_valid(c.as_ptr()) != 0 });
        if password.is_empty() || (!is_sae && !psk_ok) {
            self.set_message(Some("Проверьте длину пароля Wi-Fi."));
            pw_entry.grab_focus();
            return;
        }
        self.connect_network(&ap, Some(password.as_str()));
        self.close_prompt();
    }

    fn list_aps(self: &Rc<Self>, adapter: &Obj) {
        let active = unsafe { Obj::from_none(nm_device_wifi_get_active_access_point(adapter.ptr())) };
        let mut ordered =
            unsafe { ptr_array_objs(nm_device_wifi_get_access_points(adapter.ptr())) };
        ordered.sort_by(|left, right| {
            if left == right {
                return std::cmp::Ordering::Equal;
            }
            if active.as_ref() == Some(left) {
                return std::cmp::Ordering::Less;
            }
            if active.as_ref() == Some(right) {
                return std::cmp::Ordering::Greater;
            }
            let ls = unsafe { nm_access_point_get_strength(left.ptr()) };
            let rs = unsafe { nm_access_point_get_strength(right.ptr()) };
            rs.cmp(&ls)
        });

        let mut seen = HashSet::new();
        for ap in ordered {
            let Some(name) = network_name(&ap) else {
                continue;
            };
            let security = security_label(&ap);
            if !seen.insert(format!("{name}\n{security}")) {
                continue;
            }
            let strength = unsafe { nm_access_point_get_strength(ap.ptr()) };
            let icon = if strength >= 75 {
                "network-wireless-signal-excellent-symbolic"
            } else if strength >= 50 {
                "network-wireless-signal-good-symbolic"
            } else if strength >= 25 {
                "network-wireless-signal-ok-symbolic"
            } else {
                "network-wireless-signal-weak-symbolic"
            };
            let is_active = active.as_ref() == Some(&ap);
            let state = if is_active {
                "Подключено"
            } else if self.profile(&ap).is_some() {
                "Сохранено"
            } else {
                security
            };
            let detail = format!("{state} · {strength} %");
            let action = if is_active {
                let active_conn =
                    unsafe { Obj::from_none(nm_device_get_active_connection(adapter.ptr())) };
                self.disconnect_button(active_conn)
            } else {
                let btn = gtk::Button::with_label("Подключить");
                let net = Rc::downgrade(self);
                let ap_c = ap.clone();
                btn.connect_clicked(move |_| {
                    if let Some(net) = net.upgrade() {
                        net.connect_network(&ap_c, None);
                    }
                });
                Some(btn)
            };
            let row = ui::device_row(icon, &name, Some(&detail), action.as_ref());
            if is_active {
                row.add_css_class("connected");
            }
            self.list.append(&row);
            if self.compact && seen.len() == 4 {
                break;
            }
        }
        if self.list.first_child().is_none() {
            self.list.append(&label("Сети не найдены", "plume-muted"));
        }
    }

    fn render_wifi(self: &Rc<Self>, running: bool) {
        let wifi_type = unsafe { nm_device_wifi_get_type() };
        let devices = if running {
            self.client
                .borrow()
                .as_ref()
                .map(|c| unsafe { ptr_array_objs(nm_client_get_devices(c.ptr())) })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut adapter: Option<Obj> = None;
        for dev in devices {
            if !is_type(&dev, wifi_type) {
                continue;
            }
            let has_ap = unsafe { !nm_device_wifi_get_active_access_point(dev.ptr()).is_null() };
            if adapter.is_none() || has_ap {
                adapter = Some(dev);
            }
        }

        if *self.adapter.borrow() != adapter {
            if let Some(old) = self.adapter.borrow().as_ref() {
                for id in self.adapter_signals.borrow_mut().drain(..) {
                    old.0.disconnect(id);
                }
            }
            *self.adapter.borrow_mut() = adapter.clone();
            if let Some(ref ad) = adapter {
                let mut sigs = self.adapter_signals.borrow_mut();
                for prop in ["last-scan", "active-access-point", "access-points", "state"] {
                    sigs.push(self.watch_obj(ad, prop));
                }
            }
            self.close_prompt();
        }

        let (hw_enabled, sw_enabled) = self.client.borrow().as_ref().map_or((false, false), |c| unsafe {
            (
                nm_client_wireless_hardware_get_enabled(c.ptr()) != 0,
                nm_client_wireless_get_enabled(c.ptr()) != 0,
            )
        });
        let available = adapter.is_some() && hw_enabled;
        let on = available && sw_enabled;

        self.syncing.set(true);
        if let Some(power) = self.power.as_ref() {
            power.set_active(on);
            power.set_state(on);
            power.set_sensitive(available && !self.busy.get());
        }
        self.syncing.set(false);
        self.refresh
            .set_sensitive(!self.busy.get() && (!running || on));
        if self.pending.borrow().is_some() && !on {
            self.set_message(None);
        }
        let state = adapter
            .as_ref()
            .map_or(NM_DEVICE_STATE_UNKNOWN, |a| unsafe { nm_device_get_state(a.ptr()) });
        let status = if !running {
            "NetworkManager недоступен"
        } else if adapter.is_none() {
            "Адаптер не найден"
        } else if !available {
            "Адаптер заблокирован"
        } else if !on {
            "Выключено"
        } else if state == NM_DEVICE_STATE_ACTIVATED {
            "Подключено"
        } else if state == NM_DEVICE_STATE_FAILED {
            "Не удалось подключиться"
        } else if state > NM_DEVICE_STATE_DISCONNECTED && state < NM_DEVICE_STATE_ACTIVATED {
            "Подключение…"
        } else {
            "Нет подключения"
        };
        self.status.set_text(status);
        if on && let Some(ref ad) = adapter {
            self.list_aps(ad);
        } else {
            self.close_prompt();
        }
    }

    fn render_devices(self: &Rc<Self>, running: bool) {
        for (obj, ids) in self.device_signals.borrow_mut().drain(..) {
            for id in ids {
                obj.0.disconnect(id);
            }
        }
        let wifi_type = unsafe { nm_device_wifi_get_type() };
        let eth_type = unsafe { nm_device_ethernet_get_type() };
        let devices = if running {
            self.client
                .borrow()
                .as_ref()
                .map(|c| unsafe { ptr_array_objs(nm_client_get_devices(c.ptr())) })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut watched = Vec::new();
        for dev in devices {
            let mut dev_ids = Vec::new();
            for prop in ["state", "active-connection", "ip4-config", "ip6-config"] {
                dev_ids.push(self.watch_obj(&dev, prop));
            }
            watched.push((dev.clone(), dev_ids));
            let iface_ptr = unsafe { nm_device_get_iface(dev.ptr()) };
            if iface_ptr.is_null() {
                continue;
            }
            let iface = unsafe { CStr::from_ptr(iface_ptr) }.to_string_lossy();
            if iface == "lo" {
                continue;
            }
            let active = unsafe { Obj::from_none(nm_device_get_active_connection(dev.ptr())) };
            let title = active
                .as_ref()
                .and_then(|a| {
                    let p = unsafe { nm_active_connection_get_id(a.ptr()) };
                    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
                })
                .unwrap_or_else(|| iface.clone().into_owned());
            let first_ip_addr = |ip: *mut GObject| -> Option<String> {
                if ip.is_null() {
                    return None;
                }
                let addrs = unsafe { nm_ip_config_get_addresses(ip) };
                if !addrs.is_null() && unsafe { (*addrs).len } > 0 {
                    let pdata = unsafe { (*addrs).pdata };
                    if pdata.is_null() {
                        return None;
                    }
                    let first = unsafe { *pdata };
                    if first.is_null() {
                        return None;
                    }
                    let p = unsafe { nm_ip_address_get_address(first) };
                    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
                } else {
                    None
                }
            };
            let ip4 = unsafe { Obj::from_none(nm_device_get_ip4_config(dev.ptr())) };
            let ip6 = unsafe { Obj::from_none(nm_device_get_ip6_config(dev.ptr())) };
            if let Some(ref cfg) = ip4 {
                watched.push((cfg.clone(), vec![self.watch_obj(cfg, "addresses")]));
            }
            if let Some(ref cfg) = ip6 {
                watched.push((cfg.clone(), vec![self.watch_obj(cfg, "addresses")]));
            }
            let address = ip4
                .as_ref()
                .and_then(|c| first_ip_addr(c.ptr()))
                .or_else(|| ip6.as_ref().and_then(|c| first_ip_addr(c.ptr())));
            let desc = address.as_deref().unwrap_or(if active.is_some() {
                "Подключение…"
            } else {
                "Нет подключения"
            });
            let details = if active.is_some() {
                format!("{iface} · {desc}")
            } else {
                desc.to_owned()
            };
            let icon = if is_type(&dev, wifi_type) {
                "network-wireless-symbolic"
            } else if is_type(&dev, eth_type) {
                "network-wired-symbolic"
            } else {
                "network-workgroup-symbolic"
            };
            let btn = self.disconnect_button(active);
            let row = ui::device_row(icon, &title, Some(&details), btn.as_ref());
            self.list.append(&row);
        }
        *self.device_signals.borrow_mut() = watched;
        self.status.set_text(if !running {
            "NetworkManager недоступен"
        } else if self.list.first_child().is_some() {
            "Сетевые интерфейсы"
        } else {
            "Устройства не найдены"
        });
    }

    fn render(self: &Rc<Self>) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let running = self
            .client
            .borrow()
            .as_ref()
            .is_some_and(|c| unsafe { nm_client_get_nm_running(c.ptr()) != 0 });
        if self.wireless {
            self.render_wifi(running);
        } else {
            self.render_devices(running);
        }
    }

    fn do_refresh(self: &Rc<Self>) {
        if self.busy.get() {
            return;
        }
        let client = self.client.borrow().clone();
        if client.is_none() {
            self.set_busy(true);
            let ctx = Box::into_raw(Box::new(self.clone())).cast();
            unsafe { nm_client_new_async(ptr::null_mut(), Some(client_ready_cb), ctx) };
        } else if let (Some(c), Some(ad)) = (client, self.adapter.borrow().clone())
            && unsafe { nm_client_wireless_get_enabled(c.ptr()) != 0 }
        {
            self.set_busy(true);
            let ctx = Box::into_raw(Box::new(self.clone())).cast();
            unsafe {
                nm_device_wifi_request_scan_async(ad.ptr(), ptr::null_mut(), Some(scanned_cb), ctx);
            }
        } else {
            self.render();
        }
    }
}

unsafe fn take_error(err: *mut GError) -> Option<glib::Error> {
    if err.is_null() {
        None
    } else {
        Some(unsafe { from_glib_full(err) })
    }
}

unsafe extern "C" fn client_ready_cb(
    _source: *mut GObject,
    result: *mut GAsyncResult,
    data: *mut c_void,
) {
    let net = unsafe { *Box::from_raw(data.cast::<Rc<Network>>()) };
    let mut err = ptr::null_mut();
    let client = unsafe { Obj::from_full(nm_client_new_finish(result, &mut err)) };
    if let Some(ref c) = client {
        for prop in [
            "nm-running",
            "devices",
            "state",
            "active-connections",
            "wireless-enabled",
            "wireless-hardware-enabled",
        ] {
            let _ = net.watch_obj(c, prop);
        }
    }
    *net.client.borrow_mut() = client;
    net.finish(unsafe { take_error(err) });
}

unsafe extern "C" fn toggled_cb(
    source: *mut GObject,
    result: *mut GAsyncResult,
    data: *mut c_void,
) {
    let net = unsafe { *Box::from_raw(data.cast::<Rc<Network>>()) };
    let mut err = ptr::null_mut();
    unsafe { nm_client_dbus_set_property_finish(source, result, &mut err) };
    net.finish(unsafe { take_error(err) });
}

unsafe extern "C" fn scanned_cb(
    source: *mut GObject,
    result: *mut GAsyncResult,
    data: *mut c_void,
) {
    let net = unsafe { *Box::from_raw(data.cast::<Rc<Network>>()) };
    let mut err = ptr::null_mut();
    unsafe { nm_device_wifi_request_scan_finish(source, result, &mut err) };
    net.finish(unsafe { take_error(err) });
}

unsafe extern "C" fn deactivated_cb(
    source: *mut GObject,
    result: *mut GAsyncResult,
    data: *mut c_void,
) {
    let net = unsafe { *Box::from_raw(data.cast::<Rc<Network>>()) };
    let mut err = ptr::null_mut();
    unsafe { nm_client_deactivate_connection_finish(source, result, &mut err) };
    net.finish(unsafe { take_error(err) });
}

unsafe extern "C" fn activated_cb(
    source: *mut GObject,
    result: *mut GAsyncResult,
    data: *mut c_void,
) {
    let net = unsafe { *Box::from_raw(data.cast::<Rc<Network>>()) };
    let mut err = ptr::null_mut();
    let active = unsafe { nm_client_activate_connection_finish(source, result, &mut err) };
    if !active.is_null() {
        unsafe { glib::gobject_ffi::g_object_unref(active) };
    }
    net.finish(unsafe { take_error(err) });
}

unsafe extern "C" fn added_cb(
    source: *mut GObject,
    result: *mut GAsyncResult,
    data: *mut c_void,
) {
    let net = unsafe { *Box::from_raw(data.cast::<Rc<Network>>()) };
    let mut err = ptr::null_mut();
    let active = unsafe { nm_client_add_and_activate_connection_finish(source, result, &mut err) };
    if !active.is_null() {
        unsafe { glib::gobject_ffi::g_object_unref(active) };
    }
    net.finish(unsafe { take_error(err) });
}

pub fn widget(wireless: bool, compact: bool) -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.add_css_class(if compact { "net-section" } else { "ps-card" });

    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 4);
    text.set_hexpand(true);
    text.append(&label(
        if wireless {
            if compact { "Wi-Fi" } else { "Беспроводная сеть" }
        } else {
            "Подключения"
        },
        "plume-title",
    ));
    let status = label("Проверка…", "plume-muted");
    status.set_wrap(true);
    text.append(&status);
    line.append(&text);

    let refresh = ui::icon_button("view-refresh-symbolic", "Обновить список");
    line.append(&refresh);
    root.append(&line);

    let (power, prompt, password, prompt_label, cancel_btn, ok_btn) = if wireless {
        let power = gtk::Switch::new();
        power.set_valign(gtk::Align::Center);
        power.update_property(&[gtk::accessible::Property::Label("Wi-Fi")]);
        line.append(&power);

        let bx = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let plbl = label("", "plume-title");
        plbl.set_ellipsize(pango::EllipsizeMode::Middle);
        let pw = gtk::PasswordEntry::new();
        pw.set_show_peek_icon(true);
        pw.set_property("placeholder-text", "Пароль Wi-Fi");
        pw.add_css_class("ps-entry");

        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        controls.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label("Отмена");
        cancel.add_css_class("ps-btn");
        let ok = gtk::Button::with_label("Подключить");
        ok.add_css_class(if compact { "primary" } else { "ps-btn-primary" });
        controls.append(&cancel);
        controls.append(&ok);

        bx.append(&plbl);
        bx.append(&pw);
        bx.append(&controls);
        bx.set_visible(false);
        root.append(&bx);
        (
            Some(power),
            Some(bx),
            Some(pw),
            Some(plbl),
            Some(cancel),
            Some(ok),
        )
    } else {
        (None, None, None, None, None, None)
    };

    let error = label("", "error");
    error.set_visible(false);
    error.set_wrap(true);
    error.set_max_width_chars(if compact { 32 } else { 60 });
    error.set_wrap_mode(pango::WrapMode::WordChar);
    root.append(&error);

    let list = gtk::Box::new(gtk::Orientation::Vertical, 2);
    root.append(&list);

    let root_weak = glib::WeakRef::new();
    root_weak.set(Some(&root));
    let net = Rc::new(Network {
        root: root_weak,
        list,
        power: power.clone(),
        refresh: refresh.clone(),
        status,
        error,
        prompt,
        password: password.clone(),
        prompt_label,
        client: RefCell::new(None),
        adapter: RefCell::new(None),
        adapter_signals: RefCell::new(Vec::new()),
        device_signals: RefCell::new(Vec::new()),
        pending: RefCell::new(None),
        wireless,
        compact,
        busy: Cell::new(false),
        syncing: Cell::new(false),
        refresh_id: RefCell::new(None),
    });

    let weak_ref = Rc::downgrade(&net);
    refresh.connect_clicked(move |_| {
        if let Some(n) = weak_ref.upgrade() {
            n.do_refresh();
        }
    });

    if let Some(power) = power {
        let weak_pw = Rc::downgrade(&net);
        power.connect_state_set(move |_, enabled| {
            let Some(n) = weak_pw.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if n.syncing.get() {
                return glib::Propagation::Proceed;
            }
            if n.busy.get() {
                return glib::Propagation::Stop;
            }
            let Some(client) = n.client.borrow().clone() else {
                return glib::Propagation::Stop;
            };
            n.set_busy(true);
            let ctx = Box::into_raw(Box::new(n.clone())).cast();
            unsafe {
                let val = glib::ffi::g_variant_new_boolean(enabled.into());
                nm_client_dbus_set_property(
                    client.ptr(),
                    NM_DBUS_PATH.as_ptr(),
                    NM_DBUS_INTERFACE.as_ptr(),
                    c"WirelessEnabled".as_ptr(),
                    val,
                    5000,
                    ptr::null_mut(),
                    Some(toggled_cb),
                    ctx,
                );
            }
            glib::Propagation::Stop
        });
    }

    if let Some(pw) = password {
        let weak = Rc::downgrade(&net);
        pw.connect_activate(move |_| {
            if let Some(n) = weak.upgrade() {
                n.submit_password();
            }
        });
    }
    if let Some(cancel) = cancel_btn {
        let weak = Rc::downgrade(&net);
        cancel.connect_clicked(move |_| {
            if let Some(n) = weak.upgrade() {
                n.close_prompt();
            }
        });
    }
    if let Some(ok) = ok_btn {
        let weak = Rc::downgrade(&net);
        ok.connect_clicked(move |_| {
            if let Some(n) = weak.upgrade() {
                n.submit_password();
            }
        });
    }

    net.do_refresh();
    // SAFETY: keeps Network alive for `root`'s lifetime; steal on destroy to break cycle.
    unsafe { root.set_data("plume-network", net) };
    root.connect_destroy(|w| unsafe {
        let _ = w.steal_data::<Rc<Network>>("plume-network");
    });
    root.upcast()
}
