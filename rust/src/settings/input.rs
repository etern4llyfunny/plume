use super::{
    SettingsApp,
    model::{
        ALL_LAYOUTS, TOGGLE_IDS, TOGGLE_LABELS, config_dir, format_speed, layout_display_name,
        load_keyfile, parse_env_for_kbd, parse_keyboard_selection,
    },
    widgets::{
        format_units_scale, make_field_header, make_section_title, setting_row,
        setting_with_hint, settings_page,
    },
};
use gtk::{Align, Orientation, gio, glib, prelude::*};
use std::{fs, rc::Rc, time::Duration};

pub fn input_saved(app: &Rc<SettingsApp>, label: Option<&gtk::Label>, saved: bool) {
    let Some(label) = label else {
        return;
    };
    if !saved {
        label.set_text("Не удалось сохранить настройки");
        return;
    }
    if std::env::var_os("PLUME_RUNTIME").is_none() {
        label.set_text("Изменения вступят в силу при входе в Plume");
        return;
    }
    if let Some(id) = app.input_timeout.take() {
        id.remove();
    }
    let is_typography = app
        .access_status_label
        .borrow()
        .as_ref()
        .is_some_and(|access| access == label);
    let merged_typography = app.input_typography.get() || is_typography;
    app.input_status.replace(Some(label.clone()));
    app.input_typography.set(merged_typography);
    thread_local! {
        static INPUT_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }
    let my_gen = INPUT_GEN.with(|g| {
        let next = g.get().wrapping_add(1);
        g.set(next);
        next
    });
    let label_weak = label.downgrade();
    let app_weak = Rc::downgrade(app);
    let id = glib::timeout_add_local_once(Duration::from_millis(120), move || {
        let Some(app) = app_weak.upgrade() else {
            return;
        };
        app.input_timeout.set(None);
        let flag = if app.input_typography.replace(false) {
            "--typography"
        } else {
            "--input"
        };
        let Some(target) = label_weak.upgrade() else {
            return;
        };
        let cb_label = target.downgrade();
        plume::query(&target, &["plume-apply-theme", flag], move |output| {
            if INPUT_GEN.with(|g| g.get()) != my_gen {
                return;
            }
            if let Some(lbl) = cb_label.upgrade() {
                lbl.set_text(if output.is_some() {
                    "Изменения применены"
                } else {
                    "Сохранено. Не удалось обновить текущий сеанс."
                });
            }
        });
    });
    app.input_timeout.set(Some(id));
}

