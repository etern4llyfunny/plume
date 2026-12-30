use super::{
    SettingsApp,
    model::{
        DEFAULT_APPS, PRIVACY_DELAYS, WELLBEING_INTERVALS, config_dir, load_keyfile,
        parse_workspace_index, safe_desktop_filename, write_private_file,
    },
    widgets::{
        clear_box, launch_tool, make_field_header, make_section_title,
        run_command_background, run_command_capture, run_command_success, set_choice, setting_row,
        setting_with_hint, settings_page, shortcut_label, show_error,
    },
};
use gtk::{Align, Orientation, PolicyType, gio, glib, pango, prelude::*};
use std::{cell::RefCell, fs, rc::Rc};

pub fn refresh_workspaces(app: &Rc<SettingsApp>) {
    if app.workspace_pending.get() {
        return;
    }
    let Some(lbl) = app.workspace_status_label.borrow().clone() else {
        return;
    };
    app.workspace_pending.set(true);
    let app_weak = Rc::downgrade(app);
    plume::query(&lbl, &["plume-ws", "current"], move |output| {
        let Some(app) = app_weak.upgrade() else {
            return;
        };
        app.workspace_pending.set(false);
        let active = output.as_deref().and_then(parse_workspace_index);
        for (i, slot) in app.workspace_buttons.borrow().iter().enumerate() {
            if let Some(btn) = slot.as_ref() {
                set_choice(btn, active == Some(i));
                btn.set_sensitive(active.is_some());
            }
        }
        if let Some(status) = app.workspace_status_label.borrow().as_ref() {
            status.set_text(&match active {
                Some(idx) => format!("Текущий рабочий стол — {}", idx + 1),
                None => "Рабочие столы недоступны".to_owned(),
            });
        }
    });
}

