#![forbid(unsafe_code)]

use gtk::{Orientation, gio, glib, prelude::*};
use plume::sound::{self, Sound, SoundStatus};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    time::Duration,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Command {
    Volume,
    Louder,
    Quieter,
    Mute,
    Mic,
    MicMute,
    Brightness,
    Lighter,
    Darker,
    CapsOn,
    CapsOff,
}

impl Command {
    fn parse(kind: &str, action: &str) -> Option<Self> {
        Some(match (kind, action) {
            ("volume", "") => Self::Volume,
            ("volume", "up") => Self::Louder,
            ("volume", "down") => Self::Quieter,
            ("volume", "mute") => Self::Mute,
            ("mic", "") => Self::Mic,
            ("mic", "toggle") => Self::MicMute,
            ("brightness", "") => Self::Brightness,
            ("brightness", "up") => Self::Lighter,
            ("brightness", "down") => Self::Darker,
            ("caps", "on") => Self::CapsOn,
            ("caps", "off") => Self::CapsOff,
            _ => return None,
        })
    }

    fn is_mic(self) -> bool {
        matches!(self, Self::Mic | Self::MicMute)
    }

    fn is_brightness(self) -> bool {
        matches!(self, Self::Brightness | Self::Lighter | Self::Darker)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Idle,
    Reading,
    Setting,
    Backlight,
}

fn next_volume(current: i32, louder: bool) -> i32 {
    if louder {
        if current > 100 {
            current
        } else {
            (current + 5).min(100)
        }
    } else {
        (current - 5).max(0)
    }
}

struct Widgets {
    window: gtk::ApplicationWindow,
    icon: gtk::Image,
    title: gtk::Label,
    bar: gtk::ProgressBar,
    value: gtk::Label,
}

struct OsdState {
    widgets: RefCell<Option<Widgets>>,
    sound: RefCell<Option<Rc<Sound>>>,
    phase: Cell<Phase>,
    command: Cell<Option<Command>>,
    command_gen: Cell<u64>,
    audio_waiting: Cell<bool>,
    pending: RefCell<VecDeque<Command>>,
    hide_timer: RefCell<Option<glib::SourceId>>,
    watchdog: RefCell<Option<glib::SourceId>>,
    next: RefCell<Option<glib::SourceId>>,
    css_installed: Cell<bool>,
}

impl Default for OsdState {
    fn default() -> Self {
        Self {
            widgets: RefCell::default(),
            sound: RefCell::default(),
            phase: Cell::new(Phase::Idle),
            command: Cell::new(None),
            command_gen: Cell::new(0),
            audio_waiting: Cell::new(false),
            pending: RefCell::default(),
            hide_timer: RefCell::default(),
            watchdog: RefCell::default(),
            next: RefCell::default(),
            css_installed: Cell::new(false),
        }
    }
}

impl Drop for OsdState {
    fn drop(&mut self) {
        if let Some(id) = self.hide_timer.borrow_mut().take() {
            id.remove();
        }
        if let Some(id) = self.watchdog.borrow_mut().take() {
            id.remove();
        }
        if let Some(id) = self.next.borrow_mut().take() {
            id.remove();
        }
    }
}

impl OsdState {
    fn build_window(&self, app: &gtk::Application) {
        if self.widgets.borrow().is_some() {
            return;
        }
        plume::install_style(app);
        let window = gtk::ApplicationWindow::new(app);
        window.add_css_class("plume-overlay");
        plume::osd_layer_init(&window);
        if !self.css_installed.replace(true) {
            // Adwaita's default progressbar sets negative horizontal margins; paired
            // with border: 0 in shell.css that makes GtkGizmo report min width -2.
            let fix = gtk::CssProvider::new();
            fix.load_from_string(".osd-bar progress { margin: 0; }");
            gtk::style_context_add_provider_for_display(
                &WidgetExt::display(&window),
                &fix,
                gtk::STYLE_PROVIDER_PRIORITY_USER + 4,
            );
        }

        let card = gtk::Box::new(Orientation::Vertical, 8);
        card.add_css_class("plume-surface");
        card.add_css_class("osd-card");
        let top = gtk::Box::new(Orientation::Horizontal, 10);
        let icon = gtk::Image::new();
        icon.set_pixel_size(22);
        let title = plume::label("", "plume-title");
        title.set_hexpand(true);
        let value = gtk::Label::new(None);
        value.add_css_class("osd-val");
        value.set_xalign(1.0);
        top.append(&icon);
        top.append(&title);
        top.append(&value);

        let bar = gtk::ProgressBar::new();
        bar.add_css_class("osd-bar");
        card.append(&top);
        card.append(&bar);
        window.set_child(Some(&card));

        self.widgets.replace(Some(Widgets {
            window,
            icon,
            title,
            bar,
            value,
        }));
    }

