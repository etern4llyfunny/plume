#![forbid(unsafe_code)]

use gtk::{Orientation, PolicyType, gio, glib, prelude::*};

fn activate(app: &gtk::Application) {
    if let Some(window) = app.windows().first() {
        window.close();
        return;
    }
    let card = gtk::Box::new(Orientation::Vertical, 12);
    card.add_css_class("net-card");
    let window = plume::popup(app, &card, c"plume-net", plume::PopupAnchor::Status);

    let header = gtk::Box::new(Orientation::Horizontal, 8);
    let title = gtk::Label::new(Some("Сеть и Bluetooth"));
    title.add_css_class("net-heading");
    title.set_xalign(0.0);
    title.set_hexpand(true);
    header.append(&title);
    card.append(&header);

    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    scroll.set_propagate_natural_height(true);
    scroll.set_max_content_height(492);
    let devices = gtk::Box::new(Orientation::Vertical, 12);
    devices.append(&plume::network(true, true));
    devices.append(&plume::bluetooth(true));
    scroll.set_child(Some(&devices));
    card.append(&scroll);

    let footer = gtk::Box::new(Orientation::Horizontal, 8);
    for (label, page) in [
        ("Wi-Fi", c"--page=wifi"),
        ("Сеть", c"--page=network"),
        ("Bluetooth", c"--page=bluetooth"),
    ] {
        let button = gtk::Button::with_label(label);
        button.set_hexpand(true);
        button.connect_clicked(glib::clone!(
            #[weak]
            window,
            move |_| {
                if plume::start(c"plume-settings", Some(page)) {
                    window.close();
                }
            }
        ));
        footer.append(&button);
    }
    card.append(&footer);

    let scroll_ref = scroll.clone();
    plume::watch_popup_style(&window, "net", "net-card", 350, 16, move |scale| {
        scroll_ref.set_max_content_height(492 * scale as i32 / 100);
    });
    window.set_visible(true);
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::new(Some("org.plume.Net"), gio::ApplicationFlags::empty());
    app.connect_activate(activate);
    app.run()
}