pub fn build_multitasking_page(app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    let (scroll, container) = settings_page();
    container.append(&make_section_title("Окна и рабочие столы"));

    let card = gtk::Box::new(Orientation::Vertical, 12);
    card.add_css_class("ps-card");
    card.append(&plume::label("Рабочие столы", "ps-card-title"));
    let status = plume::label("Проверка рабочего стола…", "ps-muted");
    card.append(&status);
    let workspaces = gtk::Box::new(Orientation::Horizontal, 8);
    let mut buttons = [const { None }; 5];
    for (i, slot) in buttons.iter_mut().enumerate() {
        let index = (i + 1).to_string();
        let btn = gtk::Button::with_label(&index);
        btn.add_css_class("ps-btn");
        btn.add_css_class("ps-workspace");
        btn.set_sensitive(false);
        btn.connect_clicked(glib::clone!(
            #[weak]
            app,
            move |_| {
                if app.workspace_pending.get() {
                    return;
                }
                let Some(lbl) = app.workspace_status_label.borrow().clone() else {
                    return;
                };
                app.workspace_pending.set(true);
                let app_weak = Rc::downgrade(&app);
                plume::query(&lbl, &["plume-ws", "set", &index], move |output| {
                    let Some(app) = app_weak.upgrade() else {
                        return;
                    };
                    app.workspace_pending.set(false);
                    if output.is_some() {
                        refresh_workspaces(&app);
                    } else if let Some(lbl) = app.workspace_status_label.borrow().as_ref() {
                        lbl.set_text("Не удалось переключить рабочий стол");
                    }
                });
            }
        ));
        workspaces.append(&btn);
        *slot = Some(btn);
    }
    let refresh = gtk::Button::with_label("Обновить");
    refresh.add_css_class("ps-btn");
    refresh.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| refresh_workspaces(&app)
    ));
    workspaces.append(&refresh);
    card.append(&workspaces);
    container.append(&card);

    app.workspace_status_label.replace(Some(status));
    app.workspace_buttons.replace(buttons);

    let shortcuts = gtk::Box::new(Orientation::Vertical, 6);
    shortcuts.add_css_class("ps-card");
    let sc_head = gtk::Box::new(Orientation::Horizontal, 8);
    let title = plume::label("Сочетания клавиш", "ps-card-title");
    title.set_hexpand(true);
    sc_head.append(&title);
    let btn_reset_all = gtk::Button::with_label("Сбросить все");
    btn_reset_all.add_css_class("ps-btn");
    btn_reset_all.add_css_class("ps-btn-sm");
    sc_head.append(&btn_reset_all);
    shortcuts.append(&sc_head);
    let sc_status = plume::label(
        "Нажмите на сочетание и введите новую комбинацию. Esc — отмена.",
        "ps-muted",
    );
    sc_status.set_wrap(true);
    shortcuts.append(&sc_status);

    let overrides = std::rc::Rc::new(std::cell::RefCell::new(plume::keybindings::load_overrides()));
    let capturing: std::rc::Rc<std::cell::RefCell<Option<&'static str>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    type ShortcutRow = (&'static plume::keybindings::ShortcutDef, gtk::Button, gtk::Button);
    let sc_buttons: std::rc::Rc<std::cell::RefCell<Vec<ShortcutRow>>> =
        std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));

    let refresh_shortcuts = {
        let overrides = overrides.clone();
        let capturing = capturing.clone();
        let sc_buttons = sc_buttons.clone();
        let app_weak = std::rc::Rc::downgrade(app);
        std::rc::Rc::new(move || {
            let map = overrides.borrow();
            let active_id = *capturing.borrow();
            if let Some(a) = app_weak.upgrade() {
                a.capturing_shortcut.set(active_id.is_some());
            }
            for (def, btn, reset_btn) in sc_buttons.borrow().iter() {
                if active_id == Some(def.id) {
                    btn.set_label("Нажмите клавиши…");
                    btn.add_css_class("ps-btn-primary");
                } else {
                    let eff = plume::keybindings::effective_binding(def, &map);
                    btn.set_label(&plume::keybindings::format_binding(&eff));
                    btn.remove_css_class("ps-btn-primary");
                }
                let is_custom = map.get(def.id).is_some_and(|v| v != def.default_binding);
                reset_btn.set_sensitive(is_custom);
            }
        })
    };
    let app_destroy = std::rc::Rc::downgrade(app);
    shortcuts.connect_destroy(move |_| {
        if let Some(a) = app_destroy.upgrade() {
            a.capturing_shortcut.set(false);
        }
    });

    let apply_shortcuts = {
        let overrides = overrides.clone();
        let sc_status = sc_status.clone();
        std::rc::Rc::new(move |changed_id: Option<&str>| -> bool {
            let map = overrides.borrow();
            if let Err(err) = plume::keybindings::save_overrides(&map) {
                sc_status.set_text(&format!("Не удалось сохранить: {err}"));
                return false;
            }
            if let Some(cid) = changed_id
                && let Some(def) = plume::keybindings::SHORTCUTS.iter().find(|d| d.id == cid)
            {
                let cur = plume::keybindings::effective_binding(def, &map);
                let live_ok = std::env::var_os("PLUME_RUNTIME").is_some();
                if live_ok {
                    let _ = plume::start(c"plume-apply-theme", Some(c"--keybindings"));
                }
                if let Some(conflict) = plume::keybindings::SHORTCUTS.iter().find(|other| {
                    other.id != def.id && plume::keybindings::effective_binding(other, &map) == cur
                }) {
                    sc_status.set_text(&format!(
                        "Сохранено, но совпадает с «{}»",
                        conflict.label
                    ));
                } else if live_ok {
                    sc_status.set_text("Сочетание применено в текущем сеансе");
                } else {
                    sc_status.set_text("Сохранено. Применится при входе в Plume.");
                }
            } else if std::env::var_os("PLUME_RUNTIME").is_some() {
                let _ = plume::start(c"plume-apply-theme", Some(c"--keybindings"));
                sc_status.set_text("Все сочетания сброшены и применены");
            } else {
                sc_status.set_text("Все сочетания сброшены");
            }
            true
        })
    };

    for def in plume::keybindings::SHORTCUTS {
        let row = gtk::Box::new(Orientation::Horizontal, 8);
        row.add_css_class("ps-shortcut");
        let action = plume::label(def.label, "");
        action.set_wrap(true);
        action.set_hexpand(true);
        row.append(&action);

        let bind_btn = gtk::Button::new();
        bind_btn.add_css_class("ps-btn");
        bind_btn.add_css_class("ps-btn-sm");
        let reset_btn = plume::icon_button(c"edit-undo-symbolic", c"Вернуть стандартное сочетание");
        reset_btn.add_css_class("ps-btn");
        reset_btn.add_css_class("ps-btn-sm");

        let cap_c = capturing.clone();
        let ref_c = refresh_shortcuts.clone();
        let st_c = sc_status.clone();
        bind_btn.connect_clicked(move |b| {
            let next = if *cap_c.borrow() == Some(def.id) {
                None
            } else {
                Some(def.id)
            };
            cap_c.replace(next);
            ref_c();
            if next.is_some() {
                b.grab_focus();
                st_c.set_text(&format!(
                    "Введите сочетание для «{}». Esc — отмена.",
                    def.label
                ));
            } else {
                st_c.set_text("Выбор сочетания отменён");
            }
        });

        let key_ctl = gtk::EventControllerKey::new();
        let cap_k = capturing.clone();
        let ov_k = overrides.clone();
        let ref_k = refresh_shortcuts.clone();
        let app_k = apply_shortcuts.clone();
        let st_k = sc_status.clone();
        key_ctl.connect_key_pressed(move |_, keyval, keycode, mods| {
            if *cap_k.borrow() != Some(def.id) {
                return glib::Propagation::Proceed;
            }
            if keyval == gtk::gdk::Key::Escape {
                cap_k.replace(None);
                ref_k();
                st_k.set_text("Выбор сочетания отменён");
                return glib::Propagation::Stop;
            }
            let name = keyval.name();
            let ctrl = mods.contains(gtk::gdk::ModifierType::CONTROL_MASK);
            let alt = mods.contains(gtk::gdk::ModifierType::ALT_MASK);
            let shift = mods.contains(gtk::gdk::ModifierType::SHIFT_MASK);
            let super_k = mods.contains(gtk::gdk::ModifierType::SUPER_MASK)
                || mods.contains(gtk::gdk::ModifierType::META_MASK);
            if let Some(binding) = plume::keybindings::evdev_keycode_to_wayfire(
                keycode,
                name.as_deref(),
                ctrl,
                alt,
                shift,
                super_k,
            ) {
                let prev = ov_k.borrow().clone();
                {
                    let mut map = ov_k.borrow_mut();
                    if binding == def.default_binding {
                        map.remove(def.id);
                    } else {
                        map.insert(def.id.to_owned(), binding);
                    }
                }
                cap_k.replace(None);
                if !app_k(Some(def.id)) {
                    ov_k.replace(prev);
                }
                ref_k();
            }
            glib::Propagation::Stop
        });
        let focus_ctl = gtk::EventControllerFocus::new();
        let cap_f = capturing.clone();
        let ref_f = refresh_shortcuts.clone();
        let st_f = sc_status.clone();
        focus_ctl.connect_leave(move |_| {
            if *cap_f.borrow() == Some(def.id) {
                cap_f.replace(None);
                ref_f();
                st_f.set_text("Выбор сочетания отменён");
            }
        });
        bind_btn.add_controller(focus_ctl);
        bind_btn.add_controller(key_ctl);

        let ov_r = overrides.clone();
        let cap_r = capturing.clone();
        let ref_r = refresh_shortcuts.clone();
        let app_r = apply_shortcuts.clone();
        reset_btn.connect_clicked(move |_| {
            cap_r.replace(None);
            let prev = ov_r.borrow().clone();
            ov_r.borrow_mut().remove(def.id);
            if !app_r(Some(def.id)) {
                ov_r.replace(prev);
            }
            ref_r();
        });

        row.append(&bind_btn);
        row.append(&reset_btn);
        shortcuts.append(&row);
        sc_buttons.borrow_mut().push((def, bind_btn, reset_btn));
    }

    for (action_text, mouse_hint) in [
        ("Переместить окно", "Super + левая кнопка мыши"),
        ("Изменить размер окна", "Super + правая кнопка мыши"),
    ] {
        let row = gtk::Box::new(Orientation::Horizontal, 8);
        row.add_css_class("ps-shortcut");
        let action = plume::label(action_text, "");
        action.set_hexpand(true);
        row.append(&action);
        row.append(&shortcut_label(mouse_hint));
        shortcuts.append(&row);
    }

    let ov_all = overrides.clone();
    let cap_all = capturing.clone();
    let ref_all = refresh_shortcuts.clone();
    let app_all = apply_shortcuts.clone();
    btn_reset_all.connect_clicked(move |_| {
        cap_all.replace(None);
        let prev = ov_all.borrow().clone();
        ov_all.borrow_mut().clear();
        if !app_all(None) {
            ov_all.replace(prev);
        }
        ref_all();
    });
    refresh_shortcuts();
    container.append(&shortcuts);

    let grid_card = gtk::Box::new(Orientation::Vertical, 8);
    grid_card.add_css_class("ps-card");
    grid_card.append(&make_field_header(
        "Тайлинг окон",
        Some("Поведение сетки при привязке окон к половинам и четвертям экрана"),
    ));
    let grid_prefs = plume::runtime::preferences("grid.ini");
    let grid_types = ["crossfade", "none"];
    let grid_labels = ["Плавное затухание (crossfade)", "Без анимации (none)"];
    let grid_dd = gtk::DropDown::from_strings(&grid_labels);
    let cur_type = grid_prefs.get("type").map(String::as_str).unwrap_or("crossfade");
    grid_dd.set_selected(if cur_type == "none" { 1 } else { 0 });
    let grid_status = plume::label("", "ps-muted");
    grid_status.set_visible(false);
    grid_dd.connect_selected_notify(glib::clone!(
        #[weak]
        grid_status,
        move |dd| {
            let val = grid_types.get(dd.selected() as usize).copied().unwrap_or("crossfade");
            let body = format!("type={val}\n");
            if write_private_file(&config_dir().join("grid.ini"), &body).is_ok() {
                if std::env::var_os("PLUME_RUNTIME").is_some() {
                    let _ = plume::start(c"plume-apply-theme", Some(c"--windows"));
                    grid_status.set_text("Анимация сетки применена");
                } else {
                    grid_status.set_text("Сохранено");
                }
                grid_status.set_visible(true);
            }
        }
    ));
    setting_row(&grid_card, "Анимация сетки", &grid_dd);
    grid_card.append(&grid_status);
    container.append(&grid_card);

    scroll
}