fn save_and_apply_keyboard(app: &Rc<SettingsApp>) {
    let layouts = app.layouts.borrow();
    let csv = if layouts.is_empty() {
        "us".to_owned()
    } else {
        layouts.join(",")
    };
    drop(layouts);
    let t_idx = app
        .dd_toggle
        .borrow()
        .as_ref()
        .map_or(0, |d| d.selected() as usize);
    let toggle = TOGGLE_IDS.get(t_idx).copied().unwrap_or(TOGGLE_IDS[0]);
    let kbd_path = config_dir().join("keyboard.env");
    let raw_existing = fs::read_to_string(&kbd_path).unwrap_or_default();
    let mut existing_opts = None;
    let mut _existing_layout = None;
    if !raw_existing.is_empty() {
        parse_env_for_kbd(&raw_existing, &mut _existing_layout, &mut existing_opts);
    }
    if existing_opts.is_none()
        && let Ok(sys_raw) = fs::read_to_string("/etc/environment")
    {
        parse_env_for_kbd(&sys_raw, &mut _existing_layout, &mut existing_opts);
    }
    let merged_opts = super::model::merge_xkb_options(existing_opts.as_deref(), toggle);
    let mut body = String::new();
    let mut wrote_layout = false;
    let mut wrote_opts = false;
    for line in raw_existing.lines() {
        let trimmed = line.trim();
        let unexported = trimmed
            .strip_prefix("export ")
            .map(str::trim_start)
            .unwrap_or(trimmed);
        let key = unexported.split_once('=').map(|(k, _)| k.trim());
        if key == Some("XKB_DEFAULT_LAYOUT") {
            if !wrote_layout {
                body.push_str(&format!("XKB_DEFAULT_LAYOUT={csv}\n"));
                wrote_layout = true;
            }
        } else if key == Some("XKB_DEFAULT_OPTIONS") {
            if !wrote_opts {
                body.push_str(&format!("XKB_DEFAULT_OPTIONS={merged_opts}\n"));
                wrote_opts = true;
            }
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }
    if !wrote_layout {
        body.push_str(&format!("XKB_DEFAULT_LAYOUT={csv}\n"));
    }
    if !wrote_opts {
        body.push_str(&format!("XKB_DEFAULT_OPTIONS={merged_opts}\n"));
    }
    let saved = super::model::write_private_file(&kbd_path, &body).is_ok();
    let label = app.kbd_status_lbl.borrow().clone();
    input_saved(app, label.as_ref(), saved);
}

fn refresh_keyboard_ui(app: &Rc<SettingsApp>) {
    let Some(list) = app.kbd_list.borrow().clone() else {
        return;
    };
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    let layouts = app.layouts.borrow().clone();
    let len = layouts.len();
    for (i, code) in layouts.iter().enumerate() {
        let row_box = gtk::Box::new(Orientation::Horizontal, 8);
        let lbl = gtk::Label::new(Some(&format!("{}. {}", i + 1, layout_display_name(code))));
        lbl.set_xalign(0.0);
        lbl.set_hexpand(true);
        row_box.append(&lbl);
        if i > 0 {
            let up = plume::icon_button(c"go-up-symbolic", c"Переместить выше");
            up.add_css_class("ps-btn");
            up.add_css_class("ps-btn-sm");
            up.connect_clicked(glib::clone!(
                #[weak]
                app,
                move |_| {
                    {
                        let mut list = app.layouts.borrow_mut();
                        if i < list.len() {
                            list.swap(i - 1, i);
                        }
                    }
                    save_and_apply_keyboard(&app);
                    refresh_keyboard_ui(&app);
                }
            ));
            row_box.append(&up);
        }
        let del = plume::icon_button(c"list-remove-symbolic", c"Убрать раскладку");
        del.add_css_class("ps-btn");
        del.add_css_class("ps-btn-sm");
        del.set_sensitive(len > 1);
        del.connect_clicked(glib::clone!(
            #[weak]
            app,
            move |_| {
                let removed = {
                    let mut list = app.layouts.borrow_mut();
                    if list.len() > 1 && i < list.len() {
                        list.remove(i);
                        true
                    } else {
                        false
                    }
                };
                if removed {
                    save_and_apply_keyboard(&app);
                    refresh_keyboard_ui(&app);
                }
            }
        ));
        row_box.append(&del);

        let row = gtk::ListBoxRow::new();
        row.set_selectable(false);
        row.set_child(Some(&row_box));
        list.append(&row);
    }

    let mut addable = app.addable_codes.borrow_mut();
    addable.clear();
    let slist = gtk::StringList::new(&[]);
    for def in ALL_LAYOUTS {
        if !layouts.iter().any(|l| l == def.code) {
            addable.push(def.code.to_owned());
            slist.append(def.name);
        }
    }
    let available = !addable.is_empty() && len < 4;
    drop(addable);
    if let Some(dd) = app.dd_add_layout.borrow().as_ref() {
        dd.set_model(Some(&slist));
        dd.set_sensitive(available);
    }
    if let Some(btn) = app.btn_add_layout.borrow().as_ref() {
        btn.set_sensitive(available);
    }
}

pub fn build_keyboard_page(app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    let (scroll, container) = settings_page();
    container.append(&make_section_title("Клавиатура"));

    let card = gtk::Box::new(Orientation::Vertical, 12);
    card.add_css_class("ps-card");
    card.append(&make_field_header(
        "Активные раскладки",
        Some("Первая раскладка используется при входе. Можно добавить до четырёх."),
    ));
    let kbd_list = gtk::ListBox::new();
    kbd_list.add_css_class("ps-kbd-list");
    kbd_list.set_selection_mode(gtk::SelectionMode::None);
    card.append(&kbd_list);

    let add_row = gtk::Box::new(Orientation::Horizontal, 8);
    let dd_add_layout = gtk::DropDown::new(None::<gio::ListModel>, None::<gtk::Expression>);
    dd_add_layout.set_hexpand(true);
    let btn_add_layout = gtk::Button::with_label("Добавить");
    btn_add_layout.add_css_class("ps-btn-primary");
    btn_add_layout.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| {
            let sel = app
                .dd_add_layout
                .borrow()
                .as_ref()
                .map_or(u32::MAX, gtk::DropDown::selected) as usize;
            let code = app.addable_codes.borrow().get(sel).cloned();
            if let Some(code) = code {
                let added = {
                    let mut list = app.layouts.borrow_mut();
                    if list.len() < 4 && !list.iter().any(|item| item == &code) {
                        list.push(code);
                        true
                    } else {
                        false
                    }
                };
                if added {
                    save_and_apply_keyboard(&app);
                    refresh_keyboard_ui(&app);
                }
            }
        }
    ));
    add_row.append(&dd_add_layout);
    add_row.append(&btn_add_layout);
    card.append(&add_row);
    container.append(&card);

    let tcard = gtk::Box::new(Orientation::Vertical, 12);
    tcard.add_css_class("ps-card");
    tcard.append(&make_field_header(
        "Смена раскладки",
        Some("Сочетание клавиш действует во всех приложениях"),
    ));
    let dd_toggle = gtk::DropDown::from_strings(TOGGLE_LABELS);
    tcard.append(&dd_toggle);
    container.append(&tcard);

    let kbd_status_lbl = gtk::Label::new(None);
    kbd_status_lbl.add_css_class("ps-muted");
    kbd_status_lbl.set_xalign(0.0);
    kbd_status_lbl.set_wrap(true);
    container.append(&kbd_status_lbl);

    let mut raw_layout = None;
    let mut raw_opts = None;
    if let Ok(user_env) = fs::read_to_string(config_dir().join("keyboard.env")) {
        parse_env_for_kbd(&user_env, &mut raw_layout, &mut raw_opts);
    }
    if let Ok(sys_env) = fs::read_to_string("/etc/environment") {
        parse_env_for_kbd(&sys_env, &mut raw_layout, &mut raw_opts);
    }
    let (layouts, toggle_idx) =
        parse_keyboard_selection(raw_layout.as_deref(), raw_opts.as_deref());
    app.layouts.replace(layouts);
    app.loading.set(true);
    dd_toggle.set_selected(toggle_idx as u32);
    app.loading.set(false);

    app.kbd_list.replace(Some(kbd_list));
    app.dd_add_layout.replace(Some(dd_add_layout));
    app.btn_add_layout.replace(Some(btn_add_layout));
    app.dd_toggle.replace(Some(dd_toggle.clone()));
    app.kbd_status_lbl.replace(Some(kbd_status_lbl));
    refresh_keyboard_ui(app);

    dd_toggle.connect_selected_notify(glib::clone!(
        #[weak]
        app,
        move |_| {
            if !app.loading.get() {
                save_and_apply_keyboard(&app);
            }
        }
    ));
    scroll
}

