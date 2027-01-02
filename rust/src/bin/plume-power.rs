#![forbid(unsafe_code)]

use gtk::{gdk, gio, glib, prelude::*};
use std::{
    cell::Cell,
    ffi::{CStr, OsStr},
    rc::Rc,
    time::{Duration, Instant},
};

const APP_ID: &str = "org.plume.Power";
const CONFIRM_FOR: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Action {
    Lock,
    Suspend,
    Logout,
    Reboot,
    PowerOff,
}

impl Action {
    fn available(nested: bool) -> &'static [Self] {
        use Action::*;
        if nested {
            &[Lock, Logout]
        } else {
            &[Lock, Suspend, Logout, Reboot, PowerOff]
        }
    }

    fn icon_and_title(self) -> (&'static CStr, &'static CStr) {
        match self {
            Self::Lock => (c"system-lock-screen-symbolic", c"Заблокировать"),
            Self::Suspend => (c"weather-clear-night-symbolic", c"Сон"),
            Self::Logout => (c"system-log-out-symbolic", c"Выйти из Plume"),
            Self::Reboot => (c"system-reboot-symbolic", c"Перезагрузить"),
            Self::PowerOff => (c"system-shutdown-symbolic", c"Выключить"),
        }
    }

    fn prompt(self) -> Option<&'static str> {
        match self {
            Self::Lock | Self::Suspend => None,
            Self::Logout => Some("Выйти из сеанса?"),
            Self::Reboot => Some("Перезагрузить сейчас?"),
            Self::PowerOff => Some("Выключить сейчас?"),
        }
    }

    fn command(self) -> &'static [&'static str] {
        match self {
            Self::Lock => &["plume-lock"],
            Self::Suspend => &["systemctl", "suspend"],
            Self::Logout => &["plume-services", "logout"],
            Self::Reboot => &["systemctl", "reboot"],
            Self::PowerOff => &["systemctl", "poweroff"],
        }
    }

    fn failed(self, error: glib::Error, status_label: Option<&gtk::Label>) {
        let title = self.icon_and_title().1.to_string_lossy();
        let message = format!("Не удалось выполнить действие «{title}»");
        let detail = format!("{message}: {}", error.message());
        eprintln!("plume-power: {detail}");
        if let Some(lbl) = status_label {
            lbl.set_text(&detail);
            lbl.set_visible(true);
        }
        let argv = [OsStr::new("notify-send"), OsStr::new(&message)];
        let _ = gio::Subprocess::newv(&argv, gio::SubprocessFlags::NONE);
    }

    fn run(
        self,
        window: &gtk::ApplicationWindow,
        pending: Rc<ActionPending>,
        status_label: &gtk::Label,
    ) {
        let argv: Vec<_> = self.command().iter().map(OsStr::new).collect();
        let process = match gio::Subprocess::newv(&argv, gio::SubprocessFlags::NONE) {
            Ok(process) => process,
            Err(error) => return self.failed(error, Some(status_label)),
        };
        let Some(gtk_app) = window.application() else {
            return;
        };
        let token = pending.begin();
        let hold = gtk_app.hold();
        let status_weak = status_label.downgrade();
        let win_weak = window.downgrade();
        process.wait_check_async(gio::Cancellable::NONE, move |result| {
            pending.finish(token);
            if let Err(error) = result {
                let lbl = status_weak.upgrade();
                self.failed(error, lbl.as_ref());
                if let Some(win) = win_weak.upgrade()
                    && !win.is_visible()
                    && win.hides_on_close()
                {
                    win.set_visible(true);
                }
            }
            drop(hold);
        });
        window.close();
    }
}

#[derive(Default)]
struct ActionPending {
    active: Cell<u64>,
    next: Cell<u64>,
}

impl ActionPending {
    fn is_busy(&self) -> bool {
        self.active.get() != 0
    }

    fn begin(&self) -> u64 {
        let token = self.next.get().wrapping_add(1).max(1);
        self.next.set(token);
        self.active.set(token);
        token
    }

    fn finish(&self, token: u64) {
        if self.active.get() == token {
            self.active.set(0);
        }
    }
}

struct Armed {
    action: Action,
    deadline: Instant,
    button: gtk::Button,
    label: gtk::Label,
    timer: glib::SourceId,
}

