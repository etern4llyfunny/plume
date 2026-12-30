#![forbid(unsafe_code)]

use gtk::{Orientation, gio, glib, prelude::*};

fn activate(app: &gtk::Application) {
    if let Some(window) = app.windows().first() {
        window.close();
        return;
    }
    let card = gtk::Box::new(Orientation::Vertical, 12);
    card.add_css_class("audio-card");
    let window = plume::popup(app, &card, c"plume-audio", plume::PopupAnchor::Status);

    let header = gtk::Box::new(Orientation::Horizontal, 8);
    let title = gtk::Label::new(Some("Звук"));
    title.add_css_class("audio-heading");
    title.set_hexpand(true);
    title.set_xalign(0.0);
    let settings = plume::icon_button(c"preferences-system-symbolic", c"Настройки звука");
    settings.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| {
            if plume::start(c"plume-settings", Some(c"--page=sound")) {
                window.close();
            }
        }
    ));
    header.append(&title);
    header.append(&settings);
    card.append(&header);
    card.append(&plume::mixer(plume::MixerView::Popup));
    card.append(&plume::brightness(false));

    plume::watch_popup_style(&window, "audio", "audio-card", 344, 16, |_| {});
    window.set_visible(true);
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::new(Some("org.plume.Audio"), gio::ApplicationFlags::empty());
    app.connect_activate(activate);
    app.run()
}