fn save_and_apply_mouse(app: &Rc<SettingsApp>) {
    let key = glib::KeyFile::new();
    let val = |slot: &std::cell::RefCell<Option<gtk::Scale>>, fallback: f64| {
        slot.borrow().as_ref().map_or(fallback, gtk::Scale::value)
    };
    let sw = |slot: &std::cell::RefCell<Option<gtk::Switch>>, fallback: bool| {
        slot.borrow()
            .as_ref()
            .map_or(fallback, gtk::Switch::is_active)
    };
    key.set_double("Input", "mouse_cursor_speed", val(&app.mouse_speed_scale, 0.0));
    key.set_double("Input", "mouse_scroll_speed", val(&app.mouse_scroll_scale, 1.0));
    key.set_double("Input", "touchpad_cursor_speed", val(&app.touchpad_speed_scale, 0.0));
    key.set_double("Input", "touchpad_scroll_speed", val(&app.touchpad_scroll_scale, 1.0));
    key.set_boolean("Input", "natural_scroll", sw(&app.natural_scroll_switch, false));
    key.set_boolean("Input", "tap_to_click", sw(&app.tap_to_click_switch, true));
    key.set_boolean(
        "Input",
        "disable_touchpad_while_typing",
        sw(&app.disable_while_typing_switch, true),
    );
    let saved = super::model::write_private_file(&config_dir().join("mouse.ini"), &key.to_data()).is_ok();
    let label = app.mouse_status_label.borrow().clone();
    input_saved(app, label.as_ref(), saved);
}

fn speed_control(
    app: &Rc<SettingsApp>,
    card: &gtk::Box,
    name: &str,
    scroll: bool,
    current: f64,
) -> gtk::Scale {
    let scale = gtk::Scale::with_range(
        Orientation::Horizontal,
        if scroll { 0.1 } else { -1.0 },
        if scroll { 3.0 } else { 1.0 },
        0.05,
    );
    scale.set_size_request(228, -1);
    scale.set_value(current);
    scale.set_draw_value(true);
    scale.set_value_pos(gtk::PositionType::Right);
    scale.set_format_value_func(move |_, value| format_speed(value, scroll));
    scale.add_mark(if scroll { 1.0 } else { 0.0 }, gtk::PositionType::Bottom, None);
    scale.connect_value_changed(glib::clone!(
        #[weak]
        app,
        move |_| {
            if !app.mouse_loading.get() {
                save_and_apply_mouse(&app);
            }
        }
    ));
    setting_row(card, name, &scale);
    scale
}