fn shortcut_header(title: &str, hint: &str, keys: &str) -> gtk::Box {
    let header = gtk::Box::new(Orientation::Vertical, 4);
    header.append(&make_section_title(title));
    let row = gtk::Box::new(Orientation::Horizontal, 8);
    let label = plume::label(hint, "ps-muted");
    label.set_wrap(true);
    row.append(&label);
    row.append(&shortcut_label(keys));
    header.append(&row);
    header
}

pub fn build_notifications_page(_app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    let (scroll, container) = settings_page();
    container.append(&shortcut_header(
        "Уведомления",
        "Календарь и история уведомлений",
        "Super + N",
    ));

    let dnd_card = gtk::Box::new(Orientation::Horizontal, 12);
    dnd_card.add_css_class("ps-card");
    let dnd_text = gtk::Box::new(Orientation::Vertical, 2);
    dnd_text.set_hexpand(true);
    dnd_text.append(&plume::label("Не беспокоить", "ps-card-title"));
    let status = plume::label("Проверка…", "ps-muted");
    dnd_text.append(&status);
    dnd_card.append(&dnd_text);
    dnd_card.append(&plume::quiet_switch(&status));
    container.append(&dnd_card);

    let actions = gtk::Box::new(Orientation::Vertical, 12);
    actions.add_css_class("ps-card");
    actions.append(&make_field_header(
        "Баннеры",
        Some("Закрытые уведомления хранятся до конца сеанса"),
    ));
    let buttons = gtk::Box::new(Orientation::Horizontal, 8);
    let test = gtk::Button::with_label("Тестовое уведомление");
    test.add_css_class("ps-btn-primary");
    test.connect_clicked(|_| {
        let _ = run_command_background(&["notify-send", "Plume", "Тестовое уведомление"]);
    });
    let dismiss = gtk::Button::with_label("Закрыть все");
    dismiss.add_css_class("ps-btn");
    dismiss.connect_clicked(|_| {
        let _ = run_command_background(&["makoctl", "dismiss", "-a"]);
    });
    let restore = gtk::Button::with_label("Вернуть последнее");
    restore.add_css_class("ps-btn");
    restore.connect_clicked(|_| {
        let _ = run_command_background(&["makoctl", "restore"]);
    });
    buttons.append(&test);
    buttons.append(&dismiss);
    buttons.append(&restore);
    actions.append(&buttons);
    container.append(&actions);

    let style_card = gtk::Box::new(Orientation::Vertical, 8);
    style_card.add_css_class("ps-card");
    style_card.append(&make_field_header(
        "Оформление баннеров",
        Some("Позиция, прозрачность, скругление и время показа уведомлений mako"),
    ));
    let n_prefs = plume::runtime::preferences("notifications.ini");
    let anchors = ["top-right", "top-left", "bottom-right", "bottom-left", "top-center"];
    let anchor_labels = ["Справа сверху", "Слева сверху", "Справа снизу", "Слева снизу", "По центру сверху"];
    let anchor_dd = gtk::DropDown::from_strings(&anchor_labels);
    let cur_anchor = n_prefs.get("anchor").map(String::as_str).unwrap_or("top-right");
    anchor_dd.set_selected(
        anchors.iter().position(|a| *a == cur_anchor).unwrap_or(0) as u32,
    );

    let opacity_sc = gtk::Scale::with_range(Orientation::Horizontal, 50.0, 100.0, 5.0);
    opacity_sc.set_size_request(208, -1);
    opacity_sc.set_draw_value(true);
    opacity_sc.set_value_pos(gtk::PositionType::Right);
    opacity_sc.set_format_value_func(|_, v| format!("{:.0}%", v));
    opacity_sc.set_value(
        n_prefs
            .get("opacity")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(100.0)
            .clamp(50.0, 100.0),
    );

    let radius_sc = gtk::Scale::with_range(Orientation::Horizontal, 0.0, 20.0, 1.0);
    radius_sc.set_size_request(208, -1);
    radius_sc.set_draw_value(true);
    radius_sc.set_value_pos(gtk::PositionType::Right);
    radius_sc.set_format_value_func(|_, v| format!("{:.0} px", v));
    radius_sc.set_value(
        n_prefs
            .get("radius")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(12.0)
            .clamp(0.0, 20.0),
    );

    let timeout_sc = gtk::Scale::with_range(Orientation::Horizontal, 2.0, 15.0, 1.0);
    timeout_sc.set_size_request(208, -1);
    timeout_sc.set_draw_value(true);
    timeout_sc.set_value_pos(gtk::PositionType::Right);
    timeout_sc.set_format_value_func(|_, v| format!("{:.0} с", v));
    timeout_sc.set_value(
        n_prefs
            .get("timeout_secs")
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(5.0)
            .clamp(2.0, 15.0),
    );

    let n_status = plume::label("", "ps-muted");
    n_status.set_visible(false);
    let save_notif = {
        let anchor_dd = anchor_dd.clone();
        let opacity_sc = opacity_sc.clone();
        let radius_sc = radius_sc.clone();
        let timeout_sc = timeout_sc.clone();
        let n_status = n_status.clone();
        Rc::new(move || {
            let anchor = anchors
                .get(anchor_dd.selected() as usize)
                .copied()
                .unwrap_or("top-right");
            let opacity = (opacity_sc.value().round() as i64).clamp(50, 100);
            let radius = (radius_sc.value().round() as i64).clamp(0, 20);
            let timeout = (timeout_sc.value().round() as i64).clamp(2, 15);
            let body = format!(
                "anchor={anchor}\nopacity={opacity}\nradius={radius}\ntimeout_secs={timeout}\n"
            );
            match write_private_file(&config_dir().join("notifications.ini"), &body) {
                Ok(()) => {
                    if std::env::var_os("PLUME_RUNTIME").is_some() {
                        if plume::start(c"plume-apply-theme", None) {
                            n_status.set_text("Оформление баннеров применено");
                        } else {
                            n_status.set_text("Сохранено, но не удалось обновить тему");
                        }
                    } else {
                        n_status.set_text("Сохранено");
                    }
                    n_status.set_visible(true);
                }
                Err(err) => {
                    n_status.set_text(&format!("Не удалось сохранить: {err}"));
                    n_status.set_visible(true);
                }
            }
        })
    };

    let notif_timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
    let schedule_notif = {
        let save_notif = save_notif.clone();
        let notif_timer = notif_timer.clone();
        Rc::new(move || {
            if let Some(id) = notif_timer.borrow_mut().take() {
                id.remove();
            }
            let timer_cb = notif_timer.clone();
            let save_cb = save_notif.clone();
            let id = glib::timeout_add_local_once(std::time::Duration::from_millis(160), move || {
                timer_cb.borrow_mut().take();
                save_cb();
            });
            notif_timer.replace(Some(id));
        })
    };
    let timer_destroy = notif_timer.clone();
    let flush_destroy = save_notif.clone();
    style_card.connect_destroy(move |_| {
        if let Some(id) = timer_destroy.borrow_mut().take() {
            id.remove();
            flush_destroy();
        }
    });

    let s1 = save_notif;
    anchor_dd.connect_selected_notify(move |_| s1());
    let s2 = schedule_notif.clone();
    opacity_sc.connect_value_changed(move |_| s2());
    let s3 = schedule_notif.clone();
    radius_sc.connect_value_changed(move |_| s3());
    let s4 = schedule_notif;
    timeout_sc.connect_value_changed(move |_| s4());

    setting_row(&style_card, "Позиция на экране", &anchor_dd);
    setting_row(&style_card, "Непрозрачность", &opacity_sc);
    setting_row(&style_card, "Скругление углов", &radius_sc);
    setting_row(&style_card, "Время показа", &timeout_sc);
    style_card.append(&n_status);
    container.append(&style_card);

    scroll
}

