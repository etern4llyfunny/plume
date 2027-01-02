use super::{
    SettingsApp,
    widgets::{clear_box, make_info_row, make_section_title, settings_page},
};
use gtk::{Align, Orientation, PolicyType, gdk, gio, glib, pango, prelude::*};
use std::{collections::HashSet, env, fs, path::Path, rc::Rc, time::Duration};

fn read_os_pretty_name() -> String {
    glib::os_info("PRETTY_NAME")
        .filter(|s| !s.is_empty())
        .map_or_else(|| "Linux".to_owned(), |s| s.to_string())
}

fn read_kernel_release() -> String {
    fs::read_to_string("/proc/sys/kernel/osrelease")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "неизвестно".to_owned())
}

fn running_process_names() -> HashSet<String> {
    let mut names = HashSet::new();
    let my_uid = rustix::process::getuid().as_raw();
    let Ok(entries) = fs::read_dir("/proc") else {
        return names;
    };
    for entry in entries.flatten() {
        let fname = entry.file_name();
        let Some(s) = fname.to_str() else {
            continue;
        };
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let path = entry.path();
        if std::os::unix::fs::MetadataExt::uid(
            &match fs::metadata(&path) {
                Ok(m) => m,
                Err(_) => continue,
            },
        ) != my_uid
        {
            continue;
        }
        if let Ok(comm) = fs::read_to_string(path.join("comm")) {
            let trimmed = comm.trim();
            if !trimmed.is_empty() {
                names.insert(trimmed.to_owned());
            }
        }
    }
    names
}

fn session_protocol() -> &'static str {
    if env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) {
        "Wayland"
    } else if env::var_os("DISPLAY").is_some_and(|v| !v.is_empty()) {
        "X11"
    } else {
        ""
    }
}

fn detect_compositor(procs: &HashSet<String>, protocol: &str) -> (bool, String) {
    let is_wayfire = env::var_os("WAYFIRE_SOCKET").is_some_and(|v| !v.is_empty())
        || procs.contains("wayfire");
    let name = if is_wayfire {
        "Wayfire".to_owned()
    } else if env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|v| !v.is_empty())
        || procs.contains("Hyprland")
    {
        "Hyprland".to_owned()
    } else if env::var_os("SWAYSOCK").is_some_and(|v| !v.is_empty()) || procs.contains("sway") {
        "Sway".to_owned()
    } else {
        env::var("XDG_CURRENT_DESKTOP")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Неизвестно".to_owned())
    };
    let text = if protocol.is_empty() {
        name
    } else {
        format!("{name} ({protocol})")
    };
    (is_wayfire, text)
}

fn format_wayfire_compositor(version_out: &str, protocol: &str) -> Option<String> {
    let line = version_out.lines().next()?.trim();
    if line.is_empty() {
        return None;
    }
    let first = line.split_whitespace().next().unwrap_or("");
    let version = first.split('-').next().unwrap_or("").trim();
    let wlroots = line
        .split_whitespace()
        .find_map(|tok| tok.strip_prefix("wlroots-"))
        .filter(|v| !v.is_empty());
    let mut details = Vec::new();
    if let Some(wlr) = wlroots {
        details.push(format!("wlroots {wlr}"));
    }
    if !protocol.is_empty() {
        details.push(protocol.to_owned());
    }
    let title = if version.is_empty() {
        "Wayfire".to_owned()
    } else {
        format!("Wayfire {version}")
    };
    if details.is_empty() {
        Some(title)
    } else {
        Some(format!("{title} ({})", details.join(" · ")))
    }
}

fn detect_components(procs: &HashSet<String>, gtk_version: &str) -> String {
    let mut parts = Vec::with_capacity(3);
    if procs.contains("plume-panel") {
        parts.push("plume-panel");
    } else if procs.contains("waybar") {
        parts.push("Waybar");
    }
    if procs.contains("mako") {
        parts.push("Mako");
    } else if procs.contains("dunst") {
        parts.push("dunst");
    } else if procs.contains("swaync") {
        parts.push("SwayNC");
    }
    parts.push(gtk_version);
    parts.join(" · ")
}

fn repo_display() -> &'static str {
    let raw = env!("CARGO_PKG_REPOSITORY");
    raw.strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .unwrap_or(raw)
}

