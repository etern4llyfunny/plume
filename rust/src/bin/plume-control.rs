#![forbid(unsafe_code)]

use gtk::{Orientation, gio, glib, prelude::*};
use std::{cell::Cell, ffi::CStr, rc::Rc};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TileKind {
    Wifi,
    Bluetooth,
    Quiet,
    Dark,
}

impl TileKind {
    const ALL: [Self; 4] = [Self::Wifi, Self::Bluetooth, Self::Quiet, Self::Dark];

    fn title(self) -> &'static str {
        match self {
            Self::Wifi => "Wi-Fi",
            Self::Bluetooth => "Bluetooth",
            Self::Quiet => "Не беспокоить",
            Self::Dark => "Тёмная тема",
        }
    }

    fn query_argv(self) -> Option<&'static [&'static str]> {
        match self {
            Self::Wifi => Some(&["nmcli", "-t", "-f", "WIFI-HW,WIFI", "general"]),
            Self::Bluetooth => Some(&["bluetoothctl", "show"]),
            Self::Quiet => Some(&["makoctl", "mode"]),
            Self::Dark => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TileView {
    available: bool,
    active: bool,
    icon: &'static str,
    hint: &'static str,
}

fn parse_status(kind: TileKind, output: Option<&str>, is_light: bool) -> TileView {
    let (available, active, icon, blocked) = match kind {
        TileKind::Wifi => {
            let available = matches!(output, Some("enabled:enabled" | "enabled:disabled"));
            let active = available && output == Some("enabled:enabled");
            let blocked = output.is_some_and(|text| text.starts_with("disabled:"));
            let icon = if active {
                "network-wireless-signal-good-symbolic"
            } else {
                "network-wireless-offline-symbolic"
            };
            (available, active, icon, blocked)
        }
        TileKind::Bluetooth => {
            let available = output.is_some_and(|text| text.contains("Powered: "));
            let active = available && output.is_some_and(|text| text.contains("Powered: yes"));
            let icon = if active {
                "bluetooth-active-symbolic"
            } else {
                "bluetooth-disabled-symbolic"
            };
            (available, active, icon, false)
        }
        TileKind::Quiet => {
            let available = output.is_some();
            let active =
                available && output.is_some_and(|text| text.lines().any(|l| l.trim() == "do-not-disturb"));
            let icon = if active {
                "notifications-disabled-symbolic"
            } else {
                "preferences-system-notifications-symbolic"
            };
            (available, active, icon, false)
        }
        TileKind::Dark => {
            let active = !is_light;
            let icon = if active {
                "weather-clear-night-symbolic"
            } else {
                "weather-clear-symbolic"
            };
            (true, active, icon, false)
        }
    };
    let hint = if blocked {
        "Заблокирован"
    } else if !available {
        "Недоступно"
    } else if active {
        "Включено"
    } else {
        "Выключено"
    };
    TileView {
        available,
        active,
        icon,
        hint,
    }
}

struct Tile {
    kind: TileKind,
    button: gtk::Button,
    icon: gtk::Image,
    hint: gtk::Label,
    error: gtk::Label,
    active: Cell<bool>,
}

impl Tile {
    fn apply(&self, view: TileView) {
        self.active.set(view.active);
        self.icon.set_icon_name(Some(view.icon));
        self.hint.set_text(view.hint);
        self.button.set_sensitive(view.available);
        if view.active {
            self.button.add_css_class("selected");
        } else {
            self.button.remove_css_class("selected");
        }
        self.button.update_state(&[gtk::accessible::State::Pressed(
            if view.active {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            },
        )]);
    }

    fn refresh(self: &Rc<Self>) {
        let Some(argv) = self.kind.query_argv() else {
            self.apply(parse_status(self.kind, Some(""), plume::is_light_theme()));
            return;
        };
        let weak = Rc::downgrade(self);
        plume::query(&self.button, argv, move |output| {
            if let Some(tile) = weak.upgrade() {
                tile.apply(parse_status(tile.kind, output.as_deref(), false));
            }
        });
    }

    fn toggle(self: &Rc<Self>) {
        let active = self.active.get();
        let action = if active { "off" } else { "on" };
        if self.kind == TileKind::Dark {
            let prev_mode = if active { c"dark" } else { c"light" };
            let next_mode = if active { c"light" } else { c"dark" };
            if plume::set_pref(c"theme.ini", c"mode", next_mode).is_err() {
                self.error.set_visible(true);
                return;
            }
            if plume::sync_wallpaper_for_mode(active).is_err() {
                let _ = plume::set_pref(c"theme.ini", c"mode", prev_mode);
                self.error.set_visible(true);
                return;
            }
            self.button.set_sensitive(false);
            let weak = Rc::downgrade(self);
            if let Ok(proc) = gio::Subprocess::newv(
                &[std::ffi::OsStr::new("plume-apply-theme")],
                gio::SubprocessFlags::NONE,
            ) {
                proc.wait_check_async(gio::Cancellable::NONE, move |res| {
                    if let Some(tile) = weak.upgrade() {
                        tile.error.set_visible(res.is_err());
                        tile.refresh();
                    }
                });
            } else {
                let _ = plume::set_pref(c"theme.ini", c"mode", prev_mode);
                self.error.set_visible(true);
                self.refresh();
            }
            return;
        }
        self.button.set_sensitive(false);
        let wifi_argv;
        let bt_argv;
        let command: &[&str] = match self.kind {
            TileKind::Wifi => {
                wifi_argv = ["nmcli", "radio", "wifi", action];
                &wifi_argv
            }
            TileKind::Bluetooth => {
                bt_argv = ["bluetoothctl", "power", action];
                &bt_argv
            }
            TileKind::Quiet => &["makoctl", "mode", "-t", "do-not-disturb"],
            TileKind::Dark => unreachable!(),
        };
        let weak = Rc::downgrade(self);
        plume::query(&self.button, command, move |output| {
            if let Some(tile) = weak.upgrade() {
                tile.error.set_visible(output.is_none());
                tile.refresh();
            }
        });
    }
}

fn make_tile(kind: TileKind, error: &gtk::Label) -> Rc<Tile> {
    let button = gtk::Button::new();
    button.add_css_class("control-tile");
    button.set_sensitive(false);
    let content = gtk::Box::new(Orientation::Horizontal, 8);
    let icon = gtk::Image::new();
    icon.set_pixel_size(16);
    let text = gtk::Box::new(Orientation::Vertical, 2);
    let hint = plume::label("Проверка…", "plume-muted");
    text.append(&plume::label(kind.title(), "plume-title"));
    text.append(&hint);
    content.append(&icon);
    content.append(&text);
    button.set_child(Some(&content));

    let tile = Rc::new(Tile {
        kind,
        button,
        icon,
        hint,
        error: error.clone(),
        active: Cell::new(false),
    });
    tile.button.connect_clicked(glib::clone!(
        #[weak]
        tile,
        move |_| tile.toggle()
    ));
    tile.refresh();
    tile
}

fn open_button(
    container: &gtk::Box,
    window: &gtk::ApplicationWindow,
    icon: &'static CStr,
    title: &'static CStr,
    program: &'static CStr,
) {
    let button = plume::icon_button(icon, title);
    button.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| {
            if plume::start(program, None) {
                window.close();
            }
        }
    ));
    container.append(&button);
}

