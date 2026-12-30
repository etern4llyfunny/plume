//! Backlight brightness slider (pure Rust replacement for `plume-brightness.c`).

use crate::{label, query, query_always};
use gtk::{gio, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub fn percent(output: &str) -> Option<i32> {
    if output.is_empty() {
        return None;
    }
    let fields: Vec<&str> = output.splitn(5, ',').collect();
    if fields.len() != 5 || fields[1] != "backlight" {
        return None;
    }
    let pct_str = fields[3].strip_suffix('%')?;
    if !pct_str.bytes().next().is_some_and(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: u64 = pct_str.parse().ok()?;
    (value <= 100).then_some(value as i32)
}

struct Brightness {
    bx: glib::WeakRef<gtk::Box>,
    scale: gtk::Scale,
    value: gtk::Label,
    error: gtk::Label,
    pending: RefCell<Option<glib::SourceId>>,
    syncing: Cell<bool>,
    saving: Cell<bool>,
    changed: Cell<bool>,
    last_percent: Cell<Option<i32>>,
}

impl Drop for Brightness {
    fn drop(&mut self) {
        if let Some(id) = self.pending.borrow_mut().take() {
            id.remove();
        }
    }
}

impl Brightness {
    fn show(&self, pct: i32) {
        self.value.set_text(&format!("{pct}%"));
    }

    fn read_level(&self, output: Option<&str>) {
        let Some(pct) = output.and_then(percent) else {
            return;
        };
        self.last_percent.set(Some(pct));
        self.syncing.set(true);
        self.scale.set_value(f64::from(pct));
        self.show(pct);
        if let Some(bx) = self.bx.upgrade() {
            bx.set_visible(true);
        }
        self.syncing.set(false);
    }

    fn apply(self: &Rc<Self>) {
        self.pending.borrow_mut().take();
        self.saving.set(true);
        self.changed.set(false);
        let pct = self.scale.value().round() as i32;
        let value = format!("{pct}%");
        let weak = Rc::downgrade(self);
        query_always(
            &self.scale,
            &["brightnessctl", "-c", "backlight", "-m", "set", &value],
            move |output, rooted| {
                let Some(light) = weak.upgrade() else {
                    return;
                };
                light.saving.set(false);
                if light.changed.get() {
                    if rooted {
                        light.apply();
                    } else {
                        light.flush_detached();
                    }
                    return;
                }
                if !rooted {
                    return;
                }
                let ok = output.as_deref().and_then(percent).is_some();
                light.error.set_visible(!ok);
                if ok {
                    light.read_level(output.as_deref());
                } else if let Some(prev) = light.last_percent.get() {
                    light.syncing.set(true);
                    light.scale.set_value(f64::from(prev));
                    light.show(prev);
                    light.syncing.set(false);
                }
            },
        );
    }

    fn flush_detached(&self) {
        self.changed.set(false);
        let pct = self.scale.value().round() as i32;
        let value = format!("{pct}%");
        let launcher = gio::SubprocessLauncher::new(
            gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE,
        );
        let args = [
            std::ffi::OsStr::new("brightnessctl"),
            std::ffi::OsStr::new("-c"),
            std::ffi::OsStr::new("backlight"),
            std::ffi::OsStr::new("-m"),
            std::ffi::OsStr::new("set"),
            std::ffi::OsStr::new(&value),
        ];
        let _ = launcher.spawn(&args);
    }
}

pub fn widget(compact: bool) -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 6);
    bx.set_visible(false);
    if !compact {
        bx.add_css_class("audio-section");
        bx.append(&label("Яркость экрана", "plume-title"));
    }

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let image = gtk::Image::from_icon_name("display-brightness-symbolic");
    image.set_size_request(34, -1);
    row.append(&image);

    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 1.0, 100.0, 1.0);
    scale.set_hexpand(true);
    scale.set_round_digits(0);
    scale.update_property(&[gtk::accessible::Property::Label("Яркость экрана")]);
    row.append(&scale);

    let value = label("", "audio-value");
    value.set_xalign(1.0);
    row.append(&value);
    bx.append(&row);

    let error = label("Не удалось изменить яркость", "error");
    error.set_visible(false);
    bx.append(&error);

    let bx_weak = glib::WeakRef::new();
    bx_weak.set(Some(&bx));
    let light = Rc::new(Brightness {
        bx: bx_weak,
        scale: scale.clone(),
        value,
        error,
        pending: RefCell::new(None),
        syncing: Cell::new(false),
        saving: Cell::new(false),
        changed: Cell::new(false),
        last_percent: Cell::new(None),
    });

    let weak_ch = Rc::downgrade(&light);
    scale.connect_value_changed(move |sc| {
        let Some(light) = weak_ch.upgrade() else {
            return;
        };
        if light.syncing.get() {
            return;
        }
        light.show(sc.value().round() as i32);
        light.changed.set(true);
        if light.pending.borrow().is_none() && !light.saving.get() {
            let weak_t = Rc::downgrade(&light);
            let id = glib::timeout_add_local_once(std::time::Duration::from_millis(65), move || {
                if let Some(light) = weak_t.upgrade() {
                    light.apply();
                }
            });
            *light.pending.borrow_mut() = Some(id);
        }
    });

    let weak_unmap = Rc::downgrade(&light);
    bx.connect_unmap(move |_| {
        let Some(light) = weak_unmap.upgrade() else {
            return;
        };
        if let Some(id) = light.pending.borrow_mut().take() {
            id.remove();
        }
        if light.changed.get() {
            if light.saving.get() {
                light.flush_detached();
            } else {
                light.apply();
            }
        }
    });

    let weak_init = Rc::downgrade(&light);
    query(
        &scale,
        &["brightnessctl", "-c", "backlight", "-m"],
        move |output| {
            if let Some(light) = weak_init.upgrade() {
                light.read_level(output.as_deref());
            }
        },
    );

    // SAFETY: keeps Brightness alive for `bx`'s lifetime; steal on destroy to break cycle.
    unsafe { bx.set_data("plume-brightness", light) };
    bx.connect_destroy(|w| unsafe {
        let _ = w.steal_data::<Rc<Brightness>>("plume-brightness");
    });
    bx.upcast()
}
