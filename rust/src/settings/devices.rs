use super::{
    SettingsApp,
    model::{
        POWER_PROFILE_LABELS, POWER_PROFILES, config_dir, load_keyfile, parse_default_printer,
        parse_power_profiles, read_battery_status,
    },
    widgets::{
        clear_box, device_page, find_program, format_units_scale, make_field_header,
        make_section_title, run_command_background, run_command_capture, run_command_success,
        set_choice, setting_with_hint, settings_page,
    },
};
use gtk::{Align, Orientation, glib, prelude::*};
use std::rc::Rc;

pub fn build_wifi_page(_app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    device_page(
        "Wi-Fi",
        "Беспроводные сети поблизости",
        &plume::network(true, false),
        "Сохранённые сети и профили",
        "nm-connection-editor",
    )
}

pub fn build_network_page(_app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    device_page(
        "Сеть",
        "Сетевые интерфейсы и IP-адреса",
        &plume::network(false, false),
        "Настроить подключения и VPN",
        "nm-connection-editor",
    )
}

pub fn build_bluetooth_page(_app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    device_page(
        "Bluetooth",
        "Поиск, сопряжение и подключение устройств",
        &plume::bluetooth(false),
        "Дополнительные настройки Bluetooth",
        "blueman-manager",
    )
}

pub fn build_displays_page(app: &Rc<SettingsApp>) -> gtk::Widget {
    let page = plume::display_page();
    app.displays.replace(Some(page.clone()));
    page
}

pub fn refresh_displays(app: &Rc<SettingsApp>) {
    if let Some(page) = app.displays.borrow().as_ref() {
        plume::display_refresh(page);
    }
}

pub fn build_sound_page(_app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    device_page(
        "Звук",
        "Устройства вывода и записи. Усиление выше 100% может искажать звук.",
        &plume::mixer(plume::MixerView::Settings),
        "Микшер приложений",
        "pavucontrol",
    )
}

pub fn refresh_power(app: &Rc<SettingsApp>) {
    if app.power_pending.get() {
        return;
    }
    let Some(label) = app.power_profile_label.borrow().clone() else {
        return;
    };
    app.power_pending.set(true);
    if let Some(status) = app.power_status_label.borrow().as_ref() {
        status.set_text(&read_battery_status());
    }
    let app_weak = Rc::downgrade(app);
    plume::query(&label, &["powerprofilesctl", "list"], move |output| {
        let Some(app) = app_weak.upgrade() else {
            return;
        };
        app.power_pending.set(false);
        let (supported, current) = parse_power_profiles(output.as_deref().unwrap_or(""));
        let buttons = app.power_profile_buttons.borrow();
        for (i, slot) in buttons.iter().enumerate() {
            if let Some(btn) = slot.as_ref() {
                btn.set_visible(supported[i]);
                set_choice(btn, current == Some(i));
            }
        }
        if let Some(parent) = buttons[0].as_ref().and_then(|btn| btn.parent()) {
            parent.set_visible(current.is_some());
        }
        if let Some(lbl) = app.power_profile_label.borrow().as_ref() {
            lbl.set_text(if current.is_none() {
                "Профили питания недоступны"
            } else {
                ""
            });
            lbl.set_visible(current.is_none());
        }
    });
}