fn refresh_autostart(app: &Rc<SettingsApp>) {
    let Some(list) = app.autostart_list.borrow().clone() else {
        return;
    };
    clear_box(&list);
    let entries = plume::startup_items();
    let total = entries.len();
    let mut enabled = 0usize;
    for item in entries {
        if item.enabled {
            enabled += 1;
        }
        let name = item.app.display_name().to_string();
        let row = gtk::Box::new(Orientation::Horizontal, 12);
        row.add_css_class("ps-card");
        let image = item
            .app
            .icon()
            .map_or_else(
                || gtk::Image::from_icon_name("application-x-executable-symbolic"),
                |icon| gtk::Image::from_gicon(&icon),
            );
        image.set_pixel_size(28);
        row.append(&image);
        let text = gtk::Box::new(Orientation::Vertical, 4);
        text.set_hexpand(true);
        let title = plume::label(&name, "ps-card-title");
        title.set_ellipsize(pango::EllipsizeMode::End);
        if let Some(cmd) = item.app.commandline() {
            title.set_tooltip_text(Some(&cmd.to_string_lossy()));
        }
        let origin = if item.system {
            "Системное"
        } else {
            "Пользовательское"
        };
        let state = format!(
            "{origin} · {}",
            if item.enabled {
                "Включено"
            } else {
                "Отключено"
            }
        );
        text.append(&title);
        text.append(&plume::label(&state, "ps-muted"));
        row.append(&text);

        let toggle = gtk::Button::with_label(if item.enabled {
            "Отключить"
        } else {
            "Включить"
        });
        toggle.add_css_class("ps-btn");
        toggle.set_valign(Align::Center);
        let filename = item.filename.clone();
        let system = item.system;
        let next = !item.enabled;
        toggle.connect_clicked(glib::clone!(
            #[weak]
            app,
            move |_| {
                if let Err(err) = plume::startup_toggle(&filename, system, next) {
                    show_error(&app, err.message());
                }
                refresh_autostart(&app);
            }
        ));
        row.append(&toggle);

        if !item.system {
            let remove = plume::icon_button(c"user-trash-symbolic", c"Убрать из автозапуска");
            let filename = item.filename;
            remove.connect_clicked(glib::clone!(
                #[weak]
                app,
                move |_| {
                    let Some(win) = app.window.borrow().clone() else {
                        return;
                    };
                    let dialog = gtk::AlertDialog::builder()
                        .message(format!("Убрать «{name}» из автозапуска?"))
                        .detail("Будет удалена только пользовательская запись автозапуска.")
                        .buttons(["Отмена", "Убрать"])
                        .cancel_button(0)
                        .default_button(0)
                        .build();
                    let file_path = glib::user_config_dir().join("autostart").join(&filename);
                    dialog.choose(Some(&win), gio::Cancellable::NONE, glib::clone!(
                        #[weak]
                        app,
                        move |res| {
                            if res == Ok(1) {
                                if let Err(err) = fs::remove_file(&file_path) {
                                    show_error(&app, &err.to_string());
                                }
                                refresh_autostart(&app);
                            }
                        }
                    ));
                }
            ));
            row.append(&remove);
        }
        list.append(&row);
    }
    if let Some(status) = app.autostart_status_label.borrow().as_ref() {
        status.set_text(&if total > 0 {
            format!("Включено {enabled} из {total}")
        } else {
            "В автозапуске пока нет приложений".to_owned()
        });
    }
}

pub fn refresh_applications(app: &Rc<SettingsApp>) {
    for (slot, group) in app
        .default_app_labels
        .borrow()
        .iter()
        .zip(DEFAULT_APPS)
    {
        if let Some(label) = slot.as_ref() {
            let info = gio::AppInfo::default_for_type(group.types[0], false);
            label.set_text(&info.map_or_else(
                || "Не выбрано".to_owned(),
                |app_info| app_info.display_name().to_string(),
            ));
        }
    }
    refresh_autostart(app);
}

fn open_default_app_chooser(app: &Rc<SettingsApp>, group_idx: usize) {
    let Some(parent) = app.window.borrow().clone() else {
        return;
    };
    let group = &DEFAULT_APPS[group_idx];
    let mut apps = gio::AppInfo::all_for_type(group.types[0]);
    if apps.is_empty() {
        apps = gio::AppInfo::all();
    }
    apps.sort_by(|a, b| {
        a.display_name()
            .to_lowercase()
            .cmp(&b.display_name().to_lowercase())
    });

    let window = plume::dialog_window(&parent, "Выбор приложения по умолчанию", 440, -1);
    let outer = gtk::Box::new(Orientation::Vertical, 12);
    outer.set_margin_top(16);
    outer.set_margin_bottom(16);
    outer.set_margin_start(16);
    outer.set_margin_end(16);
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    scroll.set_propagate_natural_height(true);
    scroll.set_max_content_height(320);
    scroll.set_vexpand(true);
    let list = gtk::Box::new(Orientation::Vertical, 4);
    for info in apps {
        if !info.should_show() {
            continue;
        }
        let choice = gtk::Button::new();
        choice.add_css_class("ps-btn");
        let row = gtk::Box::new(Orientation::Horizontal, 8);
        let img = info
            .icon()
            .map_or_else(
                || gtk::Image::from_icon_name("application-x-executable"),
                |icon| gtk::Image::from_gicon(&icon),
            );
        img.set_pixel_size(24);
        let lbl = gtk::Label::new(Some(&info.display_name()));
        lbl.set_xalign(0.0);
        lbl.set_ellipsize(pango::EllipsizeMode::End);
        lbl.set_hexpand(true);
        row.append(&img);
        row.append(&lbl);
        choice.set_child(Some(&row));
        choice.connect_clicked(glib::clone!(
            #[weak]
            app,
            #[weak]
            window,
            move |_| {
                for mime in group.types {
                    if let Err(err) = info.set_as_default_for_type(mime) {
                        gtk::AlertDialog::builder()
                            .message("Не удалось изменить приложение")
                            .detail(err.message())
                            .build()
                            .show(Some(&window));
                        return;
                    }
                }
                window.destroy();
                refresh_applications(&app);
            }
        ));
        list.append(&choice);
    }
    if list.first_child().is_none() {
        list.append(&plume::label("Подходящих приложений нет", "ps-muted"));
    }
    scroll.set_child(Some(&list));
    outer.append(&scroll);
    let cancel = gtk::Button::with_label("Отмена");
    cancel.add_css_class("ps-btn");
    cancel.set_halign(Align::End);
    cancel.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| window.destroy()
    ));
    outer.append(&cancel);
    window.set_child(Some(&outer));
    window.present();
}

