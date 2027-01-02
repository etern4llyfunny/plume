//! Native GTK4 module widgets for `plume-panel`.

use crate::{mpris::MprisClient, tray::{TrayHost, item_image}};
use gtk::{Align, Orientation, gio, glib, pango, prelude::*};
use plume::{
    json::Value,
    panel::{PanelConfig, separator_glyph, truncate_chars},
    runtime::{builtin_raster_logo_path, call, render_logo_svg, safe_logo_extension},
    sound::{Sound, SoundStatus},
    toplevel::{self, Tracker},
};
use std::{
    cell::{Cell, RefCell},
    ffi::{CStr, CString, c_char, c_int},
    fs,
    rc::Rc,
};

#[derive(Clone, Debug, Default)]
pub struct CpuSnapshot {
    pub usage: i64,
    prev_total: u64,
    prev_idle: u64,
}

#[derive(Clone, Debug, Default)]
pub struct MemSnapshot {
    pub pct: i64,
    pub used_gib: f64,
    pub total_gib: f64,
    pub avail_gib: f64,
}

#[derive(Clone, Debug, Default)]
pub struct NetSnapshot {
    pub connected: bool,
    pub wifi: bool,
    pub label: String,
    pub tooltip: String,
}

#[derive(Clone, Debug, Default)]
pub struct KbdSnapshot {
    pub code: String,
    pub name: String,
    pub caps: bool,
    pub available: bool,
}

#[derive(Clone, Debug, Default)]
pub struct BatSnapshot {
    pub present: bool,
    pub capacity: i64,
    pub charging: bool,
}

#[derive(Clone, Debug, Default)]
pub struct BacklightSnapshot {
    pub present: bool,
    pub percent: i64,
}

#[derive(Clone, Debug, Default)]
pub struct DiskSnapshot {
    pub pct: i64,
    pub used_gib: f64,
    pub total_gib: f64,
    pub free_gib: f64,
    pub path: String,
}

type TaskbarKey = (
    String,
    usize,
    i32,
    Vec<(toplevel::Id, String, String, bool, bool)>,
);

pub struct PanelWidgets {
    pub ws_buttons: Vec<(i64, gtk::Button)>,
    pub taskbar_box: Option<gtk::Box>,
    pub taskbar_rendered: RefCell<Option<TaskbarKey>>,
    pub clock_label: Option<gtk::Label>,
    pub mem_btn: Option<gtk::Button>,
    pub cpu_btn: Option<gtk::Button>,
    pub temp_btn: Option<gtk::Button>,
    pub disk_btn: Option<gtk::Button>,
    pub bat_btn: Option<gtk::Button>,
    pub backlight_btn: Option<gtk::Button>,
    pub audio_btn: Option<gtk::Button>,
    pub net_btn: Option<gtk::Button>,
    pub kbd_btn: Option<gtk::Button>,
    pub privacy_btn: Option<gtk::Button>,
    pub mpris_box: Option<gtk::Box>,
    pub mpris_toggle: Option<gtk::Button>,
    pub mpris_label: Option<gtk::Label>,
    pub tray_box: Option<gtk::Box>,
    pub tray_rendered: Cell<Option<(u64, i32)>>,
    pub vertical: bool,
    pub compact: bool,
}

impl PanelWidgets {
    pub fn empty(vertical: bool, compact: bool) -> Self {
        Self {
            ws_buttons: Vec::new(),
            taskbar_box: None,
            taskbar_rendered: RefCell::new(None),
            clock_label: None,
            mem_btn: None,
            cpu_btn: None,
            temp_btn: None,
            disk_btn: None,
            bat_btn: None,
            backlight_btn: None,
            audio_btn: None,
            net_btn: None,
            kbd_btn: None,
            privacy_btn: None,
            mpris_box: None,
            mpris_toggle: None,
            mpris_label: None,
            tray_box: None,
            tray_rendered: Cell::new(None),
            vertical,
            compact,
        }
    }
}

pub struct SharedData {
    pub cfg: RefCell<PanelConfig>,
    pub dock_hidden: Cell<bool>,
    pub active_ws: Cell<i64>,
    pub kbd: RefCell<KbdSnapshot>,
    pub cpu: RefCell<CpuSnapshot>,
    pub mem: RefCell<MemSnapshot>,
    pub temp_c: Cell<Option<i64>>,
    pub disk: RefCell<DiskSnapshot>,
    pub bat: RefCell<BatSnapshot>,
    pub backlight: RefCell<BacklightSnapshot>,
    pub net: RefCell<NetSnapshot>,
    pub recording: Cell<bool>,
    pub audio_ready: Cell<bool>,
    pub sound: RefCell<Option<Sound>>,
    pub tracker: RefCell<Option<Tracker>>,
    pub on_update: RefCell<Option<Rc<dyn Fn()>>>,
    ipc_in_flight: Cell<bool>,
    ipc_pending: Cell<bool>,
    pub tray: Rc<TrayHost>,
    pub mpris: Rc<MprisClient>,
}

impl SharedData {
    pub fn new(tray: Rc<TrayHost>, mpris: Rc<MprisClient>) -> Self {
        Self {
            cfg: RefCell::new(PanelConfig::load()),
            dock_hidden: Cell::new(false),
            active_ws: Cell::new(0),
            kbd: RefCell::new(KbdSnapshot::default()),
            cpu: RefCell::new(CpuSnapshot::default()),
            mem: RefCell::new(MemSnapshot::default()),
            temp_c: Cell::new(None),
            disk: RefCell::new(DiskSnapshot::default()),
            bat: RefCell::new(BatSnapshot::default()),
            backlight: RefCell::new(BacklightSnapshot::default()),
            net: RefCell::new(NetSnapshot::default()),
            recording: Cell::new(false),
            audio_ready: Cell::new(false),
            sound: RefCell::new(None),
            tracker: RefCell::new(None),
            on_update: RefCell::new(None),
            ipc_in_flight: Cell::new(false),
            ipc_pending: Cell::new(false),
            tray,
            mpris,
        }
    }

    pub fn init_backends(self: &Rc<Self>, on_update: Rc<dyn Fn()>) {
        self.on_update.replace(Some(on_update.clone()));
        let on_sound = on_update.clone();
        let weak_s = Rc::downgrade(self);
        let sound = Sound::new(move |status| {
            if let Some(s) = weak_s.upgrade() {
                s.audio_ready.set(status == SoundStatus::Ready);
                on_sound();
            }
        });
        sound.connect();
        self.sound.replace(Some(sound));

        let on_top = on_update;
        let tracker = Tracker::new(move || on_top());
        self.tracker.replace(Some(tracker));
    }

    pub fn sample_fast(&self) {
        self.sample_mem();
        self.sample_cpu();
        self.temp_c.set(read_temperature_c());
        self.sample_disk();
        self.sample_battery();
        self.sample_backlight();
        self.recording.set(is_mic_recording());
    }

