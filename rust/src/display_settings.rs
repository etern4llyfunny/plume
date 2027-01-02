//! Display settings page (pure Rust replacement for `plume-display-settings.c`).

use crate::{label, query_always, ui};
use gtk::{gdk, gio, glib, pango, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const TRANSFORMS: &[&str] = &[
    "normal",
    "90",
    "180",
    "270",
    "flipped",
    "flipped-90",
    "flipped-180",
    "flipped-270",
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Mode {
    width: i32,
    height: i32,
    mhz: i32,
}

impl Mode {
    fn same_size(self, other: Self) -> bool {
        self.width == other.width && self.height == other.height
    }
}

struct Displays {
    page: glib::WeakRef<gtk::ScrolledWindow>,
    bx: gtk::Box,
    list: gtk::Box,
    status: gtk::Label,
    save: gtk::Button,
    trial: RefCell<Option<gio::Subprocess>>,
    confirm: RefCell<Option<gio::Cancellable>>,
    monitors_watch: RefCell<Option<(gio::ListModel, glib::SignalHandlerId)>>,
    loading: Cell<bool>,
    dirty: Cell<bool>,
    preserve_status: Cell<bool>,
}

impl Drop for Displays {
    fn drop(&mut self) {
        if let Some((model, id)) = self.monitors_watch.borrow_mut().take() {
            model.disconnect(id);
        }
    }
}

struct Selection {
    displays: std::rc::Weak<Displays>,
    output: String,
    current: Mode,
    modes: Vec<Mode>,
    resolutions: Vec<Mode>,
    rates: RefCell<Vec<Mode>>,
    size: glib::WeakRef<gtk::DropDown>,
    rate: glib::WeakRef<gtk::DropDown>,
    apply: glib::WeakRef<gtk::Button>,
}

fn format_hz(mhz: i32) -> String {
    let hz = f64::from(mhz) / 1000.0;
    let rounded = format!("{hz:.6}");
    let trimmed = rounded.trim_end_matches('0').trim_end_matches('.');
    format!("{trimmed} Гц")
}

impl Displays {
    fn set_status(&self, text: &str) {
        self.status.set_text(text);
        self.status.set_visible(!text.is_empty());
    }

    fn preview(self: &Rc<Self>, output: &str, key: &str, value: &str) {
        if self.trial.borrow().is_some() || self.loading.get() {
            return;
        }
        let Ok(proc) = gio::Subprocess::newv(
            &[
                std::ffi::OsStr::new("plume-displays"),
                std::ffi::OsStr::new("try"),
                std::ffi::OsStr::new(output),
                std::ffi::OsStr::new(key),
                std::ffi::OsStr::new(value),
            ],
            gio::SubprocessFlags::STDIN_PIPE | gio::SubprocessFlags::STDOUT_PIPE,
        ) else {
            self.set_status("Служба настройки дисплеев недоступна");
            return;
        };
        let Some(stdout) = proc.stdout_pipe() else {
            if let Some(pipe) = proc.stdin_pipe() {
                let _ = pipe.close(gio::Cancellable::NONE);
            }
            proc.force_exit();
            proc.wait_async(gio::Cancellable::NONE, |_| {});
            self.set_status("Не удалось запустить проверку режима");
            return;
        };
        *self.trial.borrow_mut() = Some(proc.clone());
        self.bx.set_sensitive(false);
        self.set_status("Проверка нового режима…");
        let stream = gio::DataInputStream::new(&stdout);
        let this = self.clone();
        stream.read_line_async(glib::Priority::DEFAULT, gio::Cancellable::NONE, move |res| {
            let line = res
                .ok()
                .and_then(|bytes| String::from_utf8(bytes?.to_vec()).ok());
            let root = this
                .page
                .upgrade()
                .and_then(|p| p.root())
                .and_downcast::<gtk::Window>();
            if let (Some(root), Some(line_text)) = (root, line.as_deref())
                && line_text == "ready"
            {
                if let (Some(display), Some(surface)) = (gdk::Display::default(), root.surface())
                    && let Some(monitor) = display.monitor_at_surface(&surface)
                {
                    let bounds = monitor.geometry();
                    if bounds.width() < root.width() + 100 || bounds.height() < root.height() + 100 {
                        root.maximize();
                    }
                }
                let dialog = gtk::AlertDialog::builder()
                    .message("Оставить настройки экрана?")
                    .detail("Через 15 секунд прежние параметры вернутся автоматически.")
                    .buttons(["Вернуть", "Оставить"])
                    .cancel_button(0)
                    .default_button(0)
                    .build();
                let cancel = gio::Cancellable::new();
                *this.confirm.borrow_mut() = Some(cancel.clone());
                let this_ans = this.clone();
                dialog.choose(Some(&root), Some(&cancel), move |answer| {
                    let answer = answer.unwrap_or(0);
                    let canceled = this_ans
                        .confirm
                        .borrow()
                        .as_ref()
                        .is_none_or(|c| c.is_cancelled());
                    if canceled {
                        return;
                    }
                    if let Some(trial) = this_ans.trial.borrow().as_ref()
                        && let Some(pipe) = trial.stdin_pipe()
                    {
                        if answer == 1 {
                            let _ = pipe.write_all(b"1", gio::Cancellable::NONE);
                        }
                        let _ = pipe.close(gio::Cancellable::NONE);
                    }
                });
            } else if let Some(trial) = this.trial.borrow().as_ref()
                && let Some(pipe) = trial.stdin_pipe()
            {
                let _ = pipe.close(gio::Cancellable::NONE);
            }
            let this_wait = this.clone();
            if let Some(trial) = this.trial.borrow().clone() {
                trial.wait_check_async(gio::Cancellable::NONE, move |wait_res| {
                    let ok = wait_res.is_ok();
                    if let Some(c) = this_wait.confirm.borrow_mut().take() {
                        c.cancel();
                    }
                    this_wait.trial.borrow_mut().take();
                    if this_wait.page.upgrade().is_none_or(|p| p.root().is_none()) {
                        return;
                    }
                    this_wait.bx.set_sensitive(true);
                    if !ok {
                        this_wait.preserve_status.set(true);
                    }
                    this_wait.set_status(if ok {
                        ""
                    } else {
                        "Не удалось изменить режим дисплея. Проверьте подключение."
                    });
                    this_wait.refresh();
                });
            }
        });
    }

    fn refresh(self: &Rc<Self>) {
        if self.trial.borrow().is_some() {
            return;
        }
        if self.loading.get() {
            self.dirty.set(true);
            return;
        }
        self.loading.set(true);
        self.dirty.set(false);
        self.list.set_sensitive(false);
        let Some(page) = self.page.upgrade() else {
            self.loading.set(false);
            return;
        };
        let this = self.clone();
        query_always(&page, &["plume-displays", "list"], move |output, rooted| {
            this.listed(output.as_deref(), rooted);
        });
    }

    fn listed(self: &Rc<Self>, output: Option<&str>, rooted: bool) {
        self.loading.set(false);
        if !rooted {
            self.dirty.set(false);
            self.list.set_sensitive(true);
            return;
        }
        if self.dirty.get() {
            self.refresh();
            return;
        }
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let mut count = 0usize;
        if let Some(output) = output {
            let info = glib::KeyFile::new();
            if info.load_from_data(output, glib::KeyFileFlags::NONE).is_ok() {
                let groups: Vec<_> = info
                    .groups()
                    .into_iter()
                    .filter(|g| info.string(g, "name").is_ok_and(|n| !n.is_empty()))
                    .collect();
                count = groups.len();
                let active = groups
                    .iter()
                    .filter(|g| info.boolean(g, "enabled").unwrap_or(false))
                    .count();
                for group in &groups {
                    self.append_output(&info, group, active);
                }
            }
        }
        let preserve = self.preserve_status.replace(false);
        if self.list.first_child().is_none() {
            if let Some(display) = gdk::Display::default() {
                let monitors = display.monitors();
                for i in 0..monitors.n_items() {
                    if let Some(monitor) = monitors.item(i).and_downcast::<gdk::Monitor>() {
                        let model = monitor
                            .model()
                            .map(|m| m.to_string())
                            .unwrap_or_else(|| "Экран".to_owned());
                        let geom = monitor.geometry();
                        let detail = format!("{} × {}  ·  Только просмотр", geom.width(), geom.height());
                        self.list.append(&output_card(&model, &detail));
                    }
                }
            }
            self.set_status("Не удалось получить режимы экрана. Проверьте установку wlr-randr.");
        } else if !preserve {
            self.set_status("");
        }
        let nested = std::env::var_os("PLUME_NESTED").as_deref() == Some("1".as_ref());
        self.save.set_visible(count > 1 && !nested);
        self.list.set_sensitive(true);
    }

    fn append_output(self: &Rc<Self>, info: &glib::KeyFile, group: &str, active_count: usize) {
        let Ok(name) = info.string(group, "name") else {
            return;
        };
        if name.is_empty() {
            return;
        }
        let name = name.to_string();
        let model = info.string(group, "title").ok().map(|s| s.to_string());
        let title = match model.as_deref() {
            Some(m) if !m.is_empty() => format!("{m} · {name}"),
            _ => name.clone(),
        };

        if !info.boolean(group, "enabled").unwrap_or(false) {
            let card = output_card(&title, "Выключен");
            self.output_button(&card, &name, false);
            self.list.append(&card);
            return;
        }

        let scale = info.double(group, "scale").unwrap_or(1.0);
        let current = info
            .integer_list(group, "current")
            .ok()
            .filter(|v| v.len() == 3)
            .map(|v| Mode {
                width: v[0],
                height: v[1],
                mhz: v[2],
            })
            .unwrap_or_default();

        let mut text = String::new();
        if current.width != 0 {
            text.push_str(&format!("{} × {}  ·  ", current.width, current.height));
        }
        if current.mhz != 0 {
            text.push_str(&format!("{}  ·  ", format_hz(current.mhz)));
        }
        text.push_str(&format!("Масштаб {:.0}%", scale * 100.0));

        let card = output_card(&title, &text);
        if active_count > 1 {
            self.output_button(&card, &name, true);
        }
        self.list.append(&card);

        let raw_modes = info.integer_list(group, "modes").unwrap_or_default();
        if current.mhz != 0 && raw_modes.len() >= 3 {
            let mut modes = Vec::new();
            let mut resolutions: Vec<Mode> = Vec::new();
            let sizes = gtk::StringList::new(&[]);
            let mut selected = 0u32;
            for chunk in raw_modes.as_chunks::<3>().0 {
                let mode = Mode {
                    width: chunk[0],
                    height: chunk[1],
                    mhz: chunk[2],
                };
                modes.push(mode);
                let idx = if let Some(pos) = resolutions.iter().position(|m| m.same_size(mode)) {
                    pos
                } else {
                    let pos = resolutions.len();
                    resolutions.push(mode);
                    sizes.append(&format!("{} × {}", mode.width, mode.height));
                    pos
                };
                if mode.same_size(current) {
                    selected = idx as u32;
                }
            }

            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let size = gtk::DropDown::new(Some(sizes), gtk::Expression::NONE);
            size.set_selected(selected);
            let rate = gtk::DropDown::new(None::<gio::ListModel>, gtk::Expression::NONE);
            size.set_hexpand(true);
            rate.set_hexpand(true);
            size.update_property(&[gtk::accessible::Property::Label("Разрешение")]);
            rate.update_property(&[gtk::accessible::Property::Label("Частота")]);
            let apply = gtk::Button::with_label("Применить");
            apply.add_css_class("ps-btn-primary");
            row.append(&size);
            row.append(&rate);
            row.append(&apply);
            card.append(&row);

            let size_w = glib::WeakRef::new();
            size_w.set(Some(&size));
            let rate_w = glib::WeakRef::new();
            rate_w.set(Some(&rate));
            let apply_w = glib::WeakRef::new();
            apply_w.set(Some(&apply));
            let sel = Rc::new(Selection {
                displays: Rc::downgrade(self),
                output: name.clone(),
                current,
                modes,
                resolutions,
                rates: RefCell::new(Vec::new()),
                size: size_w,
                rate: rate_w,
                apply: apply_w,
            });

            let sel_size = sel.clone();
            size.connect_selected_notify(move |_| update_rates(&sel_size));
            let sel_rate = sel.clone();
            rate.connect_selected_notify(move |_| update_apply_sensitive(&sel_rate));
            let sel_apply = sel.clone();
            apply.connect_clicked(move |_| {
                let Some(rate_dd) = sel_apply.rate.upgrade() else {
                    return;
                };
                let idx = rate_dd.selected() as usize;
                let mode = sel_apply.rates.borrow().get(idx).copied();
                if let Some(mode) = mode
                    && let Some(displays) = sel_apply.displays.upgrade()
                {
                    let value = format!(
                        "{}x{}@{}.{:03}Hz",
                        mode.width,
                        mode.height,
                        mode.mhz / 1000,
                        mode.mhz % 1000
                    );
                    displays.preview(&sel_apply.output, "mode", &value);
                }
            });
            update_rates(&sel);
        }

        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let lbl = label("Масштаб", "ps-card-title");
        lbl.set_hexpand(true);
        row.append(&lbl);
        for &sc in &["1", "1.25", "1.5", "1.75", "2"] {
            let val: f64 = sc.parse().unwrap_or(1.0);
            let active = (scale - val).abs() < 0.01;
            let btn = gtk::Button::with_label(&format!("{:.0}%", val * 100.0));
            btn.add_css_class("ps-btn");
            if active {
                btn.add_css_class("ps-choice");
            }
            btn.update_state(&[gtk::accessible::State::Pressed(if active {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            })]);
            if !active {
                let this = Rc::downgrade(self);
                let out_name = name.clone();
                btn.connect_clicked(move |_| {
                    if let Some(d) = this.upgrade() {
                        d.preview(&out_name, "scale", sc);
                    }
                });
            }
            row.append(&btn);
        }
        card.append(&row);

        let angles = [
            "Обычная",
            "90°",
            "180°",
            "270°",
            "Зеркально",
            "Зеркально, 90°",
            "Зеркально, 180°",
            "Зеркально, 270°",
        ];
        let transform = info.string(group, "transform").ok().map(|s| s.to_string());
        let rotation = gtk::DropDown::from_strings(&angles);
        if let Some(tr) = transform.as_deref()
            && let Some(pos) = TRANSFORMS.iter().position(|&t| t == tr)
        {
            rotation.set_selected(pos as u32);
        }
        let this = Rc::downgrade(self);
        let out_name = name.clone();
        rotation.connect_selected_notify(move |dd| {
            let idx = dd.selected() as usize;
            if let Some(&tr) = TRANSFORMS.get(idx)
                && let Some(d) = this.upgrade()
            {
                d.preview(&out_name, "transform", tr);
            }
        });
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let lbl = label("Ориентация", "ps-card-title");
        lbl.set_mnemonic_widget(Some(&rotation));
        lbl.set_hexpand(true);
        row.append(&lbl);
        row.append(&rotation);
        card.append(&row);
    }

    fn output_button(self: &Rc<Self>, card: &gtk::Box, name: &str, enabled: bool) {
        let btn = gtk::Button::with_label(if enabled { "Выключить" } else { "Включить" });
        btn.add_css_class("ps-btn");
        btn.set_valign(gtk::Align::Center);
        let this = Rc::downgrade(self);
        let out = name.to_owned();
        let val = if enabled { "off" } else { "on" };
        btn.connect_clicked(move |_| {
            if let Some(d) = this.upgrade() {
                d.preview(&out, "enabled", val);
            }
        });
        if let Some(head) = card.first_child().and_downcast::<gtk::Box>() {
            head.append(&btn);
        }
    }
}

fn update_apply_sensitive(s: &Selection) {
    let (Some(rate_dd), Some(apply_btn)) = (s.rate.upgrade(), s.apply.upgrade()) else {
        return;
    };
    let idx = rate_dd.selected() as usize;
    let changed = s
        .rates
        .borrow()
        .get(idx)
        .is_some_and(|mode| !mode.same_size(s.current) || mode.mhz != s.current.mhz);
    apply_btn.set_sensitive(changed);
}

fn update_rates(s: &Selection) {
    let (Some(size_dd), Some(rate_dd)) = (s.size.upgrade(), s.rate.upgrade()) else {
        return;
    };
    let idx = size_dd.selected() as usize;
    let Some(&size) = s.resolutions.get(idx) else {
        return;
    };
    let rates_list = gtk::StringList::new(&[]);
    let mut rates = s.rates.borrow_mut();
    rates.clear();
    let mut selected = 0u32;
    for &mode in &s.modes {
        if !mode.same_size(size) {
            continue;
        }
        rates_list.append(&format_hz(mode.mhz));
        if mode.mhz == s.current.mhz {
            selected = rates.len() as u32;
        }
        rates.push(mode);
    }
    drop(rates);
    rate_dd.set_model(Some(&rates_list));
    rate_dd.set_selected(selected);
    update_apply_sensitive(s);
}

fn output_card(name: &str, subtitle: &str) -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 16);
    card.add_css_class("ps-card");
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let icon = gtk::Image::from_icon_name("video-display-symbolic");
    icon.set_pixel_size(24);
    icon.add_css_class("ps-tool-icon");
    head.append(&icon);

    let labels = gtk::Box::new(gtk::Orientation::Vertical, 4);
    labels.set_hexpand(true);
    let title = label(name, "ps-card-title");
    title.set_ellipsize(pango::EllipsizeMode::End);
    labels.append(&title);
    let detail = label(subtitle, "ps-muted");
    detail.set_wrap(true);
    labels.append(&detail);
    head.append(&labels);
    card.append(&head);
    card
}