pub fn build_mouse_page(app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    let (scroll, container) = settings_page();
    container.append(&make_section_title("Мышь и тачпад"));

    let mut mouse_speed = 0.0;
    let mut mouse_scroll = 1.0;
    let mut touch_speed = 0.0;
    let mut touch_scroll = 1.0;
    let mut natural = false;
    let mut tap = true;
    let mut dwt = true;
    if let Some(key) = load_keyfile(&config_dir().join("mouse.ini"), glib::KeyFileFlags::NONE) {
        if let Ok(v) = key.double("Input", "mouse_cursor_speed")
            && v.is_finite()
        {
            mouse_speed = v.clamp(-1.0, 1.0);
        }
        if let Ok(v) = key.double("Input", "mouse_scroll_speed")
            && v.is_finite()
        {
            mouse_scroll = v.clamp(0.1, 3.0);
        }
        if let Ok(v) = key.double("Input", "touchpad_cursor_speed")
            && v.is_finite()
        {
            touch_speed = v.clamp(-1.0, 1.0);
        }
        if let Ok(v) = key.double("Input", "touchpad_scroll_speed")
            && v.is_finite()
        {
            touch_scroll = v.clamp(0.1, 3.0);
        }
        if let Ok(v) = key.boolean("Input", "natural_scroll") {
            natural = v;
        }
        if let Ok(v) = key.boolean("Input", "tap_to_click") {
            tap = v;
        }
        if let Ok(v) = key.boolean("Input", "disable_touchpad_while_typing") {
            dwt = v;
        }
    }

    app.mouse_loading.set(true);
    let mouse_card = gtk::Box::new(Orientation::Vertical, 12);
    mouse_card.add_css_class("ps-card");
    mouse_card.append(&plume::label("Мышь", "ps-card-title"));
    let ms = speed_control(app, &mouse_card, "Скорость указателя", false, mouse_speed);
    let msc = speed_control(app, &mouse_card, "Прокрутка колёсиком", true, mouse_scroll);
    container.append(&mouse_card);

    let touchpad_card = gtk::Box::new(Orientation::Vertical, 12);
    touchpad_card.add_css_class("ps-card");
    touchpad_card.append(&plume::label("Тачпад", "ps-card-title"));
    let ts = speed_control(app, &touchpad_card, "Скорость указателя", false, touch_speed);
    let tsc = speed_control(app, &touchpad_card, "Прокрутка двумя пальцами", true, touch_scroll);
    touchpad_card.append(&gtk::Separator::new(Orientation::Horizontal));

    let natural_sw = gtk::Switch::new();
    let tap_sw = gtk::Switch::new();
    let dwt_sw = gtk::Switch::new();
    natural_sw.set_active(natural);
    tap_sw.set_active(tap);
    dwt_sw.set_active(dwt);
    app.mouse_loading.set(false);

    touchpad_card.append(&setting_with_hint(
        "Естественная прокрутка",
        "Содержимое движется вслед за пальцами",
        &natural_sw,
    ));
    setting_row(&touchpad_card, "Касание для щелчка", &tap_sw);
    setting_row(&touchpad_card, "Отключать при наборе текста", &dwt_sw);
    container.append(&touchpad_card);

    let status = gtk::Label::new(Some("Штрих под шкалой отмечает обычную скорость"));
    status.add_css_class("ps-muted");
    status.set_xalign(0.0);
    container.append(&status);

    app.mouse_speed_scale.replace(Some(ms));
    app.mouse_scroll_scale.replace(Some(msc));
    app.touchpad_speed_scale.replace(Some(ts));
    app.touchpad_scroll_scale.replace(Some(tsc));
    app.natural_scroll_switch.replace(Some(natural_sw.clone()));
    app.tap_to_click_switch.replace(Some(tap_sw.clone()));
    app.disable_while_typing_switch.replace(Some(dwt_sw.clone()));
    app.mouse_status_label.replace(Some(status));

    for sw in [natural_sw, tap_sw, dwt_sw] {
        sw.connect_active_notify(glib::clone!(
            #[weak]
            app,
            move |_| {
                if !app.mouse_loading.get() {
                    save_and_apply_mouse(&app);
                }
            }
        ));
    }
    scroll
}