    pub fn sample_mem(&self) {
        let Ok(text) = fs::read_to_string("/proc/meminfo") else {
            return;
        };
        let mut total_kib = 0u64;
        let mut avail_kib = 0u64;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                total_kib = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
            } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                avail_kib = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
            }
        }
        if total_kib == 0 {
            return;
        }
        let used_kib = total_kib.saturating_sub(avail_kib);
        let pct = ((used_kib as f64 / total_kib as f64) * 100.0).round() as i64;
        let to_gib = |kib: u64| kib as f64 / (1024.0 * 1024.0);
        *self.mem.borrow_mut() = MemSnapshot {
            pct: pct.clamp(0, 100),
            used_gib: to_gib(used_kib),
            total_gib: to_gib(total_kib),
            avail_gib: to_gib(avail_kib),
        };
    }

    pub fn sample_cpu(&self) {
        let Ok(text) = fs::read_to_string("/proc/stat") else {
            return;
        };
        let Some(first) = text.lines().find(|l| l.starts_with("cpu ")) else {
            return;
        };
        let vals: Vec<u64> = first
            .split_whitespace()
            .skip(1)
            .take(8)
            .filter_map(|v| v.parse().ok())
            .collect();
        if vals.len() < 4 {
            return;
        }
        let total: u64 = vals.iter().sum();
        let idle = vals[3].saturating_add(*vals.get(4).unwrap_or(&0));
        let mut cpu = self.cpu.borrow_mut();
        if cpu.prev_total > 0 && total > cpu.prev_total {
            let dt = total - cpu.prev_total;
            let di = idle.saturating_sub(cpu.prev_idle);
            let busy = dt.saturating_sub(di);
            cpu.usage = (((busy as f64 / dt as f64) * 100.0).round() as i64).clamp(0, 100);
        }
        cpu.prev_total = total;
        cpu.prev_idle = idle;
    }

    pub fn sample_disk(&self) {
        let path = self.cfg.borrow().disk_path.clone();
        if let Ok(stat) = rustix::fs::statvfs(&path) {
            let bsize = if stat.f_frsize > 0 {
                stat.f_frsize
            } else {
                stat.f_bsize
            } as f64;
            let total = (stat.f_blocks as f64) * bsize;
            let free = (stat.f_bavail as f64) * bsize;
            let used = (total - free).max(0.0);
            let gib = 1024.0 * 1024.0 * 1024.0;
            let pct = if total > 0.0 {
                ((used / total) * 100.0).round() as i64
            } else {
                0
            };
            *self.disk.borrow_mut() = DiskSnapshot {
                pct: pct.clamp(0, 100),
                used_gib: used / gib,
                total_gib: total / gib,
                free_gib: free / gib,
                path,
            };
        } else {
            *self.disk.borrow_mut() = DiskSnapshot {
                pct: 0,
                used_gib: 0.0,
                total_gib: 0.0,
                free_gib: 0.0,
                path,
            };
        }
    }

    pub fn sample_battery(&self) {
        let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let kind = fs::read_to_string(p.join("type")).unwrap_or_default();
            if kind.trim() != "Battery" {
                continue;
            }
            if fs::read_to_string(p.join("scope"))
                .ok()
                .is_some_and(|s| s.trim() == "Device")
            {
                continue;
            }
            let cap = fs::read_to_string(p.join("capacity"))
                .ok()
                .and_then(|s| s.trim().parse::<i64>().ok());
            let status = fs::read_to_string(p.join("status"))
                .ok()
                .map(|s| s.trim().to_owned())
                .unwrap_or_default();
            if let Some(capacity) = cap {
                *self.bat.borrow_mut() = BatSnapshot {
                    present: true,
                    capacity: capacity.clamp(0, 100),
                    charging: matches!(status.as_str(), "Charging" | "Full"),
                };
                return;
            }
        }
        self.bat.borrow_mut().present = false;
    }

    pub fn sample_backlight(&self) {
        let Ok(entries) = fs::read_dir("/sys/class/backlight") else {
            self.backlight.borrow_mut().present = false;
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let cur = fs::read_to_string(p.join("brightness"))
                .ok()
                .and_then(|s| s.trim().parse::<f64>().ok());
            let max = fs::read_to_string(p.join("max_brightness"))
                .ok()
                .and_then(|s| s.trim().parse::<f64>().ok());
            if let (Some(c), Some(m)) = (cur, max)
                && m > 0.0
            {
                *self.backlight.borrow_mut() = BacklightSnapshot {
                    present: true,
                    percent: ((c / m) * 100.0).round().clamp(0.0, 100.0) as i64,
                };
                return;
            }
        }
        self.backlight.borrow_mut().present = false;
    }

    fn fetch_workspace_and_kbd() -> (Option<i64>, KbdSnapshot) {
        let ws = if let Ok(reply) = call("window-rules/get-focused-output", None)
            && let Some(x) = reply
                .get("info")
                .and_then(|i| i.get("workspace"))
                .and_then(|w| w.get("x"))
                .and_then(Value::as_i64)
        {
            Some(x.clamp(0, 4))
        } else if let Ok(outputs) = call("window-rules/list-outputs", None)
            && let Some(x) = outputs
                .as_array()
                .and_then(|a| a.first())
                .and_then(|o| o.get("workspace"))
                .and_then(|w| w.get("x"))
                .and_then(Value::as_i64)
        {
            Some(x.clamp(0, 4))
        } else {
            None
        };

        let kbd = if let Ok(info) = call("plume/get-keyboard", None) {
            let code = info
                .get("code")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("?")
                .to_owned();
            let name = info
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Неизвестно")
                .to_owned();
            let caps = info.get("caps").and_then(Value::as_bool).unwrap_or(false);
            KbdSnapshot {
                code,
                name,
                caps,
                available: true,
            }
        } else {
            KbdSnapshot {
                code: "?".into(),
                name: "Раскладка недоступна".into(),
                caps: false,
                available: false,
            }
        };
        (ws, kbd)
    }

    pub fn refresh_workspace_and_kbd_async(self: &Rc<Self>) {
        if self.ipc_in_flight.get() {
            self.ipc_pending.set(true);
            return;
        }
        self.ipc_in_flight.set(true);
        self.ipc_pending.set(false);
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let res = gio::spawn_blocking(Self::fetch_workspace_and_kbd).await;
            let Some(data) = weak.upgrade() else {
                return;
            };
            data.ipc_in_flight.set(false);
            if let Ok((ws, kbd)) = res {
                if let Some(x) = ws {
                    data.active_ws.set(x);
                }
                *data.kbd.borrow_mut() = kbd;
                let cb = data.on_update.borrow().clone();
                if let Some(f) = cb {
                    f();
                }
            }
            if data.ipc_pending.replace(false) {
                data.refresh_workspace_and_kbd_async();
            }
        });
    }

    pub fn sample_net_fallback(&self) {
        let Ok(entries) = fs::read_dir("/sys/class/net") else {
            return;
        };
        let mut wifi_up = false;
        let mut eth_up = false;
        let mut iface_name = String::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "lo" || name.starts_with("veth") || name.starts_with("docker") {
                continue;
            }
            let p = entry.path();
            let oper = fs::read_to_string(p.join("operstate")).unwrap_or_default();
            if oper.trim() != "up" {
                continue;
            }
            if p.join("wireless").is_dir() {
                wifi_up = true;
                iface_name = name;
            } else {
                eth_up = true;
                if iface_name.is_empty() {
                    iface_name = name;
                }
            }
        }
        let net = if wifi_up {
            NetSnapshot {
                connected: true,
                wifi: true,
                label: "Wi-Fi".into(),
                tooltip: format!("Wi-Fi ({iface_name})"),
            }
        } else if eth_up {
            NetSnapshot {
                connected: true,
                wifi: false,
                label: "LAN".into(),
                tooltip: format!("Ethernet ({iface_name})"),
            }
        } else {
            NetSnapshot {
                connected: false,
                wifi: false,
                label: "Нет".into(),
                tooltip: "Нет подключения".into(),
            }
        };
        *self.net.borrow_mut() = net;
    }

    pub fn refresh_net_async(self: &Rc<Self>, owner: &gtk::Widget, on_done: Rc<dyn Fn()>) {
        let weak = Rc::downgrade(self);
        plume::query(
            owner,
            &["nmcli", "-t", "-f", "TYPE,STATE,CONNECTION,DEVICE", "device", "status"],
            move |out| {
                let Some(data) = weak.upgrade() else {
                    return;
                };
                if let Some(text) = out {
                    let parsed = parse_nmcli_status(&text);
                    *data.net.borrow_mut() = parsed;
                } else {
                    data.sample_net_fallback();
                }
                on_done();
            },
        );
    }
}