pub fn refresh_system_info(app: &Rc<SettingsApp>) {
    if let Some(lbl) = app.system_kernel_label.borrow().as_ref() {
        lbl.set_text(&read_kernel_release());
    }
    let procs = running_process_names();
    let gtk_ver = format!(
        "GTK {}.{}.{}",
        gtk::major_version(),
        gtk::minor_version(),
        gtk::micro_version()
    );
    if let Some(lbl) = app.system_components_label.borrow().as_ref() {
        lbl.set_text(&detect_components(&procs, &gtk_ver));
    }
    let protocol = session_protocol();
    let (is_wayfire, comp_base) = detect_compositor(&procs, protocol);
    let Some(comp_lbl) = app.system_compositor_label.borrow().clone() else {
        return;
    };
    comp_lbl.set_text(&comp_base);
    if is_wayfire {
        let lbl_weak = comp_lbl.downgrade();
        plume::query(&comp_lbl, &["wayfire", "--version"], move |out| {
            if let (Some(lbl), Some(text)) = (lbl_weak.upgrade(), out)
                && let Some(formatted) = format_wayfire_compositor(&text, protocol)
            {
                lbl.set_text(&formatted);
            }
        });
    }
}

fn make_distro_logo() -> gtk::Widget {
    let id = glib::os_info("ID");
    let logo = glib::os_info("LOGO");
    let theme = gdk::Display::default()
        .map(|display| gtk::IconTheme::for_display(&display));
    let mut widget: Option<gtk::Image> = None;

    if let (Some(logo), Some(theme)) = (logo.as_deref(), theme.as_ref())
        && !logo.is_empty()
        && !logo.contains('/')
        && theme.has_icon(logo)
    {
        widget = Some(gtk::Image::from_icon_name(logo));
    }

    if widget.is_none() && id.as_deref() == Some("ouvert") {
        for path in [
            "/usr/share/pixmaps/ouvert-logo.png",
            "/usr/share/pixmaps/ouvert-logo.svg",
            "/usr/share/pixmaps/ouvert.png",
            "/usr/share/ouvert/ouvert-logo.png",
            "/usr/share/icons/hicolor/512x512/apps/ouvert-logo.png",
            "/usr/share/icons/hicolor/scalable/apps/ouvert-logo.svg",
        ] {
            if Path::new(path).is_file() {
                widget = Some(gtk::Image::from_file(path));
                break;
            }
        }
    }

    if widget.is_none()
        && let (Some(id), Some(theme)) = (id.as_deref(), theme.as_ref())
        && !id.is_empty()
    {
        let first = format!("distributor-logo-{id}");
        let second = format!("{id}-logo");
        if theme.has_icon(&first) {
            widget = Some(gtk::Image::from_icon_name(&first));
        } else if theme.has_icon(&second) {
            widget = Some(gtk::Image::from_icon_name(&second));
        }
    }

    const DISTROS: &[(&str, &str, Option<&str>, Option<&str>)] = &[
        ("arch", "archlinux-logo", Some("\u{f303}"), Some("#1793d1")),
        ("debian", "debian-logo", Some("\u{f306}"), Some("#d70a53")),
        ("fedora", "fedora-logo", Some("\u{f30a}"), Some("#51a2da")),
        ("ubuntu", "ubuntu-logo", Some("\u{f31b}"), Some("#e95420")),
        ("linuxmint", "linuxmint-logo", Some("\u{f30e}"), Some("#69a942")),
        ("manjaro", "manjaro-logo", Some("\u{f312}"), Some("#35bf5c")),
        ("opensuse-leap", "opensuse-logo", Some("\u{f314}"), Some("#73ba25")),
        ("opensuse-tumbleweed", "opensuse-logo", Some("\u{f314}"), Some("#73ba25")),
        ("gentoo", "gentoo-logo", Some("\u{f30d}"), Some("#a698cf")),
        ("alpine", "alpine-logo", Some("\u{f300}"), Some("#0d8cbb")),
        ("nixos", "nix-snowflake", Some("\u{f313}"), Some("#7ebae4")),
        ("ouvert", "ouvert-logo", None, None),
    ];
    let mut glyph = "\u{f17c}";
    let mut color = None;
    if widget.is_none()
        && let Some(id) = id.as_deref()
    {
        for (did, icon, dglyph, dcolor) in DISTROS {
            if *did == id {
                if theme.as_ref().is_some_and(|t| t.has_icon(icon)) {
                    widget = Some(gtk::Image::from_icon_name(icon));
                }
                if let Some(dglyph) = dglyph {
                    glyph = dglyph;
                    color = *dcolor;
                }
                break;
            }
        }
    }

    let result: gtk::Widget = if let Some(image) = widget {
        image.set_pixel_size(48);
        image.upcast()
    } else {
        let label = gtk::Label::new(None);
        let markup = match color {
            Some(c) => format!(
                "<span font_family=\"Symbols Nerd Font\" size=\"36000\" foreground=\"{c}\">{}</span>",
                glib::markup_escape_text(glyph)
            ),
            None => format!(
                "<span font_family=\"Symbols Nerd Font\" size=\"36000\">{}</span>",
                glib::markup_escape_text(glyph)
            ),
        };
        label.set_markup(&markup);
        label.upcast()
    };
    result.set_size_request(56, 56);
    result.set_valign(Align::Center);
    result.set_tooltip_text(Some(id.as_deref().filter(|s| !s.is_empty()).unwrap_or("Linux")));
    result
}