fn open_add_installed_app_dialog(app: &Rc<SettingsApp>) {
    let Some(parent) = app.window.borrow().clone() else {
        return;
    };
    let window = plume::dialog_window(&parent, "Добавить приложение в автозапуск", 420, -1);
    let names = gtk::StringList::new(&[]);
    let mut all = gio::AppInfo::all();
    all.sort_by(|a, b| {
        a.display_name()
            .to_lowercase()
            .cmp(&b.display_name().to_lowercase())
    });
    let apps: Vec<gio::AppInfo> = all
        .into_iter()
        .filter(|a| a.should_show() && a.commandline().is_some())
        .collect();
    for info in &apps {
        names.append(&info.display_name());
    }
    let outer = gtk::Box::new(Orientation::Vertical, 12);
    outer.set_margin_top(20);
    outer.set_margin_bottom(20);
    outer.set_margin_start(20);
    outer.set_margin_end(20);
    let hint = plume::label("Выберите приложение для запуска при входе в Plume", "ps-muted");
    hint.set_wrap(true);
    let dropdown = gtk::DropDown::new(Some(names), None::<gtk::Expression>);
    dropdown.set_enable_search(true);
    dropdown.set_hexpand(true);
    let actions = gtk::Box::new(Orientation::Horizontal, 8);
    actions.set_halign(Align::End);
    let cancel = gtk::Button::with_label("Отмена");
    cancel.add_css_class("ps-btn");
    let ok = gtk::Button::with_label("Добавить");
    ok.add_css_class("ps-btn-primary");
    actions.append(&cancel);
    actions.append(&ok);
    outer.append(&hint);
    outer.append(&dropdown);
    outer.append(&actions);
    window.set_child(Some(&outer));

    cancel.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| window.destroy()
    ));
    ok.connect_clicked(glib::clone!(
        #[weak]
        app,
        #[weak]
        window,
        #[weak]
        dropdown,
        move |_| {
            let idx = dropdown.selected() as usize;
            if let Some(info) = apps.get(idx)
                && let Some(command) = info.commandline()
            {
                let name = info.display_name();
                let id = info.id();
                let filename = safe_desktop_filename(
                    "plume",
                    id.as_deref().unwrap_or_else(|| name.as_str()),
                );
                let terminal = plume::app_runs_in_terminal(info);
                if let Err(err) = plume::startup_create(
                    &filename,
                    &name,
                    &command.to_string_lossy(),
                    terminal,
                ) {
                    let msg = if err.matches(gio::IOErrorEnum::Exists) {
                        "Приложение уже добавлено"
                    } else {
                        err.message()
                    };
                    gtk::AlertDialog::builder()
                        .message(msg)
                        .build()
                        .show(Some(&window));
                    return;
                }
            }
            window.destroy();
            refresh_autostart(&app);
        }
    ));
    window.present();
}

fn open_add_command_dialog(app: &Rc<SettingsApp>) {
    let Some(parent) = app.window.borrow().clone() else {
        return;
    };
    let window = plume::dialog_window(&parent, "Добавить команду в автозапуск", 440, -1);
    let form = gtk::Box::new(Orientation::Vertical, 12);
    form.set_margin_top(20);
    form.set_margin_bottom(20);
    form.set_margin_start(20);
    form.set_margin_end(20);
    let name = gtk::Entry::new();
    name.add_css_class("ps-entry");
    name.set_placeholder_text(Some("Название (например, Синхронизация)"));
    let command = gtk::Entry::new();
    command.add_css_class("ps-entry");
    command.set_placeholder_text(Some("Команда запуска"));
    let terminal = gtk::CheckButton::with_label("Запускать в окне терминала");
    let actions = gtk::Box::new(Orientation::Horizontal, 8);
    actions.set_halign(Align::End);
    let cancel = gtk::Button::with_label("Отмена");
    cancel.add_css_class("ps-btn");
    let ok = gtk::Button::with_label("Добавить");
    ok.add_css_class("ps-btn-primary");
    actions.append(&cancel);
    actions.append(&ok);
    form.append(&name);
    form.append(&command);
    form.append(&terminal);
    form.append(&actions);
    window.set_child(Some(&form));

    cancel.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| window.destroy()
    ));
    ok.connect_clicked(glib::clone!(
        #[weak]
        app,
        #[weak]
        window,
        #[weak]
        name,
        #[weak]
        command,
        #[weak]
        terminal,
        move |_| {
            let n = name.text().trim().to_owned();
            let c = command.text().trim().to_owned();
            if n.is_empty() || c.is_empty() {
                if n.is_empty() {
                    name.grab_focus();
                } else {
                    command.grab_focus();
                }
                return;
            }
            let stamp = format!("command-{}", glib::real_time());
            let filename = safe_desktop_filename("plume", &stamp);
            if let Err(err) = plume::startup_create(&filename, &n, &c, terminal.is_active()) {
                gtk::AlertDialog::builder()
                    .message(err.message())
                    .build()
                    .show(Some(&window));
                return;
            }
            window.destroy();
            refresh_autostart(&app);
        }
    ));
    window.present();
}