impl Armed {
    fn restore(&self) {
        self.button.remove_css_class("armed");
        self.label
            .set_text(&self.action.icon_and_title().1.to_string_lossy());
    }
}

#[derive(Default)]
struct Confirmation(Cell<Option<Armed>>);

impl Confirmation {
    fn cancel(&self) -> Option<Action> {
        let previous = self.0.take()?;
        previous.restore();
        previous.timer.remove();
        // A busy main loop can dispatch the second click before the timeout.
        (Instant::now() < previous.deadline).then_some(previous.action)
    }

    fn confirmed(self: &Rc<Self>, action: Action, button: &gtk::Button) -> bool {
        let previous = self.cancel();
        let Some(prompt) = action.prompt() else {
            return true;
        };
        if previous == Some(action) {
            return true;
        }
        let label = button
            .child()
            .and_then(|row| row.last_child())
            .and_downcast::<gtk::Label>()
            .expect("plume_action without a hint ends with the title");
        label.set_text(prompt);
        button.add_css_class("armed");
        let state = self.clone();
        let timer = glib::timeout_add_local_once(CONFIRM_FOR, move || {
            if let Some(armed) = state.0.take() {
                armed.restore();
            }
        });
        self.0.set(Some(Armed {
            action,
            deadline: Instant::now() + CONFIRM_FOR,
            button: button.clone(),
            label,
            timer,
        }));
        false
    }
}

fn activate(app: &gtk::Application, pending: &Rc<ActionPending>, daemon: bool) {
    if pending.is_busy() {
        return;
    }
    if let Some(window) = app.windows().first() {
        if window.is_visible() {
            window.close();
        } else {
            window.set_visible(true);
        }
        return;
    }

    let nested = std::env::var("PLUME_NESTED").as_deref() == Ok("1");
    let card = gtk::Box::new(gtk::Orientation::Vertical, 2);
    card.add_css_class("power-menu");
    let window = plume::popup(app, &card, c"plume-power", plume::PopupAnchor::Status);
    window.set_hide_on_close(daemon);
    let title = if nested {
        "Вложенный сеанс"
    } else {
        "Сеанс"
    };
    let heading = plume::label(title, "section-label");
    heading.set_margin_bottom(6);
    card.append(&heading);

    let status_label = plume::label("", "error");
    status_label.set_wrap(true);
    status_label.set_visible(false);
    let confirmation = Rc::new(Confirmation::default());
    for &action in Action::available(nested) {
        let (icon, title) = action.icon_and_title();
        let button = plume::action(icon, title);
        if action == Action::PowerOff {
            button.add_css_class("destructive");
        }
        let status_click = status_label.clone();
        button.connect_clicked(glib::clone!(
            #[weak]
            window,
            #[weak]
            confirmation,
            #[strong]
            pending,
            move |button| {
                if window.is_visible() && !pending.is_busy() && confirmation.confirmed(action, button) {
                    status_click.set_visible(false);
                    action.run(&window, pending.clone(), &status_click);
                }
            }
        ));
        card.append(&button);
    }
    card.append(&status_label);

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let state = confirmation.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape && state.cancel().is_some() {
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
    let status_hide = status_label.clone();
    window.connect_hide(move |_| {
        confirmation.cancel();
        status_hide.set_text("");
        status_hide.set_visible(false);
    });
    plume::watch_popup_style(&window, "power", "power-menu", 224, 12, |_| {});
    window.set_visible(true);
}

fn main() -> glib::ExitCode {
    let pending = Rc::new(ActionPending::default());
    plume::run_popup(APP_ID, "plume-power", move |app, daemon| {
        activate(app, &pending, daemon);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_session_never_offers_system_power_commands() {
        assert_eq!(Action::available(true), [Action::Lock, Action::Logout]);
        for action in Action::available(true) {
            assert_ne!(action.command()[0], "systemctl");
        }
    }

    #[test]
    fn ending_a_session_always_requires_confirmation() {
        for &action in Action::available(false) {
            assert_eq!(
                action.prompt().is_some(),
                matches!(action, Action::Logout | Action::Reboot | Action::PowerOff)
            );
        }
    }
}