    fn show(self: &Rc<Self>, icon_name: &str, title: &str, percent: i32, text_state: Option<&str>) {
        if let Some(id) = self.watchdog.borrow_mut().take() {
            id.remove();
        }
        self.phase.set(Phase::Idle);
        self.audio_waiting.set(false);
        let Some(widgets) = self.widgets.borrow().as_ref().map(|w| {
            (
                w.window.clone(),
                w.icon.clone(),
                w.title.clone(),
                w.bar.clone(),
                w.value.clone(),
            )
        }) else {
            return;
        };
        let (window, icon, title_lbl, bar, val_lbl) = widgets;
        icon.set_icon_name(Some(icon_name));
        title_lbl.set_text(title);
        let fallback = format!("{percent}%");
        let display_text = text_state.unwrap_or(&fallback);
        val_lbl.set_text(display_text);
        val_lbl.set_visible(!display_text.is_empty());
        bar.set_visible(percent >= 0);
        if percent >= 0 {
            bar.set_fraction((percent as f64 / 100.0).min(1.0));
        }
        window.set_visible(true);

        if let Some(id) = self.hide_timer.borrow_mut().take() {
            id.remove();
        }
        if let Some(id) = self.next.borrow_mut().take() {
            id.remove();
        }
        if self.pending.borrow().is_empty() {
            let weak = Rc::downgrade(self);
            let id = glib::timeout_add_local_once(Duration::from_millis(1450), move || {
                if let Some(state) = weak.upgrade() {
                    state.hide_timer.borrow_mut().take();
                    if let Some(widgets) = state.widgets.borrow_mut().take() {
                        widgets.window.destroy();
                    }
                }
            });
            self.hide_timer.replace(Some(id));
        } else {
            let weak = Rc::downgrade(self);
            let id = glib::idle_add_local_once(move || {
                if let Some(state) = weak.upgrade() {
                    state.next.borrow_mut().take();
                    state.next_command();
                }
            });
            self.next.replace(Some(id));
        }
    }

    fn audio_updated(self: &Rc<Self>, status: SoundStatus) {
        let phase = self.phase.get();
        if !matches!(phase, Phase::Reading | Phase::Setting) || !self.audio_waiting.get() {
            return;
        }
        let Some(command) = self.command.get() else {
            return;
        };
        let mic = command.is_mic();
        let device = self
            .sound
            .borrow()
            .as_ref()
            .and_then(|snd| snd.default_device(mic));
        let Some(device) = device.filter(|_| status == SoundStatus::Ready) else {
            let icon = sound::icon(mic, true, 0);
            let title = if phase == Phase::Setting && status == SoundStatus::Failed {
                "Не удалось изменить звук"
            } else if mic {
                "Микрофон недоступен"
            } else {
                "Звук недоступен"
            };
            self.show(icon, title, -1, Some(""));
            return;
        };
        if phase == Phase::Reading && !matches!(command, Command::Volume | Command::Mic) {
            self.phase.set(Phase::Setting);
            self.audio_waiting.set(true);
            let ok = if let Some(snd) = self.sound.borrow().as_ref() {
                if matches!(command, Command::Mute | Command::MicMute) {
                    snd.set_default_mute(mic, !device.muted)
                } else {
                    let target = next_volume(device.percent, command == Command::Louder);
                    snd.set_default_volume(mic, target)
                }
            } else {
                false
            };
            if !ok {
                self.show("dialog-error-symbolic", "Не удалось изменить звук", -1, Some(""));
            }
            return;
        }
        let icon = sound::icon(mic, device.muted, device.percent);
        if mic {
            let label = if device.muted {
                "Выключен"
            } else {
                "Включён"
            };
            self.show(icon, "Микрофон", -1, Some(label));
        } else {
            let title = if device.muted {
                "Звук выключен"
            } else {
                "Громкость"
            };
            self.show(icon, title, device.percent, None);
        }
    }

