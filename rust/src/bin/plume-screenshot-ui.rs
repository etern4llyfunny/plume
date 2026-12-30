#![forbid(unsafe_code)]

use gtk::{gio, glib, prelude::*};
use std::{cell::Cell, ffi::OsStr, rc::Rc, time::Duration};

// Give the compositor time to unmap the picker before running grim or slurp.
const HIDE_DELAY: Duration = Duration::from_millis(180);

fn launch(mode: &str) {
    let argv = [OsStr::new("plume-screenshot"), OsStr::new(mode)];
    if let Err(error) = gio::Subprocess::newv(&argv, gio::SubprocessFlags::NONE) {
        eprintln!("Не удалось запустить plume-screenshot: {error}");
    }
}

fn build_picker(app: &gtk::Application) {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
    card.add_css_class("shot-card");
    let window = plume::popup(
        app,
        &card,
        c"plume-screenshot-ui",
        plume::PopupAnchor::Center,
    );
    let title = gtk::Label::new(Some("Снимок экрана"));
    title.add_css_class("shot-title");
    title.set_xalign(0.0);
    title.set_margin_bottom(8);
    card.append(&title);

    let pending = Rc::new(Cell::new(None::<glib::SourceId>));
    for (icon, label, hint, mode, delay) in [
        (c"video-display-symbolic", c"Весь экран", None, "full", HIDE_DELAY),
        (
            c"edit-select-all-symbolic",
            c"Выбрать область",
            Some(c"Shift + Print"),
            "area",
            HIDE_DELAY,
        ),
        (
            c"alarm-symbolic",
            c"Весь экран",
            Some(c"через 3 с"),
            "full",
            Duration::from_secs(3),
        ),
        (
            c"alarm-symbolic",
            c"Весь экран",
            Some(c"через 5 с"),
            "full",
            Duration::from_secs(5),
        ),
    ] {
        let button = plume::action_with_hint(icon, label, hint);
        if mode == "area" {
            button.add_css_class("shot-area");
        }
        button.connect_clicked(glib::clone!(
            #[weak]
            window,
            #[strong]
            pending,
            move |_| {
                if !window.is_visible() {
                    return;
                }
                window.set_visible(false);
                let timer = pending.clone();
                let id = glib::timeout_add_local_once(delay, move || {
                    timer.take();
                    launch(mode);
                    window.destroy();
                });
                if let Some(old) = pending.replace(Some(id)) {
                    old.remove();
                }
            }
        ));
        card.append(&button);
    }

    let folder = plume::action(c"folder-open-symbolic", c"Открыть папку снимков");
    card.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    folder.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| {
            launch("open");
            window.close();
        }
    ));
    card.append(&folder);

    // A second Print activates the same application, even while hidden.
    app.connect_activate(glib::clone!(
        #[weak]
        window,
        #[strong]
        pending,
        move |_| {
            if let Some(id) = pending.take() {
                id.remove();
            }
            window.set_visible(true);
        }
    ));
    app.connect_shutdown(move |_| {
        if let Some(id) = pending.take() {
            id.remove();
        }
    });
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::new(
        Some("org.plume.ScreenshotUI"),
        gio::ApplicationFlags::empty(),
    );
    app.connect_startup(build_picker);
    app.run()
}
