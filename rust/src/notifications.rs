//! Mako notification center & Do Not Disturb switch (pure Rust replacement for `plume-notifications.c`).

use crate::{label, query, query_always, ui};
use gtk::{gio, glib, pango, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const SERVICE: &str = "org.freedesktop.Notifications";
const OBJECT: &str = "/fr/emersion/Mako";
const INTERFACE: &str = "fr.emersion.Mako";

fn read_quiet(toggle: &gtk::Switch, status: &gtk::Label, epoch: &Rc<Cell<u64>>, busy: &Rc<Cell<bool>>) {
    if busy.get() {
        return;
    }
    let my_epoch = epoch.get().wrapping_add(1);
    epoch.set(my_epoch);
    let epoch_ref = epoch.clone();
    let busy_ref = busy.clone();
    let toggle_ref = toggle.clone();
    let status_ref = status.clone();
    query(toggle, &["makoctl", "mode"], move |output| {
        if busy_ref.get() || epoch_ref.get() != my_epoch {
            return;
        }
        let quiet = output
            .as_deref()
            .is_some_and(|o| o.lines().any(|l| l.trim() == "do-not-disturb"));
        toggle_ref.set_sensitive(false);
        toggle_ref.set_active(quiet);
        toggle_ref.set_sensitive(output.is_some());
        status_ref.set_text(if output.is_none() {
            "Служба недоступна"
        } else if quiet {
            "Баннеры скрыты"
        } else {
            "Баннеры включены"
        });
    });
}

pub fn quiet_switch(status: &gtk::Label) -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    let toggle = gtk::Switch::new();
    toggle.set_valign(gtk::Align::Center);
    toggle.set_sensitive(false);
    toggle.update_property(&[gtk::accessible::Property::Label("Не беспокоить")]);
    let epoch = Rc::new(Cell::new(0u64));
    let busy = Rc::new(Cell::new(false));

    let status_toggle = status.clone();
    let epoch_toggle = epoch.clone();
    let busy_toggle = busy.clone();
    toggle.connect_active_notify(move |sw| {
        if !sw.is_sensitive() {
            return;
        }
        let state = sw.is_active();
        sw.set_sensitive(false);
        busy_toggle.set(true);
        epoch_toggle.set(epoch_toggle.get().wrapping_add(1));
        let sw_done = sw.clone();
        let st_done = status_toggle.clone();
        let epoch_done = epoch_toggle.clone();
        let busy_done = busy_toggle.clone();
        query_always(
            sw,
            &[
                "makoctl",
                "mode",
                if state { "-a" } else { "-r" },
                "do-not-disturb",
            ],
            move |output, rooted| {
                busy_done.set(false);
                if !rooted {
                    return;
                }
                if output.is_none() {
                    sw_done.set_sensitive(false);
                    sw_done.set_active(!state);
                    sw_done.set_sensitive(true);
                    st_done.set_text("Не удалось переключить режим");
                    return;
                }
                read_quiet(&sw_done, &st_done, &epoch_done, &busy_done);
            },
        );
    });

    let connected = Rc::new(Cell::new(false));
    let status_map = status.clone();
    toggle.connect_map(move |sw| {
        if !connected.get()
            && let Some(root) = sw.root().and_downcast::<gtk::Window>()
        {
            connected.set(true);
            let sw_weak = sw.downgrade();
            let st_weak = status_map.downgrade();
            let epoch_win = epoch.clone();
            let busy_win = busy.clone();
            root.connect_is_active_notify(move |win| {
                if win.is_active()
                    && let (Some(sw), Some(st)) = (sw_weak.upgrade(), st_weak.upgrade())
                    && sw.is_mapped()
                {
                    read_quiet(&sw, &st, &epoch_win, &busy_win);
                }
            });
        }
        read_quiet(sw, &status_map, &epoch, &busy);
    });

    toggle.upcast()
}

struct Center {
    view: glib::WeakRef<gtk::Box>,
    list: gtk::Box,
    empty: gtk::Label,
    restore: gtk::Button,
    dismiss: gtk::Button,
    bus: Option<gio::DBusConnection>,
    active: RefCell<Option<glib::Variant>>,
    _subscription: RefCell<Option<gio::SignalSubscription>>,
    loading: Cell<bool>,
    again: Cell<bool>,
}

fn message_label(value: &str, style: &str, lines: i32, allow_markup: bool) -> gtk::Label {
    let plain = if allow_markup && value.len() < 65536 {
        pango::parse_markup(value, '\0')
            .ok()
            .map(|(_, text, _)| text.to_string())
    } else {
        None
    };
    let lbl = label(plain.as_deref().unwrap_or(value), style);
    lbl.set_wrap(lines > 1);
    lbl.set_wrap_mode(pango::WrapMode::WordChar);
    lbl.set_ellipsize(pango::EllipsizeMode::End);
    lbl.set_lines(lines);
    lbl.set_max_width_chars(32);
    lbl.set_hexpand(true);
    lbl
}