pub fn build_power_page(app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    let (scroll, container) = settings_page();
    container.append(&make_section_title("Питание"));

    let battery_card = gtk::Box::new(Orientation::Horizontal, 12);
    battery_card.add_css_class("ps-card");
    let battery_icon = gtk::Image::from_icon_name("battery-symbolic");
    battery_icon.set_pixel_size(16);
    battery_icon.add_css_class("ps-tool-icon");
    let battery_text = gtk::Box::new(Orientation::Vertical, 2);
    let battery_title = plume::label("Батарея", "ps-card-title");
    let power_status_label = plume::label("Проверка состояния…", "ps-muted");
    battery_text.append(&battery_title);
    battery_text.append(&power_status_label);
    battery_card.append(&battery_icon);
    battery_card.append(&battery_text);
    container.append(&battery_card);

    let profile_card = gtk::Box::new(Orientation::Vertical, 12);
    profile_card.add_css_class("ps-card");
    profile_card.append(&plume::label("Профиль питания", "ps-card-title"));
    let power_profile_label = plume::label("Проверка профилей…", "ps-muted");
    profile_card.append(&power_profile_label);
    let profiles = gtk::Box::new(Orientation::Horizontal, 8);
    profiles.set_visible(false);
    let mut buttons = [const { None }; 3];
    for (i, (id, title)) in POWER_PROFILES
        .iter()
        .zip(POWER_PROFILE_LABELS)
        .enumerate()
    {
        let btn = gtk::Button::with_label(title);
        btn.add_css_class("ps-btn");
        btn.connect_clicked(glib::clone!(
            #[weak]
            app,
            move |_| {
                if app.power_pending.get() {
                    return;
                }
                let Some(lbl) = app.power_profile_label.borrow().clone() else {
                    return;
                };
                app.power_pending.set(true);
                let app_weak = Rc::downgrade(&app);
                plume::query(&lbl, &["powerprofilesctl", "set", id], move |output| {
                    let Some(app) = app_weak.upgrade() else {
                        return;
                    };
                    app.power_pending.set(false);
                    if output.is_some() {
                        refresh_power(&app);
                    } else if let Some(lbl) = app.power_profile_label.borrow().as_ref() {
                        lbl.set_text("Не удалось сменить профиль питания");
                        lbl.set_visible(true);
                    }
                });
            }
        ));
        profiles.append(&btn);
        buttons[i] = Some(btn);
    }
    profile_card.append(&profiles);
    container.append(&profile_card);

    let refresh = gtk::Button::with_label("Обновить");
    refresh.add_css_class("ps-btn");
    refresh.set_halign(Align::Start);
    refresh.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| refresh_power(&app)
    ));
    container.append(&refresh);

    app.power_status_label.replace(Some(power_status_label));
    app.power_profile_label.replace(Some(power_profile_label));
    app.power_profile_buttons.replace(buttons);
    scroll
}

fn save_and_apply_color(app: &SettingsApp) {
    let enabled = app
        .color_warm_switch
        .borrow()
        .as_ref()
        .is_some_and(gtk::Switch::is_active);
    if let Some(scale) = app.color_temperature_scale.borrow().as_ref() {
        scale.set_sensitive(enabled);
    }
    let temperature = app
        .color_temperature_scale
        .borrow()
        .as_ref()
        .map_or(4500, |s| s.value() as i32);
    let key = glib::KeyFile::new();
    key.set_boolean("Color", "warm", enabled);
    key.set_integer("Color", "temperature", temperature);
    let _ = key.save_to_file(config_dir().join("color.ini"));

    let Some(status) = app.color_status_label.borrow().clone() else {
        return;
    };
    plume::stop_gammastep();
    if !enabled {
        status.set_text("Стандартная цветовая температура восстановлена");
        return;
    }
    let Some(program) = find_program("gammastep") else {
        status.set_text("Для применения требуется пакет gammastep");
        return;
    };
    let prog = program.to_string_lossy().into_owned();
    let temp = temperature.to_string();
    let started = run_command_background(&[&prog, "-P", "-O", &temp]);
    status.set_text(if started {
        "Тёплые цвета применены"
    } else {
        "Не удалось применить цветовую температуру"
    });
}

pub fn build_color_page(app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    let (scroll, container) = settings_page();
    container.append(&make_section_title("Ночной свет"));

    let card = gtk::Box::new(Orientation::Vertical, 12);
    card.add_css_class("ps-card");
    let warm_sw = gtk::Switch::new();
    card.append(&setting_with_hint(
        "Тёплые цвета",
        "Меньше синего света на всех экранах",
        &warm_sw,
    ));
    card.append(&make_field_header(
        "Цветовая температура",
        Some("Чем ниже значение, тем теплее изображение"),
    ));
    let temp_scale = gtk::Scale::with_range(Orientation::Horizontal, 2500.0, 6500.0, 100.0);
    format_units_scale(&temp_scale, " К");
    card.append(&temp_scale);
    container.append(&card);

    let status = plume::label("Стандартная цветовая температура", "ps-muted");
    container.append(&status);

    let mut enabled = false;
    let mut temperature = 4500.0;
    if let Some(key) = load_keyfile(&config_dir().join("color.ini"), glib::KeyFileFlags::NONE) {
        if let Ok(v) = key.boolean("Color", "warm") {
            enabled = v;
        }
        if let Ok(t) = key.integer("Color", "temperature")
            && (2500..=6500).contains(&t)
        {
            temperature = t as f64;
        }
    }
    app.color_loading.set(true);
    warm_sw.set_active(enabled);
    temp_scale.set_value(temperature);
    temp_scale.set_sensitive(enabled);
    app.color_loading.set(false);
    status.set_text(if enabled {
        "Тёплые цвета включены"
    } else {
        "Стандартная цветовая температура (6500 К)"
    });

    app.color_warm_switch.replace(Some(warm_sw.clone()));
    app.color_temperature_scale.replace(Some(temp_scale.clone()));
    app.color_status_label.replace(Some(status));

    warm_sw.connect_active_notify(glib::clone!(
        #[weak]
        app,
        move |_| {
            if !app.color_loading.get() {
                if let Some(id) = app.color_timeout.take() {
                    id.remove();
                }
                save_and_apply_color(&app);
            }
        }
    ));
    temp_scale.connect_value_changed(glib::clone!(
        #[weak]
        app,
        move |_| {
            if !app.color_loading.get() {
                if let Some(id) = app.color_timeout.take() {
                    id.remove();
                }
                let app_weak = Rc::downgrade(&app);
                let id = glib::timeout_add_local_once(
                    std::time::Duration::from_millis(150),
                    move || {
                        if let Some(app) = app_weak.upgrade() {
                            app.color_timeout.take();
                            save_and_apply_color(&app);
                        }
                    },
                );
                app.color_timeout.set(Some(id));
            }
        }
    ));
    scroll
}