fn activate(app: &gtk::Application) {
    if let Some(previous) = app.windows().first() {
        previous.close();
        return;
    }
    let card = gtk::Box::new(Orientation::Vertical, 12);
    card.add_css_class("control");
    let window = plume::popup(app, &card, c"plume-control", plume::PopupAnchor::Status);

    let heading = gtk::Box::new(Orientation::Horizontal, 8);
    let title = plume::label("Быстрые настройки", "plume-heading");
    title.set_hexpand(true);
    heading.append(&title);
    open_button(
        &heading,
        &window,
        c"preferences-system-symbolic",
        c"Все настройки",
        c"plume-settings",
    );
    card.append(&heading);

    let error = plume::label("Не удалось применить настройку", "error");
    error.set_visible(false);
    let grid = gtk::Grid::new();
    grid.set_row_spacing(8);
    grid.set_column_spacing(8);
    grid.set_column_homogeneous(true);
    let mut tiles = Vec::with_capacity(TileKind::ALL.len());
    for (index, kind) in TileKind::ALL.into_iter().enumerate() {
        let tile = make_tile(kind, &error);
        grid.attach(&tile.button, (index % 2) as i32, (index / 2) as i32, 1, 1);
        tiles.push(tile);
    }
    card.append(&grid);

    let levels = gtk::Box::new(Orientation::Vertical, 4);
    levels.append(&plume::mixer(plume::MixerView::Level));
    levels.append(&plume::brightness(true));
    card.append(&levels);
    card.append(&error);
    card.append(&gtk::Separator::new(Orientation::Horizontal));

    let links = gtk::Box::new(Orientation::Horizontal, 8);
    open_button(
        &links,
        &window,
        c"network-wired-symbolic",
        c"Сеть и Bluetooth",
        c"plume-net",
    );
    open_button(
        &links,
        &window,
        c"audio-speakers-symbolic",
        c"Устройства звука",
        c"plume-audio",
    );
    open_button(
        &links,
        &window,
        c"camera-photo-symbolic",
        c"Снимок экрана",
        c"plume-screenshot-ui",
    );
    open_button(
        &links,
        &window,
        c"power-profile-performance-symbolic",
        c"Системный монитор",
        c"plume-monitor",
    );
    let spacer = gtk::Box::new(Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    links.append(&spacer);
    open_button(
        &links,
        &window,
        c"system-shutdown-symbolic",
        c"Завершение работы",
        c"plume-power",
    );
    card.append(&links);

    plume::watch_popup_style(&window, "control", "control", 352, 16, |_| {});
    // Keep tile controllers alive until the popup window closes.
    window.connect_destroy(move |_| {
        let _ = &tiles;
    });
    window.set_visible(true);
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::new(Some("org.plume.Control"), gio::ApplicationFlags::empty());
    app.connect_activate(activate);
    app.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wifi_status_handles_enabled_disabled_and_blocked() {
        let on = parse_status(TileKind::Wifi, Some("enabled:enabled"), false);
        assert!(on.available && on.active && on.hint == "Включено");
        let off = parse_status(TileKind::Wifi, Some("enabled:disabled"), false);
        assert!(off.available && !off.active && off.hint == "Выключено");
        let blocked = parse_status(TileKind::Wifi, Some("disabled:disabled"), false);
        assert!(!blocked.available && !blocked.active && blocked.hint == "Заблокирован");
    }

    #[test]
    fn bluetooth_quiet_and_theme_tiles_parse_correctly() {
        let bt = parse_status(TileKind::Bluetooth, Some("Controller\n\tPowered: yes"), false);
        assert!(bt.available && bt.active);
        let bt_missing = parse_status(TileKind::Bluetooth, None, false);
        assert!(!bt_missing.available && bt_missing.hint == "Недоступно");
        let quiet = parse_status(TileKind::Quiet, Some("default\ndo-not-disturb"), false);
        assert!(quiet.available && quiet.active);
        let dark = parse_status(TileKind::Dark, Some(""), false);
        assert!(dark.available && dark.active);
        let light = parse_status(TileKind::Dark, Some(""), true);
        assert!(light.available && !light.active);
    }
}