fn make_distro_row(name: &str) -> gtk::Box {
    let row = gtk::Box::new(Orientation::Horizontal, 16);
    row.append(&make_distro_logo());
    let text = gtk::Box::new(Orientation::Vertical, 4);
    text.set_hexpand(true);
    text.set_valign(Align::Center);
    let title = plume::label(name, "ps-card-title");
    title.set_wrap(true);
    text.append(&title);
    text.append(&plume::label("Дистрибутив", "ps-muted"));
    row.append(&text);
    row
}

pub fn stop_system_check(app: &SettingsApp) {
    if app.system_installing.get() {
        return;
    }
    if let Some(process) = app.system_process.borrow().clone() {
        plume::kill_group(&process);
        let pid_opt = process
            .identifier()
            .and_then(|id| id.as_str().parse::<i32>().ok())
            .filter(|&p| p > 1);
        glib::timeout_add_seconds_local_once(2, move || {
            if process.has_exited() {
                return;
            }
            if let Some(raw_pid) = pid_opt
                && let Some(pid) = rustix::process::Pid::from_raw(raw_pid)
            {
                let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
            }
            process.force_exit();
        });
    }
}

pub fn refresh_about_logo(app: &SettingsApp) {
    let Some(img) = app.about_logo.borrow().clone() else {
        return;
    };
    let mode = app.mode.borrow().clone();
    let logo_mode = if mode == "light"
        || (mode == "custom" && plume::palette::is_light_tint(&app.tint.borrow()))
    {
        "light"
    } else {
        mode.as_str()
    };
    if let Some(svg) = plume::runtime::render_logo_svg("mono", logo_mode)
        && let Some(tex) = plume::svg_texture(&svg, 112)
    {
        img.set_paintable(Some(&tex));
        return;
    }
    let logo = plume::root_dir().join("assets").join("plume-logo-clean.svg");
    if logo.is_file() {
        img.set_from_file(Some(&logo));
    } else {
        img.set_icon_name(Some("preferences-system"));
    }
}

fn build_about_box(app: &Rc<SettingsApp>) -> gtk::Box {
    let container = gtk::Box::new(Orientation::Vertical, 16);
    let hero = gtk::Box::new(Orientation::Horizontal, 16);
    hero.add_css_class("ps-card");

    let img = gtk::Image::new();
    img.set_pixel_size(56);
    app.about_logo.replace(Some(img.clone()));
    refresh_about_logo(app);
    hero.append(&img);

    let htxt = gtk::Box::new(Orientation::Vertical, 4);
    htxt.set_valign(Align::Center);
    htxt.append(&plume::label("Plume", "ps-hero-title"));
    let ver = plume::label(concat!("Версия ", env!("CARGO_PKG_VERSION")), "ps-muted");
    ver.set_wrap(true);
    htxt.append(&ver);
    hero.append(&htxt);
    container.append(&hero);

    let card = gtk::Box::new(Orientation::Vertical, 12);
    card.add_css_class("ps-card");
    let os_name = read_os_pretty_name();
    card.append(&make_distro_row(&os_name));
    let kernel_row = make_info_row("Ядро", &read_kernel_release());
    let comp_row = make_info_row("Композитор", "…");
    let comps_row = make_info_row("Компоненты", "…");
    app.system_kernel_label
        .replace(kernel_row.last_child().and_downcast::<gtk::Label>());
    app.system_compositor_label
        .replace(comp_row.last_child().and_downcast::<gtk::Label>());
    app.system_components_label
        .replace(comps_row.last_child().and_downcast::<gtk::Label>());
    card.append(&kernel_row);
    card.append(&comp_row);
    card.append(&comps_row);
    card.append(&make_info_row("Репозиторий", repo_display()));
    container.append(&card);
    refresh_system_info(app);
    container
}