fn split_nmcli_fields(line: &str) -> Vec<String> {
    let mut fields = Vec::with_capacity(4);
    let mut cur = String::new();
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                cur.push(next);
            } else {
                cur.push('\\');
            }
        } else if ch == ':' {
            fields.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    fields.push(cur);
    fields
}

pub fn parse_nmcli_status(text: &str) -> NetSnapshot {
    let mut eth: Option<(String, String)> = None;
    for line in text.lines() {
        let parts = split_nmcli_fields(line);
        let typ = parts.first().map(String::as_str).unwrap_or("");
        let state = parts.get(1).map(String::as_str).unwrap_or("");
        let conn = parts.get(2).map(String::as_str).unwrap_or("");
        let dev = parts.get(3).map(String::as_str).unwrap_or("");
        if state != "connected" {
            continue;
        }
        if typ == "wifi" {
            let label = if conn.is_empty() { "Wi-Fi" } else { conn };
            return NetSnapshot {
                connected: true,
                wifi: true,
                label: label.to_owned(),
                tooltip: format!("{label} ({dev})"),
            };
        }
        if typ == "ethernet" {
            eth = Some((conn.to_owned(), dev.to_owned()));
        }
    }
    if let Some((conn, dev)) = eth {
        let tip = if conn.is_empty() {
            format!("Ethernet ({dev})")
        } else {
            format!("{conn} ({dev})")
        };
        NetSnapshot {
            connected: true,
            wifi: false,
            label: "LAN".into(),
            tooltip: tip,
        }
    } else {
        NetSnapshot {
            connected: false,
            wifi: false,
            label: "Нет".into(),
            tooltip: "Нет подключения".into(),
        }
    }
}

fn read_temperature_c() -> Option<i64> {
    let entries = fs::read_dir("/sys/class/thermal").ok()?;
    let mut best: Option<i64> = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("thermal_zone") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(entry.path().join("temp")) else {
            continue;
        };
        let Ok(milli) = raw.trim().parse::<i64>() else {
            continue;
        };
        if (1000..=150_000).contains(&milli) {
            let c = (milli as f64 / 1000.0).round() as i64;
            best = Some(best.map_or(c, |b| b.max(c)));
        }
    }
    best
}

fn is_mic_recording() -> bool {
    let Ok(cards) = fs::read_dir("/proc/asound") else {
        return false;
    };
    for card in cards.flatten() {
        let name = card.file_name().to_string_lossy().into_owned();
        if !name.starts_with("card") {
            continue;
        }
        let Ok(pcms) = fs::read_dir(card.path()) else {
            continue;
        };
        for pcm in pcms.flatten() {
            let pname = pcm.file_name().to_string_lossy().into_owned();
            if !pname.starts_with("pcm") || !pname.ends_with('c') {
                continue;
            }
            let Ok(subs) = fs::read_dir(pcm.path()) else {
                continue;
            };
            for sub in subs.flatten() {
                if let Ok(st) = fs::read_to_string(sub.path().join("status"))
                    && st.contains("RUNNING")
                {
                    return true;
                }
            }
        }
    }
    false
}

pub fn ws_label(idx: i64, active: bool, style: &str) -> &'static str {
    match style {
        "dots" => {
            if active {
                "●"
            } else {
                "○"
            }
        }
        "bars" => {
            if active {
                "▬"
            } else {
                "─"
            }
        }
        "diamonds" => {
            if active {
                "◆"
            } else {
                "◇"
            }
        }
        "roman" => match idx {
            1 => "I",
            2 => "II",
            3 => "III",
            4 => "IV",
            _ => "V",
        },
        _ => match idx {
            1 => "1",
            2 => "2",
            3 => "3",
            4 => "4",
            _ => "5",
        },
    }
}

fn apply_ws_button(btn: &gtk::Button, idx: i64, active: bool, ws_style: &str, scale_f: f64) {
    let style_id = plume::theme_style();
    if active && style_id == "material-you" {
        let size = (26.0 * scale_f).round().clamp(18.0, 40.0) as i32;
        if let Some(area) = btn.child().and_downcast::<gtk::DrawingArea>()
            && area.widget_name() == ws_style
        {
            area.set_content_width(size);
            area.set_content_height(size);
            area.queue_draw();
            return;
        }
        let area = gtk::DrawingArea::new();
        area.set_widget_name(ws_style);
        area.set_content_width(size);
        area.set_content_height(size);
        area.set_halign(Align::Center);
        area.set_valign(Align::Center);
        let ws_style_owned = ws_style.to_owned();
        area.set_draw_func(move |_, cr, w, h| {
            let mode = plume::theme_mode();
            let tint = plume::theme_tint();
            let spec = plume::style::style_spec("material-you");
            let fb_acc = if mode == "light" { spec.accent_light } else { spec.accent_dark };
            let raw_acc = plume::pref(c"theme.ini", c"accent", c"");
            let acc = if plume::valid_color(&raw_acc) { raw_acc } else { fb_acc.to_owned() };
            let seed = plume::wallpaper_seed();
            let p = plume::style::build_style_palette(
                &plume::root_dir(),
                "material-you",
                &mode,
                &acc,
                &tint,
                seed.as_deref(),
            );
            let accent_hex = p.get("accent").map(String::as_str).unwrap_or(fb_acc);
            let on_acc_hex = p.get("on_accent").map(String::as_str).unwrap_or("#381e72");
            let sz = f64::from(w.min(h));
            let cx = f64::from(w) * 0.5;
            let cy = f64::from(h) * 0.5;
            // 9-lobe M3 Expressive wavy flower badge centered cleanly inside the bar.
            plume::shapes::scallop_path(cr, cx, cy, sz * 0.43, 9, 0.115);
            plume::shapes::set_hex_rgba(cr, accent_hex, 1.0);
            let _ = cr.fill();
            if matches!(ws_style_owned.as_str(), "dots" | "bars" | "diamonds") {
                cr.arc(cx, cy, sz * 0.15, 0.0, std::f64::consts::TAU);
                plume::shapes::set_hex_rgba(cr, on_acc_hex, 0.95);
                let _ = cr.fill();
            } else {
                let txt = ws_label(idx, true, &ws_style_owned);
                cr.select_font_face("Roboto Flex", gtk::cairo::FontSlant::Normal, gtk::cairo::FontWeight::Bold);
                cr.set_font_size((sz * 0.46).max(9.0));
                plume::shapes::set_hex_rgba(cr, on_acc_hex, 1.0);
                if let Ok(ext) = cr.text_extents(txt) {
                    cr.move_to(cx - ext.width() * 0.5 - ext.x_bearing(), cy - ext.height() * 0.5 - ext.y_bearing());
                    let _ = cr.show_text(txt);
                }
            }
        });
        btn.set_child(Some(&area));
    } else {
        let lbl_text = ws_label(idx, active, ws_style);
        if btn.child().and_downcast::<gtk::DrawingArea>().is_some() {
            btn.set_child(gtk::Widget::NONE);
        }
        btn.set_label(lbl_text);
    }
}