fn make_printer_row(app: &Rc<SettingsApp>, name: &str, is_default: bool) -> gtk::Box {
    let row = gtk::Box::new(Orientation::Horizontal, 8);
    row.add_css_class("ps-card");
    let icon = gtk::Image::from_icon_name("printer-symbolic");
    icon.set_pixel_size(16);
    icon.add_css_class("ps-tool-icon");
    let text = gtk::Box::new(Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&plume::label(name, "ps-card-title"));
    text.append(&plume::label(
        if is_default {
            "Принтер по умолчанию"
        } else {
            "Готов к печати"
        },
        "ps-muted",
    ));
    row.append(&icon);
    row.append(&text);
    if !is_default {
        let set_default = gtk::Button::with_label("По умолчанию");
        set_default.add_css_class("ps-btn");
        let printer = name.to_owned();
        set_default.connect_clicked(glib::clone!(
            #[weak]
            app,
            move |_| {
                let ok = run_command_success(&["lpoptions", "-d", &printer]);
                refresh_printers(&app);
                if !ok
                    && let Some(lbl) = app.printers_status_label.borrow().as_ref()
                {
                    lbl.set_text("Не удалось изменить принтер по умолчанию");
                }
            }
        ));
        row.append(&set_default);
    }
    let remove = gtk::Button::with_label("Удалить");
    remove.add_css_class("ps-btn");
    let printer = name.to_owned();
    remove.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| {
            let ok = run_command_success(&["pkexec", "lpadmin", "-x", &printer]);
            refresh_printers(&app);
            if !ok
                && let Some(lbl) = app.printers_status_label.borrow().as_ref()
            {
                lbl.set_text("Не удалось удалить принтер");
            }
        }
    ));
    row.append(&remove);
    row
}

pub fn refresh_printers(app: &Rc<SettingsApp>) {
    let Some(list) = app.printers_list.borrow().clone() else {
        return;
    };
    clear_box(&list);
    if find_program("lpstat").is_none() {
        if let Some(btn) = app.printers_enable_button.borrow().as_ref() {
            btn.set_visible(false);
        }
        if let Some(btn) = app.printers_add_button.borrow().as_ref() {
            btn.set_sensitive(false);
        }
        if let Some(lbl) = app.printers_status_label.borrow().as_ref() {
            lbl.set_text("Компоненты печати CUPS не установлены");
        }
        return;
    }
    let active = run_command_capture(&["systemctl", "is-active", "cups.service"]).trim() == "active";
    if let Some(btn) = app.printers_enable_button.borrow().as_ref() {
        btn.set_visible(!active);
    }
    if let Some(btn) = app.printers_add_button.borrow().as_ref() {
        btn.set_sensitive(active);
    }
    if !active {
        if let Some(lbl) = app.printers_status_label.borrow().as_ref() {
            lbl.set_text("Служба печати CUPS выключена");
        }
        list.append(&plume::label(
            "Включи службу печати, чтобы добавлять и использовать принтеры.",
            "ps-muted",
        ));
        return;
    }
    let output = run_command_capture(&["lpstat", "-e"]);
    let default_name = parse_default_printer(&run_command_capture(&["lpstat", "-d"]));
    let mut count = 0usize;
    for raw in output.lines() {
        let name = raw.trim();
        if name.is_empty() {
            continue;
        }
        list.append(&make_printer_row(app, name, name == default_name));
        count += 1;
    }
    if let Some(lbl) = app.printers_status_label.borrow().as_ref() {
        lbl.set_text(if count > 0 {
            "Принтеры CUPS готовы к работе"
        } else {
            "Принтеры пока не добавлены"
        });
    }
}