fn save_and_apply_accessibility(app: &Rc<SettingsApp>) {
    let large_text = app
        .access_large_text_switch
        .borrow()
        .as_ref()
        .is_some_and(gtk::Switch::is_active);
    let reduce_motion = app
        .access_reduce_motion_switch
        .borrow()
        .as_ref()
        .is_some_and(gtk::Switch::is_active);
    let cursor_size = app
        .access_cursor_size_scale
        .borrow()
        .as_ref()
        .map_or(24, |s| s.value().round() as i32);

    let access_path = config_dir().join("accessibility.ini");
    let key = load_keyfile(&access_path, glib::KeyFileFlags::KEEP_COMMENTS).unwrap_or_default();
    key.set_boolean("Accessibility", "large_text", large_text);
    key.set_boolean("Accessibility", "reduce_motion", reduce_motion);
    key.set_integer("Accessibility", "cursor_size", cursor_size);
    let saved = super::model::write_private_file(&access_path, &key.to_data()).is_ok();
    let label = app.access_status_label.borrow().clone();
    input_saved(app, label.as_ref(), saved);
    if !saved
        || std::env::var_os("PLUME_RUNTIME").is_none()
        || std::env::var_os("PLUME_NESTED").as_deref() == Some("1".as_ref())
    {
        return;
    }
    if let Some(source) = gio::SettingsSchemaSource::default()
        && source
            .lookup("org.gnome.desktop.interface", true)
            .is_some()
    {
        let settings = gio::Settings::new("org.gnome.desktop.interface");
        let _ = settings.set_double("text-scaling-factor", if large_text { 1.25 } else { 1.0 });
        let _ = settings.set_boolean("enable-animations", !reduce_motion);
    }
}

pub fn build_accessibility_page(app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    let (scroll, container) = settings_page();
    container.append(&make_section_title("Доступность"));

    let card = gtk::Box::new(Orientation::Vertical, 16);
    card.add_css_class("ps-card");
    let large_sw = gtk::Switch::new();
    let reduce_sw = gtk::Switch::new();
    card.append(&setting_with_hint(
        "Крупный текст",
        "Размер текста в Plume и приложениях GTK — 125%",
        &large_sw,
    ));
    card.append(&setting_with_hint(
        "Меньше движения",
        "Отключает анимации окон и элементов управления",
        &reduce_sw,
    ));
    card.append(&make_field_header(
        "Размер указателя",
        Some("По умолчанию — 24 пикселя"),
    ));
    let cursor_scale = gtk::Scale::with_range(Orientation::Horizontal, 16.0, 64.0, 4.0);
    format_units_scale(&cursor_scale, " пкс");
    cursor_scale.add_mark(24.0, gtk::PositionType::Bottom, None);
    card.append(&cursor_scale);
    container.append(&card);

    let status = gtk::Label::new(None);
    status.add_css_class("ps-muted");
    status.set_xalign(0.0);
    status.set_halign(Align::Start);
    container.append(&status);

    let mut large_text = false;
    let mut reduce_motion = false;
    let mut cursor_size = 24.0;
    if let Some(key) =
        load_keyfile(&config_dir().join("accessibility.ini"), glib::KeyFileFlags::NONE)
    {
        if let Ok(v) = key.boolean("Accessibility", "large_text") {
            large_text = v;
        }
        if let Ok(v) = key.boolean("Accessibility", "reduce_motion") {
            reduce_motion = v;
        }
        if let Ok(size) = key.integer("Accessibility", "cursor_size")
            && (16..=64).contains(&size)
        {
            cursor_size = size as f64;
        }
    }
    app.access_loading.set(true);
    large_sw.set_active(large_text);
    reduce_sw.set_active(reduce_motion);
    cursor_scale.set_value(cursor_size);
    app.access_loading.set(false);

    app.access_large_text_switch.replace(Some(large_sw.clone()));
    app.access_reduce_motion_switch.replace(Some(reduce_sw.clone()));
    app.access_cursor_size_scale.replace(Some(cursor_scale.clone()));
    app.access_status_label.replace(Some(status));

    large_sw.connect_active_notify(glib::clone!(
        #[weak]
        app,
        move |_| {
            if !app.access_loading.get() {
                save_and_apply_accessibility(&app);
            }
        }
    ));
    reduce_sw.connect_active_notify(glib::clone!(
        #[weak]
        app,
        move |_| {
            if !app.access_loading.get() {
                save_and_apply_accessibility(&app);
            }
        }
    ));
    cursor_scale.connect_value_changed(glib::clone!(
        #[weak]
        app,
        move |_| {
            if !app.access_loading.get() {
                save_and_apply_accessibility(&app);
            }
        }
    ));
    scroll
}