const UPDATE_HINT: &str = "Установка потребует подтверждения в терминале";

fn update_row(text: &str) -> gtk::Box {
    let row = gtk::Box::new(Orientation::Horizontal, 12);
    row.set_tooltip_text(Some(text));
    let (package, versions) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    let name = plume::label(package, "");
    name.set_selectable(true);
    name.set_hexpand(true);
    name.set_ellipsize(pango::EllipsizeMode::End);
    row.append(&name);
    if !versions.is_empty() {
        let change = plume::label(&versions.trim().replace(" -> ", " → "), "ps-muted");
        change.add_css_class("ps-version");
        change.set_selectable(true);
        change.set_xalign(1.0);
        change.set_ellipsize(pango::EllipsizeMode::Middle);
        row.append(&change);
    }
    row
}

fn show_update_results(app: &SettingsApp, visible: bool) {
    if let Some(results) = app.system_results.borrow().as_ref() {
        if visible && let Some(list) = app.system_updates_list.borrow().as_ref() {
            let (_, natural, _, _) = list.measure(Orientation::Vertical, -1);
            results.set_min_content_height(natural.min(results.max_content_height()));
        }
        results.set_visible(visible);
    }
    if let Some(install) = app.system_install_button.borrow().as_ref() {
        install.set_visible(visible);
    }
    if let Some(check) = app.system_updates_button.borrow().as_ref() {
        let (old, new, label) = if visible {
            ("ps-btn-primary", "ps-btn", "Проверить снова")
        } else {
            ("ps-btn", "ps-btn-primary", "Проверить обновления")
        };
        check.remove_css_class(old);
        check.add_css_class(new);
        check.set_label(label);
    }
    if let Some(cancel) = app.system_cancel_button.borrow().as_ref() {
        cancel.set_label(if visible { "Скрыть список" } else { "Отменить проверку" });
    }
}