fn open_add_printer_dialog(app: &Rc<SettingsApp>) {
    let Some(parent) = app.window.borrow().clone() else {
        return;
    };
    let window = plume::dialog_window(&parent, "Добавить принтер", 520, -1);
    let form = gtk::Box::new(Orientation::Vertical, 12);
    form.set_margin_top(20);
    form.set_margin_bottom(20);
    form.set_margin_start(20);
    form.set_margin_end(20);
    let title = plume::label("Добавить IPP-принтер", "ps-title");
    let name = gtk::Entry::new();
    name.add_css_class("ps-entry");
    name.set_placeholder_text(Some("Название принтера (латиницей без пробелов)"));
    let uri = gtk::Entry::new();
    uri.add_css_class("ps-entry");
    uri.set_placeholder_text(Some("Адрес IPP, например ipp://192.168.1.50/ipp/print"));
    let actions = gtk::Box::new(Orientation::Horizontal, 8);
    actions.set_halign(Align::End);
    let cancel = gtk::Button::with_label("Отмена");
    cancel.add_css_class("ps-btn");
    let confirm = gtk::Button::with_label("Добавить");
    confirm.add_css_class("ps-btn-primary");
    actions.append(&cancel);
    actions.append(&confirm);
    form.append(&title);
    form.append(&name);
    form.append(&uri);
    form.append(&actions);
    window.set_child(Some(&form));

    cancel.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| window.destroy()
    ));
    confirm.connect_clicked(glib::clone!(
        #[weak]
        app,
        #[weak]
        window,
        #[weak]
        name,
        #[weak]
        uri,
        move |_| {
            let pname = name.text();
            let puri = uri.text();
            if pname.is_empty() || puri.is_empty() {
                if let Some(lbl) = app.printers_status_label.borrow().as_ref() {
                    lbl.set_text("Укажи название и IPP-адрес принтера");
                }
                return;
            }
            let ok = run_command_success(&[
                "pkexec",
                "lpadmin",
                "-p",
                pname.as_str(),
                "-E",
                "-v",
                puri.as_str(),
                "-m",
                "everywhere",
            ]);
            window.destroy();
            refresh_printers(&app);
            if !ok
                && let Some(lbl) = app.printers_status_label.borrow().as_ref()
            {
                lbl.set_text("Не удалось добавить принтер: проверь название и адрес");
            }
        }
    ));
    window.present();
}

pub fn build_printers_page(app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    let (scroll, container) = settings_page();
    container.append(&make_section_title("Принтеры"));
    let status = plume::label("Проверка CUPS…", "ps-muted");
    container.append(&status);
    let actions = gtk::Box::new(Orientation::Horizontal, 8);
    let enable = gtk::Button::with_label("Включить печать");
    enable.add_css_class("ps-btn-primary");
    enable.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| {
            let ok = run_command_success(&["pkexec", "systemctl", "enable", "--now", "cups.service"]);
            refresh_printers(&app);
            if !ok
                && let Some(lbl) = app.printers_status_label.borrow().as_ref()
            {
                lbl.set_text("Не удалось включить службу печати");
            }
        }
    ));
    let add = gtk::Button::with_label("Добавить IPP-принтер");
    add.add_css_class("ps-btn-primary");
    add.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| open_add_printer_dialog(&app)
    ));
    let refresh = gtk::Button::with_label("Обновить");
    refresh.add_css_class("ps-btn");
    refresh.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| refresh_printers(&app)
    ));
    actions.append(&enable);
    actions.append(&add);
    actions.append(&refresh);
    container.append(&actions);
    let list = gtk::Box::new(Orientation::Vertical, 8);
    container.append(&list);

    app.printers_status_label.replace(Some(status));
    app.printers_enable_button.replace(Some(enable));
    app.printers_add_button.replace(Some(add));
    app.printers_list.replace(Some(list));
    scroll
}