pub fn format_memory_text(mem: &MemSnapshot, cfg: &PanelConfig, short: bool, vertical: bool) -> String {
    if vertical {
        return format!("ОЗУ\n{}%", mem.pct);
    }
    if cfg.memory_style == "custom" && !cfg.memory_format.is_empty() {
        return cfg
            .memory_format
            .replace("{percentage}", &mem.pct.to_string())
            .replace("{used:.1}", &format!("{:.1}", mem.used_gib))
            .replace("{used:.1f}", &format!("{:.1}", mem.used_gib))
            .replace("{total:.1}", &format!("{:.1}", mem.total_gib))
            .replace("{total:.1f}", &format!("{:.1}", mem.total_gib))
            .replace("{avail:.1}", &format!("{:.1}", mem.avail_gib))
            .replace("{avail:.1f}", &format!("{:.1}", mem.avail_gib));
    }
    if short && cfg.memory_style == "label" {
        return format!("󰍛 {}%", mem.pct);
    }
    match cfg.memory_style.as_str() {
        "icon" => format!("󰍛 {}%", mem.pct),
        "percent" => format!("{}%", mem.pct),
        "gib" => format!("{:.1}/{:.1} ГиБ", mem.used_gib, mem.total_gib),
        _ => format!("ОЗУ  {}%", mem.pct),
    }
}

/// Convert Waybar-style `{:L%a, %e %b  %H:%M}` or `{:%H:%M}` to a plain strftime format.
pub fn normalize_clock_format(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
        if let Some(rest) = inner.strip_prefix(":L") {
            return rest.to_owned();
        }
        if let Some(rest) = inner.strip_prefix(':') {
            return rest.to_owned();
        }
    }
    trimmed.to_owned()
}

pub fn clock_format_for(cfg: &PanelConfig, short: bool, vertical: bool) -> String {
    if vertical {
        return "%H\n%M".to_owned();
    }
    if short && cfg.clock_style == "default" {
        return "%H:%M".to_owned();
    }
    match cfg.clock_style.as_str() {
        "time" => "%H:%M".to_owned(),
        "seconds" => "%H:%M:%S".to_owned(),
        "date_time" => "%d.%m  %H:%M".to_owned(),
        "full" => "%A, %e %B  %H:%M:%S".to_owned(),
        "custom" if !cfg.clock_format.is_empty() => normalize_clock_format(&cfg.clock_format),
        _ => "%a, %e %b  %H:%M".to_owned(),
    }
}

#[allow(unsafe_code)]
mod libc_time {
    use super::*;

    const LC_TIME: c_int = 2;

    #[repr(C)]
    struct Tm {
        tm_sec: c_int,
        tm_min: c_int,
        tm_hour: c_int,
        tm_mday: c_int,
        tm_mon: c_int,
        tm_year: c_int,
        tm_wday: c_int,
        tm_yday: c_int,
        tm_isdst: c_int,
        tm_gmtoff: isize,
        tm_zone: *const c_char,
    }

    unsafe extern "C" {
        fn setlocale(category: c_int, locale: *const c_char) -> *const c_char;
        fn time(tloc: *mut isize) -> isize;
        fn localtime_r(timep: *const isize, result: *mut Tm) -> *mut Tm;
        fn strftime(s: *mut c_char, max: usize, format: *const c_char, tm: *const Tm) -> usize;
    }

    pub fn init_locale() {
        // SAFETY: safe C locale initialization from environment at startup.
        unsafe {
            setlocale(LC_TIME, c"".as_ptr());
        }
    }

    pub fn format_now(fmt: &str) -> String {
        let Ok(c_fmt) = CString::new(fmt) else {
            return String::new();
        };
        let mut now: isize = 0;
        let mut tm = Tm {
            tm_sec: 0,
            tm_min: 0,
            tm_hour: 0,
            tm_mday: 0,
            tm_mon: 0,
            tm_year: 0,
            tm_wday: 0,
            tm_yday: 0,
            tm_isdst: 0,
            tm_gmtoff: 0,
            tm_zone: std::ptr::null(),
        };
        let mut buf = [0u8; 256];
        // SAFETY: pointers are valid local stack buffers and `c_fmt` is NUL-terminated.
        unsafe {
            time(&mut now);
            if localtime_r(&now, &mut tm).is_null() {
                return String::new();
            }
            let n = strftime(buf.as_mut_ptr().cast(), buf.len(), c_fmt.as_ptr(), &tm);
            if n == 0 {
                return String::new();
            }
            CStr::from_bytes_until_nul(&buf[..=n.min(buf.len() - 1)])
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        }
    }
}

pub fn init_time_locale() {
    libc_time::init_locale();
}

pub fn format_clock_now(cfg: &PanelConfig, short: bool, vertical: bool) -> String {
    let fmt = clock_format_for(cfg, short, vertical);
    let text = libc_time::format_now(&fmt);
    if text.is_empty() {
        libc_time::format_now("%H:%M")
    } else {
        text
    }
}

pub fn format_clock_tooltip() -> String {
    libc_time::format_now("%A, %d %B %Y")
}

pub fn clock_needs_seconds(cfg: &PanelConfig) -> bool {
    if matches!(cfg.clock_style.as_str(), "seconds" | "full") {
        return true;
    }
    if cfg.clock_style != "custom" {
        return false;
    }
    let bytes = cfg.clock_format.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            i += 1;
            if i >= bytes.len() {
                break;
            }
            if bytes[i] == b'%' {
                i += 1;
                continue;
            }
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || matches!(bytes[i], b'-' | b'_' | b'0' | b'^' | b'#' | b'E' | b'O'))
            {
                i += 1;
            }
            if i < bytes.len() && matches!(bytes[i], b'S' | b's' | b'T' | b'X' | b'r' | b'c' | b'+')
            {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn spawn_cmd(argv: &[&str]) {
    if argv.is_empty() {
        return;
    }
    let os_args: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsStr::new).collect();
    if let Err(err) = gio::Subprocess::newv(&os_args, gio::SubprocessFlags::NONE) {
        glib::g_warning!("plume-panel", "Не удалось запустить {}: {err}", argv[0]);
    }
}