pub fn page() -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    let page = gtk::ScrolledWindow::new();
    let bx = gtk::Box::new(gtk::Orientation::Vertical, 16);
    bx.add_css_class("ps-page");
    page.set_child(Some(&bx));

    let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let title = label("Дисплеи", "ps-title");
    title.set_hexpand(true);
    head.append(&title);

    let refresh_btn = ui::icon_button("view-refresh-symbolic", "Обновить");
    head.append(&refresh_btn);

    let layout = gtk::Button::with_label("Расположить экраны…");
    layout.add_css_class("ps-btn");
    head.append(&layout);
    bx.append(&head);

    let list = gtk::Box::new(gtk::Orientation::Vertical, 12);
    bx.append(&list);

    let save = gtk::Button::with_label("Запомнить расположение");
    save.set_halign(gtk::Align::End);
    save.add_css_class("ps-btn");
    save.set_visible(false);
    bx.append(&save);

    let status = label("", "ps-muted");
    status.set_wrap(true);
    bx.append(&status);

    let page_weak = glib::WeakRef::new();
    page_weak.set(Some(&page));
    let displays = Rc::new(Displays {
        page: page_weak,
        bx,
        list,
        status,
        save: save.clone(),
        trial: RefCell::new(None),
        confirm: RefCell::new(None),
        monitors_watch: RefCell::new(None),
        loading: Cell::new(false),
        dirty: Cell::new(false),
        preserve_status: Cell::new(false),
    });

    let d_ref = Rc::downgrade(&displays);
    refresh_btn.connect_clicked(move |_| {
        if let Some(d) = d_ref.upgrade() {
            d.refresh();
        }
    });

    let d_layout = Rc::downgrade(&displays);
    layout.connect_clicked(move |btn| {
        let Some(d_layout) = d_layout.upgrade() else {
            return;
        };
        let Ok(proc) = gio::Subprocess::newv(
            &[std::ffi::OsStr::new("wdisplays")],
            gio::SubprocessFlags::NONE,
        ) else {
            d_layout.set_status("Для расположения экранов установите wdisplays");
            return;
        };
        btn.set_sensitive(false);
        let btn_weak = btn.downgrade();
        let d_done = Rc::downgrade(&d_layout);
        proc.wait_check_async(gio::Cancellable::NONE, move |wait_res| {
            if let Some(b) = btn_weak.upgrade() {
                b.set_sensitive(true);
            }
            let Some(d_done) = d_done.upgrade() else {
                return;
            };
            if wait_res.is_err() {
                d_done.refresh();
                return;
            }
            let nested = std::env::var_os("PLUME_NESTED").as_deref() == Some("1".as_ref());
            if nested {
                d_done.refresh();
                return;
            }
            if let Some(page) = d_done.page.upgrade() {
                let d_after = Rc::downgrade(&d_done);
                query_always(&page, &["plume-displays", "save"], move |output, rooted| {
                    if let Some(d_after) = d_after.upgrade()
                        && rooted
                    {
                        if output.is_some() {
                            d_after.set_status("Расположение сохранено");
                            d_after.preserve_status.set(true);
                        }
                        d_after.refresh();
                    }
                });
            }
        });
    });

    let d_save = Rc::downgrade(&displays);
    save.connect_clicked(move |btn| {
        btn.set_sensitive(false);
        let d_done = d_save.clone();
        query_always(btn, &["plume-displays", "save"], move |output, rooted| {
            if let Some(d_done) = d_done.upgrade() {
                d_done.save.set_sensitive(true);
                if !rooted {
                    return;
                }
                d_done.set_status(if output.is_some() {
                    "Расположение сохранено"
                } else {
                    "Не удалось сохранить расположение"
                });
                d_done.preserve_status.set(true);
                d_done.refresh();
            }
        });
    });

    if let Some(display) = gdk::Display::default() {
        let model = display.monitors();
        let weak = Rc::downgrade(&displays);
        let id = model.connect_items_changed(move |_, _, _, _| {
            if let Some(d) = weak.upgrade() {
                d.refresh();
            }
        });
        *displays.monitors_watch.borrow_mut() = Some((model, id));
    }

    // SAFETY: store Rc<Displays> on `page` so `refresh_page` can borrow it; steal on destroy to break cycle.
    unsafe { page.set_data("plume-displays", displays) };
    page.connect_destroy(|w| unsafe {
        let _ = w.steal_data::<Rc<Displays>>("plume-displays");
    });
    page.upcast()
}

pub fn refresh_page(page: &gtk::Widget) {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: `page` was constructed by `display_settings::page()`.
    if let Some(ptr) = unsafe { page.data::<Rc<Displays>>("plume-displays") } {
        let displays = unsafe { ptr.as_ref().clone() };
        displays.refresh();
    }
}