pub fn build_applications_page(app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    let (scroll, container) = settings_page();
    container.append(&make_section_title("Приложения"));

    let defaults = gtk::Box::new(Orientation::Vertical, 8);
    defaults.add_css_class("ps-card");
    defaults.add_css_class("ps-defaults");
    defaults.append(&make_field_header(
        "Приложения по умолчанию",
        Some("Браузер открывает ссылки и HTML. Изображения — PNG, JPEG, WebP, GIF и BMP."),
    ));
    let choices = gtk::Box::new(Orientation::Vertical, 0);
    let mut labels = [const { None }; 6];
    for (i, group) in DEFAULT_APPS.iter().enumerate() {
        let row = gtk::Box::new(Orientation::Horizontal, 12);
        let title = plume::label(group.title, "ps-row-label");
        title.set_hexpand(true);
        title.set_wrap(true);
        let current = plume::label("Проверка…", "ps-muted");
        current.set_xalign(1.0);
        current.set_ellipsize(pango::EllipsizeMode::End);
        row.append(&title);
        row.append(&current);
        row.append(&gtk::Image::from_icon_name("go-next-symbolic"));
        let choose = gtk::Button::new();
        choose.set_child(Some(&row));
        choose.add_css_class("ps-default-app");
        choose.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
            title.upcast_ref(),
            current.upcast_ref(),
        ])]);
        choose.connect_clicked(glib::clone!(
            #[weak]
            app,
            move |_| open_default_app_chooser(&app, i)
        ));
        choices.append(&choose);
        labels[i] = Some(current);
    }
    app.default_app_labels.replace(labels);
    defaults.append(&choices);
    container.append(&defaults);

    let terminal = gtk::Button::with_label("Настроить…");
    terminal.add_css_class("ps-btn");
    terminal.connect_clicked(|btn| launch_tool(btn, "plume-terminal", Some("--preferences")));
    let terminal_row = setting_with_hint(
        "Терминал Plume",
        "Шрифт, цвета, прокрутка, оболочка и начальная папка",
        &terminal,
    );
    terminal_row.add_css_class("ps-card");
    container.append(&terminal_row);

    let autostart = gtk::Box::new(Orientation::Vertical, 12);
    autostart.add_css_class("ps-card");
    let nested_hint = if std::env::var("PLUME_NESTED").as_deref() == Ok("1") {
        "Во вложенной сессии приложения не запускаются. Изменения действуют до выхода."
    } else {
        "Приложения из списка откроются при следующем входе в Plume"
    };
    autostart.append(&make_field_header("Автозапуск при входе", Some(nested_hint)));
    let autostart_status = plume::label("Проверка…", "ps-muted");
    let actions = gtk::Box::new(Orientation::Horizontal, 8);
    let add_app = gtk::Button::with_label("Добавить приложение");
    add_app.add_css_class("ps-btn-primary");
    add_app.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| open_add_installed_app_dialog(&app)
    ));
    let add_cmd = gtk::Button::with_label("Добавить команду");
    add_cmd.add_css_class("ps-btn");
    add_cmd.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| open_add_command_dialog(&app)
    ));
    actions.append(&add_app);
    actions.append(&add_cmd);
    autostart.append(&autostart_status);
    autostart.append(&actions);
    container.append(&autostart);

    let autostart_list = gtk::Box::new(Orientation::Vertical, 8);
    container.append(&autostart_list);
    app.autostart_status_label.replace(Some(autostart_status));
    app.autostart_list.replace(Some(autostart_list));
    scroll
}

fn save_search_prefs(app: &SettingsApp) {
    let key = glib::KeyFile::new();
    key.set_boolean(
        "Search",
        "descriptions",
        app.search_descriptions_switch
            .borrow()
            .as_ref()
            .is_some_and(gtk::Switch::is_active),
    );
    key.set_boolean(
        "Search",
        "commands",
        app.search_commands_switch
            .borrow()
            .as_ref()
            .is_some_and(gtk::Switch::is_active),
    );
    if let Err(err) = write_private_file(&config_dir().join("search.ini"), &key.to_data()) {
        show_error(app, &format!("Не удалось сохранить настройки поиска: {err}"));
    }
}

pub fn build_search_page(app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    let (scroll, container) = settings_page();
    container.append(&shortcut_header(
        "Поиск приложений",
        "Открыть меню для поиска по названию",
        "Super + D",
    ));
    let sources = gtk::Box::new(Orientation::Vertical, 16);
    sources.add_css_class("ps-card");
    let desc_sw = gtk::Switch::new();
    let cmd_sw = gtk::Switch::new();
    let mut descriptions = true;
    let mut commands = false;
    if let Some(key) = load_keyfile(&config_dir().join("search.ini"), glib::KeyFileFlags::NONE) {
        if let Ok(v) = key.boolean("Search", "descriptions") {
            descriptions = v;
        }
        if let Ok(v) = key.boolean("Search", "commands") {
            commands = v;
        }
    }
    app.search_loading.set(true);
    desc_sw.set_active(descriptions);
    cmd_sw.set_active(commands);
    app.search_loading.set(false);
    desc_sw.connect_active_notify(glib::clone!(
        #[weak]
        app,
        move |_| {
            if !app.search_loading.get() {
                save_search_prefs(&app);
            }
        }
    ));
    cmd_sw.connect_active_notify(glib::clone!(
        #[weak]
        app,
        move |_| {
            if !app.search_loading.get() {
                save_search_prefs(&app);
            }
        }
    ));
    sources.append(&setting_with_hint(
        "Описания приложений",
        "Поиск по назначению, например «браузер»",
        &desc_sw,
    ));
    sources.append(&setting_with_hint(
        "Команды запуска",
        "Например, plume-terminal или pavucontrol",
        &cmd_sw,
    ));
    container.append(&sources);

    let actions = gtk::Box::new(Orientation::Horizontal, 8);
    let try_search = gtk::Button::with_label("Открыть меню приложений");
    try_search.add_css_class("ps-btn-primary");
    try_search.connect_clicked(|btn| launch_tool(btn, "plume-launcher", None));
    let reset = gtk::Button::with_label("Сбросить");
    reset.add_css_class("ps-btn");
    reset.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| {
            app.search_loading.set(true);
            if let Some(sw) = app.search_descriptions_switch.borrow().as_ref() {
                sw.set_active(true);
            }
            if let Some(sw) = app.search_commands_switch.borrow().as_ref() {
                sw.set_active(false);
            }
            app.search_loading.set(false);
            save_search_prefs(&app);
        }
    ));
    actions.append(&try_search);
    actions.append(&reset);
    container.append(&actions);

    app.search_descriptions_switch.replace(Some(desc_sw));
    app.search_commands_switch.replace(Some(cmd_sw));
    scroll
}