fn load_logo_widget(cfg: &PanelConfig, mode: &str, size: i32) -> gtk::Image {
    let direct_src = if cfg.logo == "custom" {
        cfg.logo_file.clone()
    } else {
        builtin_raster_logo_path(&cfg.logo)
    };
    if let Some(src) = direct_src.as_deref()
        && safe_logo_extension(src).is_some()
        && let Some(tex) = plume::thumbnail_texture(&src.to_string_lossy(), size)
    {
        let img = gtk::Image::from_paintable(Some(&tex));
        img.set_pixel_size(size);
        return img;
    }
    let fallback_style = if matches!(cfg.logo.as_str(), "custom" | "ouvert") {
        "mono"
    } else {
        cfg.logo.as_str()
    };
    if let Some(svg) = render_logo_svg(fallback_style, mode)
        && let Some(tex) = plume::svg_texture(&svg, size)
    {
        let img = gtk::Image::from_paintable(Some(&tex));
        img.set_pixel_size(size);
        return img;
    }
    let img = gtk::Image::from_icon_name("view-app-grid-symbolic");
    img.set_pixel_size(size);
    img
}

fn make_mod_button(class: &str) -> gtk::Button {
    let btn = gtk::Button::new();
    btn.add_css_class("plume-panel-mod");
    if !class.is_empty() {
        btn.add_css_class(class);
    }
    btn.set_has_frame(false);
    btn.set_can_focus(false);
    btn
}

fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, active: bool) {
    if active {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}

fn set_btn_text(btn: &gtk::Button, text: &str, vertical: bool) {
    if let Some(lbl) = btn.child().and_downcast::<gtk::Label>() {
        lbl.set_text(text);
        if vertical {
            lbl.set_justify(gtk::Justification::Center);
        }
    } else {
        let lbl = gtk::Label::new(Some(text));
        if vertical {
            lbl.set_justify(gtk::Justification::Center);
        }
        btn.set_child(Some(&lbl));
    }
}

fn switch_workspace(idx_1based: i64) {
    let _ = std::thread::spawn(move || {
        let output = call("window-rules/get-focused-output", None)
            .ok()
            .and_then(|r| r.get("info").cloned())
            .or_else(|| {
                call("window-rules/list-outputs", None)
                    .ok()
                    .and_then(|r| r.as_array().and_then(|a| a.first()).cloned())
            });
        if let Some(out) = output
            && let Some(output_id) = out.get("id").cloned()
        {
            let _ = call(
                "vswitch/set-workspace",
                Some(Value::obj(vec![
                    ("x", Value::Int(idx_1based - 1)),
                    ("y", Value::Int(0)),
                    ("output-id", output_id),
                ])),
            );
        }
    });
}

fn desktop_icon_for_app(theme: &gtk::IconTheme, app_id: &str, size: i32) -> gtk::Image {
    let lower = app_id.to_ascii_lowercase();
    let short = lower.rsplit('.').next().unwrap_or("");
    let candidates = [
        format!("{app_id}.desktop"),
        format!("{lower}.desktop"),
        format!("{short}.desktop"),
        format!("plume-{short}.desktop"),
    ];
    for c in candidates {
        if let Some(info) = plume::desktop_app(&c)
            && let Some(icon) = info.icon()
        {
            let img = gtk::Image::from_gicon(&icon);
            img.set_pixel_size(size);
            return img;
        }
    }
    let plume_short = format!("plume-{short}");
    let name = [app_id, short, lower.as_str(), plume_short.as_str()]
        .into_iter()
        .find(|s| !s.is_empty() && theme.has_icon(s))
        .unwrap_or("application-x-executable");
    let img = gtk::Image::from_icon_name(name);
    img.set_pixel_size(size);
    img
}

pub fn build_module(
    shared: &Rc<SharedData>,
    widgets: &mut PanelWidgets,
    id: &str,
    mode: &str,
    vertical: bool,
    compact: bool,
) -> Option<gtk::Widget> {
    let cfg = shared.cfg.borrow().clone();
    let scale_f = cfg.scale.clamp(75, 150) as f64 / 100.0;
    let orient = if vertical {
        Orientation::Vertical
    } else {
        Orientation::Horizontal
    };
    let short = vertical || compact;

    match id {
        "launcher" => {
            let btn = make_mod_button("plume-panel-launcher");
            let row = gtk::Box::new(orient, 6);
            row.set_halign(Align::Center);
            row.set_valign(Align::Center);
            let only_text = cfg.launcher_only_text && !cfg.launcher_text.is_empty();
            if !only_text {
                let logo_px = ((if vertical { 22.0 } else { 24.0 }) * scale_f).round() as i32;
                row.append(&load_logo_widget(&cfg, mode, logo_px.max(16)));
            }
            if !cfg.launcher_text.is_empty() {
                row.append(&gtk::Label::new(Some(&cfg.launcher_text)));
            }
            btn.set_child(Some(&row));
            btn.connect_clicked(|_| {
                plume::start(c"plume-launcher", None);
            });
            Some(btn.upcast())
        }
        "workspaces" => {
            let row = gtk::Box::new(orient, cfg.spacing.clamp(0, 12) as i32);
            row.set_valign(Align::Center);
            for i in 1..=5 {
                let btn = gtk::Button::new();
                btn.add_css_class("plume-panel-ws");
                btn.set_has_frame(false);
                btn.set_can_focus(false);
                btn.set_halign(Align::Center);
                btn.set_valign(Align::Center);
                let active = shared.active_ws.get() == i - 1;
                apply_ws_button(&btn, i, active, &cfg.ws_style, scale_f);
                set_class(&btn, "active", active);
                btn.connect_clicked(move |_| switch_workspace(i));
                row.append(&btn);
                widgets.ws_buttons.push((i, btn));
            }
            Some(row.upcast())
        }
        "taskbar" => {
            let bx = gtk::Box::new(orient, 2);
            bx.add_css_class("plume-panel-taskbar");
            widgets.taskbar_box = Some(bx.clone());
            Some(bx.upcast())
        }
        "clock" => {
            let btn = make_mod_button("plume-panel-clock");
            let lbl = gtk::Label::new(Some(&format_clock_now(&cfg, short, vertical)));
            lbl.set_justify(gtk::Justification::Center);
            btn.set_child(Some(&lbl));
            btn.set_tooltip_text(Some(&format_clock_tooltip()));
            btn.connect_clicked(|_| {
                plume::start(c"plume-calendar", None);
            });
            let right = gtk::GestureClick::new();
            right.set_button(3);
            right.connect_pressed(|_, _, _, _| {
                spawn_cmd(&["plume-settings", "--page=notifications"]);
            });
            btn.add_controller(right);
            widgets.clock_label = Some(lbl);
            Some(btn.upcast())
        }
        "memory" => {
            let btn = make_mod_button("plume-panel-memory");
            btn.connect_clicked(|_| {
                spawn_cmd(&["plume-monitor", "--memory"]);
            });
            widgets.mem_btn = Some(btn.clone());
            Some(btn.upcast())
        }
        "cpu" => {
            let btn = make_mod_button("plume-panel-cpu");
            btn.connect_clicked(|_| {
                plume::start(c"plume-monitor", None);
            });
            widgets.cpu_btn = Some(btn.clone());
            Some(btn.upcast())
        }
        "temperature" => {
            let btn = make_mod_button("plume-panel-temp");
            btn.connect_clicked(|_| {
                plume::start(c"plume-monitor", None);
            });
            widgets.temp_btn = Some(btn.clone());
            Some(btn.upcast())
        }
        "disk" => {
            let btn = make_mod_button("plume-panel-disk");
            btn.connect_clicked(|_| {
                plume::start(c"plume-files", None);
            });
            widgets.disk_btn = Some(btn.clone());
            Some(btn.upcast())
        }
        "backlight" => {
            let btn = make_mod_button("plume-panel-backlight");
            let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
            scroll.connect_scroll(|_, _, dy| {
                if dy < 0.0 {
                    spawn_cmd(&["plume-osd", "brightness", "up"]);
                } else if dy > 0.0 {
                    spawn_cmd(&["plume-osd", "brightness", "down"]);
                }
                glib::Propagation::Stop
            });
            btn.add_controller(scroll);
            widgets.backlight_btn = Some(btn.clone());
            Some(btn.upcast())
        }
        "battery" => {
            let btn = make_mod_button("plume-panel-battery");
            btn.connect_clicked(|_| {
                spawn_cmd(&["plume-settings", "--page=power"]);
            });
            widgets.bat_btn = Some(btn.clone());
            Some(btn.upcast())
        }
        "audio" => {
            let btn = make_mod_button("plume-panel-audio");
            btn.connect_clicked(|_| {
                plume::start(c"plume-audio", None);
            });
            let right = gtk::GestureClick::new();
            right.set_button(3);
            right.connect_pressed(|_, _, _, _| {
                spawn_cmd(&["plume-osd", "volume", "mute"]);
            });
            btn.add_controller(right);
            let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
            scroll.connect_scroll(|_, _, dy| {
                if dy < 0.0 {
                    spawn_cmd(&["plume-osd", "volume", "up"]);
                } else if dy > 0.0 {
                    spawn_cmd(&["plume-osd", "volume", "down"]);
                }
                glib::Propagation::Stop
            });
            btn.add_controller(scroll);
            widgets.audio_btn = Some(btn.clone());
            Some(btn.upcast())
        }
        "network" => {
            let btn = make_mod_button("plume-panel-network");
            btn.connect_clicked(|_| {
                plume::start(c"plume-net", None);
            });
            widgets.net_btn = Some(btn.clone());
            Some(btn.upcast())
        }
        "kbd" => {
            let btn = make_mod_button("plume-panel-kbd");
            let shared_w = Rc::downgrade(shared);
            btn.connect_clicked(move |_| {
                let s2 = shared_w.clone();
                glib::MainContext::default().spawn_local(async move {
                    let _ = gio::spawn_blocking(|| call("plume/next-layout", None)).await;
                    if let Some(s) = s2.upgrade() {
                        s.refresh_workspace_and_kbd_async();
                    }
                });
            });
            widgets.kbd_btn = Some(btn.clone());
            Some(btn.upcast())
        }
        "mpris" => {
            let bx = gtk::Box::new(orient, 2);
            bx.add_css_class("plume-panel-mpris");
            bx.set_visible(false);
            let prev = make_mod_button("plume-panel-mpris-btn");
            set_btn_text(&prev, "󰒮", vertical);
            prev.set_tooltip_text(Some("Предыдущий трек"));
            let m_prev = shared.mpris.clone();
            prev.connect_clicked(move |_| m_prev.command("Previous"));

            let toggle = make_mod_button("plume-panel-mpris-btn");
            set_btn_text(&toggle, "󰐊", vertical);
            toggle.set_tooltip_text(Some("Воспроизведение / пауза"));
            let m_tog = shared.mpris.clone();
            toggle.connect_clicked(move |_| m_tog.command("PlayPause"));

            let next = make_mod_button("plume-panel-mpris-btn");
            set_btn_text(&next, "󰒭", vertical);
            next.set_tooltip_text(Some("Следующий трек"));
            let m_next = shared.mpris.clone();
            next.connect_clicked(move |_| m_next.command("Next"));

            bx.append(&prev);
            bx.append(&toggle);
            bx.append(&next);
            let label = if !vertical {
                let title_btn = make_mod_button("plume-panel-mpris-title");
                let lbl = gtk::Label::new(None);
                lbl.set_ellipsize(pango::EllipsizeMode::None);
                title_btn.set_child(Some(&lbl));
                let m_lbl = shared.mpris.clone();
                title_btn.connect_clicked(move |_| m_lbl.command("PlayPause"));
                bx.append(&title_btn);
                Some(lbl)
            } else {
                None
            };
            widgets.mpris_box = Some(bx.clone());
            widgets.mpris_toggle = Some(toggle);
            widgets.mpris_label = label;
            Some(bx.upcast())
        }
        "privacy" => {
            let btn = make_mod_button("plume-panel-privacy");
            set_btn_text(&btn, "󰍬", vertical);
            btn.set_tooltip_text(Some("Микрофон используется"));
            widgets.privacy_btn = Some(btn.clone());
            Some(btn.upcast())
        }
        "tray" => {
            let bx = gtk::Box::new(orient, 4);
            bx.add_css_class("plume-panel-tray");
            widgets.tray_box = Some(bx.clone());
            Some(bx.upcast())
        }
        "settings" => {
            let btn = make_mod_button("plume-panel-icon");
            set_btn_text(&btn, "󰒓", vertical);
            btn.set_tooltip_text(Some("Быстрые настройки  ·  Super+A"));
            btn.connect_clicked(|_| {
                plume::start(c"plume-control", None);
            });
            let right = gtk::GestureClick::new();
            right.set_button(3);
            right.connect_pressed(|_, _, _, _| {
                plume::start(c"plume-settings", None);
            });
            btn.add_controller(right);
            Some(btn.upcast())
        }
        "power" => {
            let btn = make_mod_button("plume-panel-power");
            btn.add_css_class("plume-panel-icon");
            set_btn_text(&btn, "󰐥", vertical);
            btn.set_tooltip_text(Some("Сеанс и питание"));
            btn.connect_clicked(|_| {
                plume::start(c"plume-power", None);
            });
            Some(btn.upcast())
        }
        "sep1" | "sep2" => {
            let g = separator_glyph(&cfg.separator_style);
            let lbl = gtk::Label::new(Some(if g.is_empty() { "|" } else { g }));
            lbl.add_css_class("plume-panel-sep");
            Some(lbl.upcast())
        }
        _ => None,
    }
}

pub fn update_clock(shared: &Rc<SharedData>, widgets: &PanelWidgets) {
    if let Some(ref lbl) = widgets.clock_label {
        let cfg = shared.cfg.borrow();
        let vertical = widgets.vertical;
        let short = vertical || widgets.compact;
        lbl.set_text(&format_clock_now(&cfg, short, vertical));
        if let Some(btn) = lbl.parent().and_downcast::<gtk::Button>() {
            btn.set_tooltip_text(Some(&format_clock_tooltip()));
        }
    }
}

pub fn update_widgets(shared: &Rc<SharedData>, widgets: &PanelWidgets) {
    let cfg = shared.cfg.borrow().clone();
    let vertical = widgets.vertical;
    let short = vertical || widgets.compact;
    let scale_f = cfg.scale.clamp(75, 150) as f64 / 100.0;

    // Workspaces
    let active_ws = shared.active_ws.get();
    for (idx, btn) in &widgets.ws_buttons {
        let active = active_ws == idx - 1;
        apply_ws_button(btn, *idx, active, &cfg.ws_style, scale_f);
        set_class(btn, "active", active);
    }

    // Taskbar (character-safe truncation, respects dock-hidden coupling and diffs state)
    if let Some(ref bx) = widgets.taskbar_box {
        let show_tb = if cfg.taskbar_only_when_dock_hidden {
            shared.dock_hidden.get()
        } else {
            cfg.contains_module("taskbar")
        };
        bx.set_visible(show_tb);
        if show_tb {
            let windows: Vec<toplevel::Window> = shared
                .tracker
                .borrow()
                .as_ref()
                .map(Tracker::windows)
                .unwrap_or_default()
                .into_iter()
                .filter(|w| w.parent.is_none() && w.app_id != "xdg-desktop-portal-gtk")
                .collect();
            let tb_style = cfg.taskbar_style.as_str();
            let max_len = cfg.taskbar_max_len.clamp(8, 40) as usize;
            let icon_px = (18.0 * scale_f).round().max(12.0) as i32;
            let key: TaskbarKey = (
                tb_style.to_owned(),
                max_len,
                icon_px,
                windows
                    .iter()
                    .map(|w| (w.id, w.app_id.clone(), w.title.clone(), w.active, w.minimized))
                    .collect(),
            );
            if widgets.taskbar_rendered.borrow().as_ref() != Some(&key) {
                widgets.taskbar_rendered.replace(Some(key));
                while let Some(child) = bx.first_child() {
                    bx.remove(&child);
                }
                let display = WidgetExt::display(bx);
                let theme = gtk::IconTheme::for_display(&display);

                for win in windows {
                    let btn = gtk::Button::new();
                    btn.add_css_class("plume-panel-task");
                    btn.set_has_frame(false);
                    btn.set_can_focus(false);
                    set_class(&btn, "active", win.active);
                    set_class(&btn, "minimized", win.minimized);
                    btn.set_tooltip_text(Some(&win.title));

                    let raw_title = if win.title.is_empty() {
                        &win.app_id
                    } else {
                        &win.title
                    };
                    let short_title = truncate_chars(raw_title, max_len);
                    let row = gtk::Box::new(Orientation::Horizontal, 6);
                    row.set_valign(Align::Center);
                    if matches!(tb_style, "icons" | "both") || vertical {
                        row.append(&desktop_icon_for_app(&theme, &win.app_id, icon_px));
                    }
                    if matches!(tb_style, "titles" | "both") && !vertical {
                        let lbl = gtk::Label::new(Some(&short_title));
                        lbl.set_ellipsize(pango::EllipsizeMode::None);
                        row.append(&lbl);
                    }
                    btn.set_child(Some(&row));

                    let win_id = win.id;
                    let s_click = Rc::downgrade(shared);
                    btn.connect_clicked(move |_| {
                        if let Some(s) = s_click.upgrade()
                            && let Some(ref tracker) = *s.tracker.borrow()
                        {
                            let cur = tracker.windows().into_iter().find(|w| w.id == win_id);
                            if let Some(w) = cur {
                                if w.minimized {
                                    tracker.minimize(win_id, false);
                                    tracker.activate(win_id);
                                } else if w.active {
                                    tracker.minimize(win_id, true);
                                } else {
                                    tracker.activate(win_id);
                                }
                            } else {
                                tracker.activate(win_id);
                            }
                        }
                    });
                    let mid = gtk::GestureClick::new();
                    mid.set_button(2);
                    let s_mid = Rc::downgrade(shared);
                    mid.connect_pressed(move |_, _, _, _| {
                        if let Some(s) = s_mid.upgrade()
                            && let Some(ref tracker) = *s.tracker.borrow()
                        {
                            tracker.close(win_id);
                        }
                    });
                    btn.add_controller(mid);
                    bx.append(&btn);
                }
            }
        }
    }

    // Clock
    if let Some(ref lbl) = widgets.clock_label {
        lbl.set_text(&format_clock_now(&cfg, short, vertical));
        if let Some(btn) = lbl.parent().and_downcast::<gtk::Button>() {
            btn.set_tooltip_text(Some(&format_clock_tooltip()));
        }
    }

    // Memory
    if let Some(ref btn) = widgets.mem_btn {
        let mem = shared.mem.borrow();
        let text = format_memory_text(&mem, &cfg, short, vertical);
        set_btn_text(btn, &text, vertical);
        set_class(btn, "warning", mem.pct >= cfg.memory_warn && mem.pct < cfg.memory_crit);
        set_class(btn, "critical", mem.pct >= cfg.memory_crit);
        btn.set_tooltip_text(Some(&format!(
            "Оперативная память\nЗанято {:.1} из {:.1} ГиБ\nДоступно {:.1} ГиБ",
            mem.used_gib, mem.total_gib, mem.avail_gib
        )));
    }

    // CPU
    if let Some(ref btn) = widgets.cpu_btn {
        let usage = shared.cpu.borrow().usage;
        let text = if vertical {
            format!("ЦП\n{usage}%")
        } else {
            match cfg.cpu_style.as_str() {
                "icon" => format!("󰻠 {usage}%"),
                "percent" => format!("{usage}%"),
                _ => format!("ЦП  {usage}%"),
            }
        };
        set_btn_text(btn, &text, vertical);
        set_class(btn, "warning", (75..92).contains(&usage));
        set_class(btn, "critical", usage >= 92);
    }

    // Temperature
    if let Some(ref btn) = widgets.temp_btn {
        if let Some(temp) = shared.temp_c.get() {
            btn.set_visible(true);
            let icon = if temp >= 82 { "󰸁" } else { "󰔏" };
            set_btn_text(btn, &format!("{icon} {temp}°"), vertical);
            set_class(btn, "critical", temp >= 82);
        } else {
            btn.set_visible(false);
        }
    }

    // Disk
    if let Some(ref btn) = widgets.disk_btn {
        let d = shared.disk.borrow();
        set_btn_text(btn, &format!("󰋊 {}%", d.pct), vertical);
        btn.set_tooltip_text(Some(&format!(
            "{}\nЗанято {:.1} из {:.1} ГиБ\nСвободно {:.1} ГиБ",
            d.path, d.used_gib, d.total_gib, d.free_gib
        )));
    }

    // Backlight
    if let Some(ref btn) = widgets.backlight_btn {
        let bl = shared.backlight.borrow();
        btn.set_visible(bl.present);
        if bl.present {
            let icon = if bl.percent < 34 {
                "󰃞"
            } else if bl.percent < 67 {
                "󰃟"
            } else {
                "󰃠"
            };
            set_btn_text(btn, &format!("{icon} {}%", bl.percent), vertical);
            btn.set_tooltip_text(Some(&format!("Яркость: {}%", bl.percent)));
        }
    }

    // Battery
    if let Some(ref btn) = widgets.bat_btn {
        let bat = shared.bat.borrow();
        btn.set_visible(bat.present);
        if bat.present {
            let icon_only = short || cfg.battery_style == "icon";
            let icon = if bat.charging {
                "󰂄"
            } else if bat.capacity < 15 {
                "󰁺"
            } else if bat.capacity < 35 {
                "󰁼"
            } else if bat.capacity < 60 {
                "󰁾"
            } else if bat.capacity < 85 {
                "󰂀"
            } else {
                "󰁹"
            };
            let text = if icon_only {
                icon.to_owned()
            } else {
                format!("{icon}  {}%", bat.capacity)
            };
            set_btn_text(btn, &text, vertical);
            set_class(btn, "charging", bat.charging);
            set_class(btn, "warning", !bat.charging && bat.capacity <= 25 && bat.capacity > 10);
            set_class(btn, "critical", !bat.charging && bat.capacity <= 10);
            btn.set_tooltip_text(Some(&format!("Батарея: {}%", bat.capacity)));
        }
    }

    // Audio
    if let Some(ref btn) = widgets.audio_btn {
        let dev = shared
            .sound
            .borrow()
            .as_ref()
            .and_then(|s| s.default_full(false));
        if let Some(d) = dev {
            btn.set_visible(true);
            let icon = if d.muted || d.percent == 0 {
                "󰖁"
            } else if d.percent < 34 {
                "󰕿"
            } else if d.percent < 67 {
                "󰖀"
            } else {
                "󰕾"
            };
            let text = if d.muted || short || cfg.audio_style == "icon" {
                icon.to_owned()
            } else {
                format!("{icon}  {}%", d.percent)
            };
            set_btn_text(btn, &text, vertical);
            set_class(btn, "muted", d.muted);
            btn.set_tooltip_text(Some(&format!("{} ({}%)", d.description, d.percent)));
        } else {
            set_btn_text(btn, "󰖁", vertical);
            set_class(btn, "muted", true);
            btn.set_tooltip_text(Some("Аудиоустройство не найдено"));
        }
    }

    // Network
    if let Some(ref btn) = widgets.net_btn {
        let net = shared.net.borrow();
        let icon = if !net.connected {
            "󰤭"
        } else if net.wifi {
            "󰤨"
        } else {
            "󰈀"
        };
        let text = if !short && cfg.network_style == "full" {
            format!("{icon}  {}", net.label)
        } else {
            icon.to_owned()
        };
        set_btn_text(btn, &text, vertical);
        set_class(btn, "disconnected", !net.connected);
        set_class(btn, "plume-panel-icon", short || cfg.network_style != "full");
        btn.set_tooltip_text(Some(&net.tooltip));
    }

    // Keyboard layout
    if let Some(ref btn) = widgets.kbd_btn {
        let kbd = shared.kbd.borrow();
        let text = if kbd.caps {
            format!("{} 󰘲", kbd.code)
        } else {
            kbd.code.clone()
        };
        set_btn_text(btn, &text, vertical);
        set_class(btn, "caps", kbd.caps);
        let mut tip = if kbd.available {
            format!("Раскладка: {}\nКлик — переключить язык", kbd.name)
        } else {
            kbd.name.clone()
        };
        if kbd.caps {
            tip.push_str("\nCaps Lock включён");
        }
        btn.set_tooltip_text(Some(&tip));
    }

    // MPRIS media player
    if let Some(ref bx) = widgets.mpris_box {
        if let Some(st) = shared.mpris.state() {
            bx.set_visible(true);
            if let Some(ref toggle) = widgets.mpris_toggle {
                set_btn_text(toggle, if st.playing { "󰏤" } else { "󰐊" }, vertical);
            }
            let full = st.display_text();
            let tip = if full.is_empty() {
                "Медиаплеер".to_owned()
            } else {
                full.clone()
            };
            bx.set_tooltip_text(Some(&tip));
            if let Some(ref lbl) = widgets.mpris_label {
                let shown = if full.is_empty() {
                    "Плеер".to_owned()
                } else {
                    truncate_chars(&full, if short { 16 } else { 26 })
                };
                lbl.set_text(&shown);
            }
        } else {
            bx.set_visible(false);
        }
    }

    // Privacy indicator
    if let Some(ref btn) = widgets.privacy_btn {
        btn.set_visible(shared.recording.get());
    }

    // System tray
    if let Some(ref bx) = widgets.tray_box {
        let icon_px = (18.0 * scale_f).round().max(12.0) as i32;
        let tray_state = (shared.tray.generation(), icon_px);
        if widgets.tray_rendered.get() != Some(tray_state) && !shared.tray.is_menu_open() {
            widgets.tray_rendered.set(Some(tray_state));
            while let Some(child) = bx.first_child() {
                bx.remove(&child);
            }
            let items = shared.tray.items();
            bx.set_visible(!items.is_empty());
            for item in items {
                let btn = gtk::Button::new();
                btn.add_css_class("plume-panel-tray-item");
                btn.set_has_frame(false);
                btn.set_can_focus(false);
                if item.status == "Passive" {
                    btn.add_css_class("passive");
                } else if item.status == "NeedsAttention" {
                    btn.add_css_class("needs-attention");
                }
                btn.set_child(Some(&item_image(&item, icon_px)));
                let tip = if !item.tooltip.is_empty() {
                    &item.tooltip
                } else {
                    &item.title
                };
                if !tip.is_empty() {
                    btn.set_tooltip_text(Some(tip));
                }
                let tray_c = shared.tray.clone();
                let it_c = item.clone();
                btn.connect_clicked(move |b| {
                    tray_c.activate(&it_c, b.upcast_ref(), 0, 0);
                });
                let mid = gtk::GestureClick::new();
                mid.set_button(2);
                let tray_m = shared.tray.clone();
                let it_m = item.clone();
                mid.connect_pressed(move |_, _, _, _| {
                    tray_m.secondary_activate(&it_m, 0, 0);
                });
                btn.add_controller(mid);
                let right = gtk::GestureClick::new();
                right.set_button(3);
                let tray_r = shared.tray.clone();
                let it_r = item.clone();
                let btn_w = btn.downgrade();
                right.connect_pressed(move |_, _, _, _| {
                    if let Some(b) = btn_w.upgrade() {
                        tray_r.context_menu(&it_r, b.upcast_ref(), 0, 0);
                    }
                });
                btn.add_controller(right);
                bx.append(&btn);
            }
        }
    }
}