fn on_system_check_updates(app: &Rc<SettingsApp>, button: &gtk::Button) {
    if app.system_updates_running.get() {
        return;
    }
    show_update_results(app, false);
    if let Some(c) = app.system_cancel_button.borrow().as_ref() {
        c.set_sensitive(false);
    }
    if let Some(lbl) = app.system_updates_label.borrow().as_ref() {
        lbl.set_text("Проверка обновлений…");
    }
    let process = match plume::spawn_group(&["checkupdates"]) {
        Ok(proc) => proc,
        Err(_) => {
            if let Some(lbl) = app.system_updates_label.borrow().as_ref() {
                lbl.set_text("Установите пакет pacman-contrib для проверки обновлений");
            }
            return;
        }
    };
    app.system_updates_running.set(true);
    app.system_updates_cancelled.set(false);
    app.system_updates_timed_out.set(false);
    app.system_process.replace(Some(process.clone()));
    if let Some(btn) = app.system_install_button.borrow().as_ref() {
        btn.set_sensitive(true);
    }
    button.set_sensitive(false);
    if let Some(c) = app.system_cancel_button.borrow().as_ref() {
        c.set_sensitive(true);
    }
    let app_weak = Rc::downgrade(app);
    let timeout = glib::timeout_add_local_once(Duration::from_secs(30), move || {
        let Some(app) = app_weak.upgrade() else {
            return;
        };
        app.system_check_timeout.set(None);
        if app.system_updates_running.get() && !app.system_installing.get() {
            app.system_updates_timed_out.set(true);
            stop_system_check(&app);
        }
    });
    app.system_check_timeout.set(Some(timeout));

    let app_weak = Rc::downgrade(app);
    let proc_check = process.clone();
    process.communicate_utf8_async(None, gio::Cancellable::NONE, move |res| {
        let Some(app) = app_weak.upgrade() else {
            return;
        };
        if app
            .system_process
            .borrow()
            .as_ref()
            .is_none_or(|cur| cur != &proc_check)
        {
            return;
        }
        if let Some(id) = app.system_check_timeout.take() {
            id.remove();
        }
        app.system_process.replace(None);
        app.system_updates_running.set(false);
        if let Some(btn) = app.system_updates_button.borrow().as_ref() {
            btn.set_sensitive(true);
        }
        if let Some(btn) = app.system_cancel_button.borrow().as_ref() {
            btn.set_sensitive(false);
        }
        show_update_results(&app, false);
        if let Some(list) = app.system_updates_list.borrow().as_ref() {
            clear_box(list);
        }

        let (received, stdout, stderr) = match res {
            Ok((out, err)) => (true, out.unwrap_or_default(), err.unwrap_or_default()),
            Err(_) => (false, glib::GString::from(""), glib::GString::from("")),
        };
        let exit_status = if received && proc_check.has_exited() {
            proc_check.exit_status()
        } else {
            -1
        };
        let Some(lbl) = app.system_updates_label.borrow().clone() else {
            return;
        };
        let stderr_t = stderr.trim();
        let stdout_t = stdout.trim();
        if app.system_updates_cancelled.get() {
            lbl.set_text("Проверка отменена");
        } else if app.system_updates_timed_out.get() {
            lbl.set_text(
                "Проверка заняла больше 30 секунд. Проверьте подключение к сети и зеркала pacman.",
            );
        } else if exit_status == 2 {
            lbl.set_text("Обновлений нет");
        } else if !received || exit_status != 0 {
            lbl.set_text(if !stderr_t.is_empty() {
                stderr_t
            } else {
                "Не удалось проверить обновления"
            });
        } else if stdout_t.is_empty() {
            lbl.set_text("Обновлений нет");
        } else {
            let mut count = 0usize;
            if let Some(list) = app.system_updates_list.borrow().as_ref() {
                for raw in stdout_t.lines() {
                    let text = raw.trim();
                    if text.is_empty() {
                        continue;
                    }
                    list.append(&update_row(text));
                    count += 1;
                }
            }
            lbl.set_text(&if count == 0 {
                "Обновлений нет".to_owned()
            } else {
                format!("Доступно обновлений: {count}")
            });
            show_update_results(&app, count > 0);
            if let Some(c) = app.system_cancel_button.borrow().as_ref() {
                c.set_sensitive(count > 0);
            }
        }
    });
}

fn on_system_install(app: &Rc<SettingsApp>, button: &gtk::Button) {
    if app.system_updates_running.get() {
        return;
    }
    let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::NONE);
    let process = match launcher.spawn(&[
        std::ffi::OsStr::new("plume-terminal"),
        std::ffi::OsStr::new("--title"),
        std::ffi::OsStr::new("Обновление системы — Plume"),
        std::ffi::OsStr::new("-e"),
        std::ffi::OsStr::new("sh"),
        std::ffi::OsStr::new("-c"),
        std::ffi::OsStr::new(
            "sudo pacman -Syu; result=$?; printf '\\nКод завершения: %s\\nНажмите Enter, чтобы закрыть окно.\\n' \"$result\"; read -r answer; exit \"$result\"",
        ),
    ]) {
        Ok(proc) => proc,
        Err(_) => {
            if let Some(lbl) = app.system_updates_label.borrow().as_ref() {
                lbl.set_text("Не удалось открыть Терминал Plume для обновления");
            }
            return;
        }
    };
    app.system_process.replace(Some(process.clone()));
    app.system_installing.set(true);
    app.system_updates_running.set(true);
    if let Some(btn) = app.system_updates_button.borrow().as_ref() {
        btn.set_sensitive(false);
    }
    button.set_sensitive(false);
    if let Some(btn) = app.system_cancel_button.borrow().as_ref() {
        btn.set_sensitive(false);
    }
    if let Some(lbl) = app.system_updates_label.borrow().as_ref() {
        lbl.set_text("Подтвердите обновление в терминале");
    }
    let app_weak = Rc::downgrade(app);
    let proc_wait = process.clone();
    process.wait_async(gio::Cancellable::NONE, move |_| {
        let Some(app) = app_weak.upgrade() else {
            return;
        };
        if app
            .system_process
            .borrow()
            .as_ref()
            .is_none_or(|cur| cur != &proc_wait)
        {
            return;
        }
        app.system_process.replace(None);
        app.system_installing.set(false);
        app.system_updates_running.set(false);
        if let Some(btn) = app.system_updates_button.borrow().as_ref() {
            btn.set_sensitive(true);
        }
        show_update_results(&app, false);
        if let Some(lbl) = app.system_updates_label.borrow().as_ref() {
            lbl.set_text("Окно обновления закрыто. Проверьте обновления ещё раз.");
        }
    });
}