fn write_break_timer(interval: u32) -> Result<(), String> {
    let user_cfg = glib::user_config_dir().join("systemd").join("user");
    let service = "[Unit]\nDescription=Plume break reminder\n\n\
[Service]\nType=oneshot\n\
ExecStart=/usr/bin/env notify-send -a Plume \
'Пора сделать перерыв' 'Отведи взгляд от экрана, встань и немного разомнись.'\n";
    let timer = format!(
        "[Unit]\nDescription=Plume periodic break reminder\n\n\
[Timer]\nOnActiveSec={interval}min\nOnUnitActiveSec={interval}min\n\
AccuracySec=30s\n\n[Install]\nWantedBy=timers.target\n"
    );
    write_private_file(&user_cfg.join("plume-break-reminder.service"), service)
        .map_err(|e| e.to_string())?;
    write_private_file(&user_cfg.join("plume-break-reminder.timer"), &timer)
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn refresh_wellbeing_status(app: &Rc<SettingsApp>) {
    let app_weak = Rc::downgrade(app);
    glib::spawn_future_local(async move {
        let out = gio::spawn_blocking(|| {
            run_command_capture(&["systemctl", "--user", "is-active", "plume-break-reminder.timer"])
        })
        .await
        .unwrap_or_default();
        let active = out.trim() == "active";
        if let Some(app) = app_weak.upgrade()
            && let Some(lbl) = app.wellbeing_status_label.borrow().as_ref()
        {
            lbl.set_text(if active {
                "Напоминания запущены"
            } else {
                "Напоминания выключены"
            });
        }
    });
}

fn save_and_apply_wellbeing(app: &Rc<SettingsApp>, interval_changed: bool) {
    let enabled = app
        .wellbeing_switch
        .borrow()
        .as_ref()
        .is_some_and(gtk::Switch::is_active);
    if let Some(dd) = app.wellbeing_interval.borrow().as_ref() {
        dd.set_sensitive(enabled);
    }
    let idx = app
        .wellbeing_interval
        .borrow()
        .as_ref()
        .map_or(1, |d| d.selected() as usize);
    let path = config_dir().join("wellbeing.ini");
    let key = match load_keyfile(&path, glib::KeyFileFlags::KEEP_COMMENTS) {
        Some(k) => k,
        None if path.exists() => {
            if let Some(lbl) = app.wellbeing_status_label.borrow().as_ref() {
                lbl.set_text("Не удалось прочитать настройки напоминаний");
            }
            return;
        }
        None => glib::KeyFile::new(),
    };
    let existing = key.integer("Wellbeing", "interval_minutes").ok();
    let interval = if !interval_changed
        && let Some(i) = existing
        && (5..=240).contains(&i)
        && !WELLBEING_INTERVALS.contains(&(i as u32))
    {
        i as u32
    } else {
        WELLBEING_INTERVALS.get(idx).copied().unwrap_or(30)
    };
    key.set_boolean("Wellbeing", "enabled", enabled);
    key.set_integer("Wellbeing", "interval_minutes", interval as i32);
    if write_private_file(&path, &key.to_data()).is_err() {
        if let Some(lbl) = app.wellbeing_status_label.borrow().as_ref() {
            lbl.set_text("Не удалось сохранить настройки напоминаний");
        }
        return;
    }
    if let Err(err) = write_break_timer(interval) {
        if let Some(lbl) = app.wellbeing_status_label.borrow().as_ref() {
            lbl.set_text(&format!("Не удалось создать таймер: {err}"));
        }
        return;
    }
    thread_local! {
        static WELLBEING_BUSY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        static WELLBEING_PENDING: RefCell<Option<(std::rc::Weak<SettingsApp>, bool)>> =
            const { RefCell::new(None) };
    }
    fn run_wellbeing_systemctl(app_weak: std::rc::Weak<SettingsApp>, enabled: bool) {
        if WELLBEING_BUSY.with(std::cell::Cell::get) {
            WELLBEING_PENDING.with(|p| p.replace(Some((app_weak, enabled))));
            return;
        }
        WELLBEING_BUSY.with(|b| b.set(true));
        glib::spawn_future_local(async move {
            let ok = gio::spawn_blocking(move || {
                let reload = run_command_success(&["systemctl", "--user", "daemon-reload"]);
                if enabled {
                    reload
                        && run_command_success(&[
                            "systemctl",
                            "--user",
                            "enable",
                            "--now",
                            "plume-break-reminder.timer",
                        ])
                        && run_command_success(&[
                            "systemctl",
                            "--user",
                            "restart",
                            "plume-break-reminder.timer",
                        ])
                } else {
                    reload
                        && run_command_success(&[
                            "systemctl",
                            "--user",
                            "disable",
                            "--now",
                            "plume-break-reminder.timer",
                        ])
                }
            })
            .await
            .unwrap_or(false);
            WELLBEING_BUSY.with(|b| b.set(false));
            if let Some((next_app, next_enabled)) = WELLBEING_PENDING.with(|p| p.borrow_mut().take())
            {
                run_wellbeing_systemctl(next_app, next_enabled);
                return;
            }
            if let Some(app) = app_weak.upgrade() {
                if ok {
                    refresh_wellbeing_status(&app);
                } else if let Some(lbl) = app.wellbeing_status_label.borrow().as_ref() {
                    lbl.set_text("Не удалось обновить таймер напоминаний");
                }
            }
        });
    }
    run_wellbeing_systemctl(Rc::downgrade(app), enabled);
}

pub fn build_wellbeing_page(app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    let (scroll, container) = settings_page();
    container.append(&make_section_title("Перерывы"));

    let mut enabled = false;
    let mut interval = 30u32;
    if let Some(key) = load_keyfile(&config_dir().join("wellbeing.ini"), glib::KeyFileFlags::NONE) {
        if let Ok(v) = key.boolean("Wellbeing", "enabled") {
            enabled = v;
        }
        if let Ok(i) = key.integer("Wellbeing", "interval_minutes")
            && (5..=240).contains(&i)
        {
            interval = i as u32;
        }
    }

    let card = gtk::Box::new(Orientation::Vertical, 12);
    card.add_css_class("ps-card");
    let switch = gtk::Switch::new();
    app.wellbeing_loading.set(true);
    switch.set_active(enabled);
    app.wellbeing_loading.set(false);
    card.append(&setting_with_hint(
        "Напоминать о перерыве",
        "Уведомлять, когда пора отдохнуть от экрана",
        &switch,
    ));
    let dropdown = gtk::DropDown::from_strings(&["20 минут", "30 минут", "45 минут", "60 минут"]);
    let interval_idx = WELLBEING_INTERVALS
        .iter()
        .position(|v| *v == interval)
        .unwrap_or(1);
    dropdown.set_selected(interval_idx as u32);
    dropdown.set_sensitive(enabled);
    setting_row(&card, "Интервал", &dropdown);
    let status = plume::label("Проверка состояния…", "ps-muted");
    card.append(&status);
    container.append(&card);

    let test = gtk::Button::with_label("Проверить напоминание");
    test.add_css_class("ps-btn-primary");
    test.set_halign(Align::Start);
    test.connect_clicked(|_| {
        let _ = run_command_background(&[
            "notify-send",
            "-a",
            "Plume",
            "Пора сделать перерыв",
            "Отведи взгляд от экрана, встань и немного разомнись.",
        ]);
    });
    container.append(&test);

    app.wellbeing_switch.replace(Some(switch.clone()));
    app.wellbeing_interval.replace(Some(dropdown.clone()));
    app.wellbeing_status_label.replace(Some(status));

    switch.connect_active_notify(glib::clone!(
        #[weak]
        app,
        move |_| {
            if !app.wellbeing_loading.get() {
                save_and_apply_wellbeing(&app, false);
            }
        }
    ));
    dropdown.connect_selected_notify(glib::clone!(
        #[weak]
        app,
        move |_| {
            if !app.wellbeing_loading.get() {
                save_and_apply_wellbeing(&app, true);
            }
        }
    ));
    scroll
}

fn save_and_apply_privacy(app: &SettingsApp, changed: &gtk::Widget) {
    let auto_lock = app
        .privacy_lock_switch
        .borrow()
        .as_ref()
        .is_some_and(gtk::Switch::is_active);
    if let Some(dd) = app.privacy_lock_delay.borrow().as_ref() {
        dd.set_sensitive(auto_lock);
    }
    let mic_blocked = app
        .privacy_microphone_switch
        .borrow()
        .as_ref()
        .is_some_and(gtk::Switch::is_active);
    let selected = app
        .privacy_lock_delay
        .borrow()
        .as_ref()
        .map_or(1, |d| d.selected() as usize);
    let path = config_dir().join("privacy.ini");
    let key = match load_keyfile(&path, glib::KeyFileFlags::KEEP_COMMENTS) {
        Some(k) => k,
        None if path.exists() => {
            if let Some(lbl) = app.privacy_status_label.borrow().as_ref() {
                lbl.set_text("Не удалось прочитать privacy.ini — файл не изменён");
            }
            return;
        }
        None => glib::KeyFile::new(),
    };
    let delay = PRIVACY_DELAYS.get(selected).copied().unwrap_or(300);
    let clipboard_history = app
        .privacy_clipboard_switch
        .borrow()
        .as_ref()
        .is_some_and(gtk::Switch::is_active);
    let lock_sleep = app
        .privacy_lock_sleep
        .borrow()
        .as_ref()
        .is_some_and(gtk::Switch::is_active);
    let keep_custom_delay = app
        .privacy_lock_delay
        .borrow()
        .as_ref()
        .is_some_and(|w| w.upcast_ref::<gtk::Widget>() != changed)
        && key
            .integer("Privacy", "lock_delay")
            .ok()
            .is_some_and(|d| (60..=3600).contains(&d) && !PRIVACY_DELAYS.contains(&(d as u32)));

    key.set_boolean("Privacy", "clipboard_history", clipboard_history);
    key.set_boolean("Privacy", "auto_lock", auto_lock);
    key.set_boolean("Privacy", "lock_on_suspend", lock_sleep);
    if !keep_custom_delay {
        key.set_integer("Privacy", "lock_delay", delay as i32);
    }
    key.set_boolean("Privacy", "microphone_blocked", mic_blocked);
    let data = key.to_data();
    if write_private_file(&path, data.as_str()).is_err() {
        if let Some(lbl) = app.privacy_status_label.borrow().as_ref() {
            lbl.set_text("Не удалось сохранить параметры");
        }
        return;
    }

    let nested = std::env::var("PLUME_NESTED").as_deref() == Ok("1");
    let is_clip = app
        .privacy_clipboard_switch
        .borrow()
        .as_ref()
        .is_some_and(|w| w.upcast_ref::<gtk::Widget>() == changed);
    let is_mic = app
        .privacy_microphone_switch
        .borrow()
        .as_ref()
        .is_some_and(|w| w.upcast_ref::<gtk::Widget>() == changed);
    if is_clip {
        plume::start(c"plume-services", Some(c"clipboard"));
    } else if is_mic {
        if !nested {
            let _ = run_command_background(&[
                "wpctl",
                "set-mute",
                "@DEFAULT_AUDIO_SOURCE@",
                if mic_blocked { "1" } else { "0" },
            ]);
        }
    } else if !nested {
        plume::start(c"plume-services", Some(c"idle"));
    }
    if let Some(lbl) = app.privacy_status_label.borrow().as_ref() {
        lbl.set_text(if nested && !is_clip {
            "Настройка сохранена для основного сеанса Plume"
        } else {
            "Настройка сохранена"
        });
    }
}

pub fn build_privacy_page(app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    let (scroll, container) = settings_page();
    container.append(&make_section_title("Конфиденциальность"));

    let card = gtk::Box::new(Orientation::Vertical, 16);
    card.add_css_class("ps-card");
    let clip_sw = gtk::Switch::new();
    card.append(&setting_with_hint(
        "История буфера обмена",
        "На устройстве хранится до 30 записей с текстом и изображениями. Отключение не удаляет историю. Просмотр и удаление записей — Super + V.",
        &clip_sw,
    ));
    card.append(&gtk::Separator::new(Orientation::Horizontal));
    let lock_sw = gtk::Switch::new();
    card.append(&setting_with_hint(
        "Автоматическая блокировка экрана",
        "Блокировать экран при простое. Вручную — Super + L.",
        &lock_sw,
    ));
    let delay_dd = gtk::DropDown::from_strings(&[
        "1 минуту",
        "5 минут",
        "10 минут",
        "15 минут",
        "30 минут",
    ]);
    setting_row(&card, "Задержка блокировки", &delay_dd);
    let sleep_sw = gtk::Switch::new();
    card.append(&setting_with_hint(
        "Блокировать экран перед сном",
        "После выхода из сна потребуется пароль. Работает и при выключенном таймере простоя.",
        &sleep_sw,
    ));
    card.append(&gtk::Separator::new(Orientation::Horizontal));
    let mic_sw = gtk::Switch::new();
    card.append(&setting_with_hint(
        "Заглушить микрофон",
        "Выключить основной микрофон сейчас и при следующем входе в Plume",
        &mic_sw,
    ));
    container.append(&card);

    let status = plume::label("Параметры применяются сразу", "ps-muted");
    container.append(&status);

    let mut auto_lock = false;
    let mut delay = 300u32;
    let mut mic_blocked = false;
    if let Some(key) = load_keyfile(&config_dir().join("privacy.ini"), glib::KeyFileFlags::NONE) {
        if let Ok(v) = key.boolean("Privacy", "auto_lock") {
            auto_lock = v;
        }
        if let Ok(s) = key.integer("Privacy", "lock_delay")
            && (60..=3600).contains(&s)
        {
            delay = s as u32;
        }
        if let Ok(v) = key.boolean("Privacy", "microphone_blocked") {
            mic_blocked = v;
        }
    }
    let selected = PRIVACY_DELAYS.iter().position(|v| *v == delay).unwrap_or(1);
    app.privacy_loading.set(true);
    let history = plume::pref(c"privacy.ini", c"clipboard_history", c"true");
    let sleep_lock = plume::pref(c"privacy.ini", c"lock_on_suspend", c"true");
    clip_sw.set_active(history == "true");
    sleep_sw.set_active(sleep_lock != "false");
    lock_sw.set_active(auto_lock);
    delay_dd.set_selected(selected as u32);
    delay_dd.set_sensitive(auto_lock);
    mic_sw.set_active(mic_blocked);
    app.privacy_loading.set(false);

    app.privacy_clipboard_switch.replace(Some(clip_sw.clone()));
    app.privacy_lock_switch.replace(Some(lock_sw.clone()));
    app.privacy_lock_delay.replace(Some(delay_dd.clone()));
    app.privacy_lock_sleep.replace(Some(sleep_sw.clone()));
    app.privacy_microphone_switch.replace(Some(mic_sw.clone()));
    app.privacy_status_label.replace(Some(status));

    for sw in [clip_sw, lock_sw, sleep_sw, mic_sw] {
        sw.connect_active_notify(glib::clone!(
            #[weak]
            app,
            move |sw| {
                if !app.privacy_loading.get() {
                    save_and_apply_privacy(&app, sw.upcast_ref());
                }
            }
        ));
    }
    delay_dd.connect_selected_notify(glib::clone!(
        #[weak]
        app,
        move |dd| {
            if !app.privacy_loading.get() {
                save_and_apply_privacy(&app, dd.upcast_ref());
            }
        }
    ));
    scroll
}