    fn next_command(self: &Rc<Self>) {
        let Some(command) = self.pending.borrow_mut().pop_front() else {
            return;
        };
        if let Some(id) = self.watchdog.borrow_mut().take() {
            id.remove();
        }
        let my_gen = self.command_gen.get().wrapping_add(1);
        self.command_gen.set(my_gen);
        self.command.set(Some(command));
        if matches!(command, Command::CapsOn | Command::CapsOff) {
            self.audio_waiting.set(false);
            let label = if command == Command::CapsOn {
                "Включён"
            } else {
                "Выключен"
            };
            self.show("input-keyboard-symbolic", "Caps Lock", -1, Some(label));
        } else if command.is_brightness() {
            self.audio_waiting.set(false);
            let Some(window) = self.widgets.borrow().as_ref().map(|w| w.window.clone()) else {
                self.phase.set(Phase::Idle);
                self.pending.borrow_mut().clear();
                return;
            };
            self.phase.set(Phase::Backlight);
            let weak_wd = Rc::downgrade(self);
            let watchdog = glib::timeout_add_seconds_local_once(6, move || {
                if let Some(state) = weak_wd.upgrade()
                    && state.command_gen.get() == my_gen
                {
                    state.watchdog.borrow_mut().take();
                    state.show(
                        "display-brightness-symbolic",
                        "Подсветка не отвечает",
                        -1,
                        Some(""),
                    );
                }
            });
            self.watchdog.replace(Some(watchdog));
            let argv: &[&str] = if command == Command::Brightness {
                &["brightnessctl", "-c", "backlight", "-m"]
            } else if command == Command::Lighter {
                &["brightnessctl", "-c", "backlight", "-m", "set", "+5%"]
            } else {
                &["brightnessctl", "-c", "backlight", "-m", "-n", "1", "set", "5%-"]
            };
            let weak = Rc::downgrade(self);
            plume::query(&window, argv, move |output| {
                let Some(state) = weak.upgrade() else { return };
                if state.command_gen.get() != my_gen {
                    return;
                }
                if let Some(id) = state.watchdog.borrow_mut().take() {
                    id.remove();
                }
                match output.as_deref().and_then(plume::brightness_percent) {
                    Some(percent) => {
                        state.show("display-brightness-symbolic", "Яркость экрана", percent, None);
                    }
                    None => {
                        state.show(
                            "display-brightness-symbolic",
                            "Подсветка недоступна",
                            -1,
                            Some(""),
                        );
                    }
                }
            });
        } else {
            self.phase.set(Phase::Reading);
            let weak = Rc::downgrade(self);
            let watchdog = glib::timeout_add_seconds_local_once(5, move || {
                if let Some(state) = weak.upgrade()
                    && state.command_gen.get() == my_gen
                {
                    state.watchdog.borrow_mut().take();
                    state.show(
                        "audio-volume-muted-symbolic",
                        "Служба звука не отвечает",
                        -1,
                        Some(""),
                    );
                }
            });
            self.watchdog.replace(Some(watchdog));
            self.audio_waiting.set(true);
            let snd = {
                let existing = self.sound.borrow().clone();
                match existing {
                    Some(snd) => snd,
                    None => {
                        let weak = Rc::downgrade(self);
                        let created = Rc::new(Sound::new(move |status| {
                            if let Some(state) = weak.upgrade() {
                                state.audio_updated(status);
                            }
                        }));
                        self.sound.replace(Some(created.clone()));
                        created
                    }
                }
            };
            snd.connect();
        }
    }
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::new(
        Some("org.plume.Osd"),
        gio::ApplicationFlags::HANDLES_COMMAND_LINE,
    );
    app.set_inactivity_timeout(3000);
    let handler_state = Rc::new(OsdState::default());
    app.connect_command_line(move |app, cmdline| {
        let args = cmdline.arguments();
        let kind = match args.get(1) {
            Some(arg) => match arg.to_str() {
                Some(s) => s,
                None => {
                    plume::cmdline_printerr(
                        cmdline,
                        c"plume-osd volume [up|down|mute] | mic [toggle] | brightness [up|down] | caps on|off\n",
                    );
                    return glib::ExitCode::from(2);
                }
            },
            None => "volume",
        };
        let action = match args.get(2) {
            Some(arg) => match arg.to_str() {
                Some(s) => s,
                None => {
                    plume::cmdline_printerr(
                        cmdline,
                        c"plume-osd volume [up|down|mute] | mic [toggle] | brightness [up|down] | caps on|off\n",
                    );
                    return glib::ExitCode::from(2);
                }
            },
            None => "",
        };
        let command = (args.len() <= 3).then(|| Command::parse(kind, action)).flatten();
        let Some(command) = command else {
            plume::cmdline_printerr(
                cmdline,
                c"plume-osd volume [up|down|mute] | mic [toggle] | brightness [up|down] | caps on|off\n",
            );
            return glib::ExitCode::from(2);
        };
        if let Some(gtk_app) = app.downcast_ref::<gtk::Application>() {
            handler_state.build_window(gtk_app);
        }
        if let Some(id) = handler_state.hide_timer.borrow_mut().take() {
            id.remove();
        }
        {
            let mut queue = handler_state.pending.borrow_mut();
            if queue.len() < 24 {
                queue.push_back(command);
            }
        }
        if handler_state.phase.get() == Phase::Idle && handler_state.next.borrow().is_none() {
            handler_state.next_command();
        }
        glib::ExitCode::SUCCESS
    });
    app.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_supported_osd_commands_and_rejects_unknown() {
        assert_eq!(Command::parse("volume", ""), Some(Command::Volume));
        assert_eq!(Command::parse("volume", "up"), Some(Command::Louder));
        assert_eq!(Command::parse("volume", "down"), Some(Command::Quieter));
        assert_eq!(Command::parse("volume", "mute"), Some(Command::Mute));
        assert_eq!(Command::parse("mic", "toggle"), Some(Command::MicMute));
        assert_eq!(Command::parse("brightness", "up"), Some(Command::Lighter));
        assert_eq!(Command::parse("caps", "on"), Some(Command::CapsOn));
        assert_eq!(Command::parse("caps", "off"), Some(Command::CapsOff));
        assert_eq!(Command::parse("caps", ""), None);
        assert_eq!(Command::parse("volume", "max"), None);
    }

    #[test]
    fn hardware_volume_never_enables_amplification_above_100() {
        assert_eq!(next_volume(50, true), 55);
        assert_eq!(next_volume(98, true), 100);
        assert_eq!(next_volume(120, true), 120);
        assert_eq!(next_volume(3, false), 0);
        assert_eq!(next_volume(120, false), 115);
    }
}