fn action_button(
    center: &Rc<Center>,
    icon: &str,
    title: &str,
    action: &'static str,
    id: u32,
) -> gtk::Button {
    let button = ui::icon_button(icon, title);
    let weak = Rc::downgrade(center);
    button.connect_clicked(move |_| {
        let Some(center) = weak.upgrade() else {
            return;
        };
        let number = id.to_string();
        let mut args: Vec<&str> = vec!["makoctl", action];
        if id != 0 {
            args.push("-n");
            args.push(&number);
        } else if action == "dismiss" {
            args.push("-a");
        }
        let weak_done = Rc::downgrade(&center);
        if let Some(view) = center.view.upgrade() {
            query(&view, &args, move |_| {
                if let Some(center) = weak_done.upgrade() {
                    refresh(&center);
                }
            });
        }
        if action == "invoke"
            && let Some(root) = center.view.upgrade().and_then(|v| v.root()).and_downcast::<gtk::Window>()
        {
            root.close();
        }
    });
    button
}

fn lookup_str(dict: &glib::Variant, key: &str) -> String {
    let dict = glib::VariantDict::new(Some(dict));
    dict.lookup::<String>(key)
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn lookup_u32(dict: &glib::Variant, key: &str) -> u32 {
    let dict = glib::VariantDict::new(Some(dict));
    dict.lookup::<u32>(key).ok().flatten().unwrap_or(0)
}

fn append_message(center: &Rc<Center>, item: &glib::Variant, active: bool) {
    let app = lookup_str(item, "app-name");
    let summary = lookup_str(item, "summary");
    let body = lookup_str(item, "body");
    let id = lookup_u32(item, "id");

    let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
    card.add_css_class("notice");
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let app_name = if app.is_empty() {
        "Уведомление"
    } else {
        app.as_str()
    };
    head.append(&message_label(app_name, "plume-muted", 1, false));
    if active && id != 0 {
        let dict = glib::VariantDict::new(Some(item));
        if let Some(actions) = dict.lookup_value("actions", Some(glib::VariantTy::new("a{ss}").unwrap()))
            && let Some(map) = actions.get::<std::collections::HashMap<String, String>>()
            && let Some(title) = map.get("default")
        {
            let label = if title.is_empty() {
                "Открыть"
            } else {
                title.as_str()
            };
            head.append(&action_button(
                center,
                "go-next-symbolic",
                label,
                "invoke",
                id,
            ));
        }
        head.append(&action_button(
            center,
            "window-close-symbolic",
            "Закрыть уведомление",
            "dismiss",
            id,
        ));
    }
    card.append(&head);
    if !summary.is_empty() {
        card.append(&message_label(&summary, "plume-title", 2, false));
    }
    if !body.is_empty() {
        card.append(&message_label(&body, "notice-body", 4, true));
    }
    center.list.append(&card);
}

fn append_group(center: &Rc<Center>, reply: Option<&glib::Variant>, active: bool) -> usize {
    let Some(reply) = reply else {
        return 0;
    };
    let expected = glib::VariantTy::new("(aa{sv})").unwrap();
    if !reply.is_type(expected) {
        return 0;
    }
    let items = reply.child_value(0);
    let count = items.n_children().min(40);
    if count > 0 && !active {
        let heading = label("Недавние", "section-label");
        if center.list.first_child().is_some() {
            heading.set_margin_top(8);
        }
        center.list.append(&heading);
    }
    for i in 0..count {
        let item = items.child_value(i);
        append_message(center, &item, active);
    }
    count
}

fn refresh(center: &Rc<Center>) {
    let Some(bus) = center.bus.clone() else {
        return;
    };
    if center.loading.get() {
        center.again.set(true);
        return;
    }
    center.loading.set(true);
    center.again.set(false);
    let center_ref = center.clone();
    let reply_ty = glib::VariantTy::new("(aa{sv})").unwrap();
    bus.call(
        Some(SERVICE),
        OBJECT,
        INTERFACE,
        "ListNotifications",
        None,
        Some(reply_ty),
        gio::DBusCallFlags::NO_AUTO_START,
        2000,
        gio::Cancellable::NONE,
        move |res| {
            *center_ref.active.borrow_mut() = res.ok();
            let Some(bus) = center_ref.bus.clone() else {
                return;
            };
            let center_done = center_ref.clone();
            bus.call(
                Some(SERVICE),
                OBJECT,
                INTERFACE,
                "ListHistory",
                None,
                Some(glib::VariantTy::new("(aa{sv})").unwrap()),
                gio::DBusCallFlags::NO_AUTO_START,
                2000,
                gio::Cancellable::NONE,
                move |hist_res| {
                    let reply = hist_res.ok();
                    center_done.loading.set(false);
                    let active_var = center_done.active.borrow_mut().take();
                    if center_done.view.upgrade().is_none_or(|v| v.root().is_none()) {
                        center_done.again.set(false);
                        return;
                    }
                    while let Some(child) = center_done.list.first_child() {
                        center_done.list.remove(&child);
                    }
                    let active = append_group(&center_done, active_var.as_ref(), true);
                    let history = append_group(&center_done, reply.as_ref(), false);
                    center_done.dismiss.set_sensitive(active > 0);
                    center_done.restore.set_sensitive(history > 0);
                    center_done.empty.set_visible(active == 0 && history == 0);
                    center_done.empty.set_text(if active_var.is_some() || reply.is_some() {
                        "Пока нет уведомлений"
                    } else {
                        "Служба уведомлений недоступна"
                    });
                    if center_done.again.get() {
                        refresh(&center_done);
                    }
                },
            );
        },
    );
}

pub fn notification_list() -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    let view = gtk::Box::new(gtk::Orientation::Vertical, 8);
    view.set_size_request(304, -1);

    let head = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let title = label("Уведомления", "plume-heading");
    title.set_hexpand(true);
    head.append(&title);

    let list = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let bus = gio::Application::default().and_then(|app| app.dbus_connection());
    let empty = gtk::Label::new(Some(if bus.is_some() {
        "Загрузка уведомлений…"
    } else {
        "Служба уведомлений недоступна"
    }));
    empty.set_wrap(true);
    empty.set_justify(gtk::Justification::Center);
    empty.add_css_class("plume-muted");

    let restore = ui::icon_button("edit-undo-symbolic", "Вернуть последнее");
    let dismiss = ui::icon_button("edit-clear-all-symbolic", "Закрыть все");
    restore.set_sensitive(false);
    dismiss.set_sensitive(false);

    let view_weak = glib::WeakRef::new();
    view_weak.set(Some(&view));
    let center = Rc::new(Center {
        view: view_weak,
        list: list.clone(),
        empty: empty.clone(),
        restore: restore.clone(),
        dismiss: dismiss.clone(),
        bus: bus.clone(),
        active: RefCell::new(None),
        _subscription: RefCell::new(None),
        loading: Cell::new(false),
        again: Cell::new(false),
    });

    let weak_r = Rc::downgrade(&center);
    restore.connect_clicked(move |_| {
        if let Some(c) = weak_r.upgrade()
            && let Some(view) = c.view.upgrade()
        {
            let weak_done = Rc::downgrade(&c);
            query(&view, &["makoctl", "restore"], move |_| {
                if let Some(c) = weak_done.upgrade() {
                    refresh(&c);
                }
            });
        }
    });
    let weak_d = Rc::downgrade(&center);
    dismiss.connect_clicked(move |_| {
        if let Some(c) = weak_d.upgrade()
            && let Some(view) = c.view.upgrade()
        {
            let weak_done = Rc::downgrade(&c);
            query(&view, &["makoctl", "dismiss", "-a"], move |_| {
                if let Some(c) = weak_done.upgrade() {
                    refresh(&c);
                }
            });
        }
    });

    head.append(&restore);
    head.append(&dismiss);
    view.append(&head);

    let overlay = gtk::Overlay::new();
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_min_content_height(150);
    scroll.set_vexpand(true);
    scroll.set_child(Some(&list));
    overlay.set_child(Some(&scroll));
    overlay.add_overlay(&empty);
    view.append(&overlay);

    if let Some(bus) = bus {
        let weak = Rc::downgrade(&center);
        let sub = bus.subscribe_to_signal(
            Some(SERVICE),
            Some("org.freedesktop.DBus.Properties"),
            Some("PropertiesChanged"),
            Some(OBJECT),
            Some(INTERFACE),
            gio::DBusSignalFlags::NONE,
            move |_| {
                if let Some(c) = weak.upgrade()
                    && c.view.upgrade().is_some_and(|v| v.is_mapped())
                {
                    refresh(&c);
                }
            },
        );
        *center._subscription.borrow_mut() = Some(sub);
    }

    let weak_map = Rc::downgrade(&center);
    view.connect_map(move |_| {
        if let Some(c) = weak_map.upgrade()
            && c.bus.is_some()
        {
            refresh(&c);
        }
    });

    // Keep Center alive without a strong view -> Center -> view cycle.
    // SAFETY: private key on `view` drops `Rc<Center>` when `view` is finalized;
    // release early on destroy so `view` can finish finalizing.
    unsafe { view.set_data("plume-center", center) };
    view.connect_destroy(|w| unsafe {
        let _ = w.steal_data::<Rc<Center>>("plume-center");
    });
    view.upcast()
}