pub fn build_system_page(app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    let (scroll, container) = settings_page();
    container.append(&make_section_title("О системе"));
    container.append(&build_about_box(app));

    let updates = gtk::Box::new(Orientation::Vertical, 12);
    updates.add_css_class("ps-card");
    updates.append(&plume::label("Обновления пакетов", "ps-card-title"));
    let label = plume::label(UPDATE_HINT, "ps-muted");
    label.set_wrap(true);
    label.set_wrap_mode(pango::WrapMode::WordChar);
    label.set_max_width_chars(60);

    let check = gtk::Button::with_label("Проверить обновления");
    check.add_css_class("ps-btn-primary");
    check.set_halign(Align::Start);
    check.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |btn| on_system_check_updates(&app, btn)
    ));

    let actions = gtk::Box::new(Orientation::Horizontal, 8);
    let install = gtk::Button::with_label("Обновить систему…");
    install.add_css_class("ps-btn-primary");
    install.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |btn| on_system_install(&app, btn)
    ));
    install.set_visible(false);

    let cancel = gtk::Button::with_label("Отменить проверку");
    cancel.add_css_class("ps-btn");
    cancel.set_sensitive(false);
    cancel.bind_property("sensitive", &cancel, "visible").sync_create().build();
    cancel.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |btn| {
            if app.system_installing.get() {
                return;
            }
            if !app.system_updates_running.get() {
                show_update_results(&app, false);
                if let Some(b) = app.system_install_button.borrow().as_ref() {
                    b.set_sensitive(false);
                }
                btn.set_sensitive(false);
                if let Some(lbl) = app.system_updates_label.borrow().as_ref() {
                    lbl.set_text(UPDATE_HINT);
                }
                return;
            }
            app.system_updates_cancelled.set(true);
            btn.set_sensitive(false);
            if let Some(lbl) = app.system_updates_label.borrow().as_ref() {
                lbl.set_text("Отмена проверки…");
            }
            stop_system_check(&app);
        }
    ));
    actions.append(&check);
    actions.append(&install);
    actions.append(&cancel);

    let list = gtk::Box::new(Orientation::Vertical, 8);
    let list_scroll = gtk::ScrolledWindow::new();
    list_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    list_scroll.set_max_content_height(240);
    list_scroll.set_propagate_natural_height(true);
    list_scroll.set_child(Some(&list));
    list_scroll.set_visible(false);

    updates.append(&label);
    updates.append(&actions);
    updates.append(&list_scroll);
    container.append(&updates);

    app.system_updates_label.replace(Some(label));
    app.system_updates_button.replace(Some(check));
    app.system_install_button.replace(Some(install));
    app.system_cancel_button.replace(Some(cancel));
    app.system_results.replace(Some(list_scroll));
    app.system_updates_list.replace(Some(list));
    scroll
}

#[cfg(test)]
mod tests {
    use super::{detect_components, format_wayfire_compositor};
    use std::collections::HashSet;

    #[test]
    fn parses_wayfire_version_and_wlroots() {
        let out = "0.11.0-d3990237 (Jul 31 2026) branch makepkg wlroots-0.20.2\n";
        assert_eq!(
            format_wayfire_compositor(out, "Wayland").as_deref(),
            Some("Wayfire 0.11.0 (wlroots 0.20.2 · Wayland)")
        );
        assert_eq!(
            format_wayfire_compositor("0.10.1\n", "Wayland").as_deref(),
            Some("Wayfire 0.10.1 (Wayland)")
        );
        assert_eq!(format_wayfire_compositor("", "Wayland"), None);
    }

    #[test]
    fn detects_running_components_dynamically() {
        let procs: HashSet<String> = ["plume-panel", "mako"].into_iter().map(str::to_owned).collect();
        assert_eq!(
            detect_components(&procs, "GTK 4.24.2"),
            "plume-panel · Mako · GTK 4.24.2"
        );
        let legacy: HashSet<String> = ["waybar", "dunst"].into_iter().map(str::to_owned).collect();
        assert_eq!(
            detect_components(&legacy, "GTK 4.24.2"),
            "Waybar · dunst · GTK 4.24.2"
        );
    }
}
