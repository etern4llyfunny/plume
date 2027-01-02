use super::{
    Dock,
    layer::Edge,
    model::{Item, plume_id},
};
use gtk::{Align, gio, glib, prelude::*};
use std::rc::Rc;

pub fn desktop_entry(id: &str) -> Option<gio::AppInfo> {
    if id.is_empty() {
        return None;
    }
    let mut desktop = plume_id(id).unwrap_or(id).to_owned();
    if !desktop.ends_with(".desktop") {
        desktop.push_str(".desktop");
    }
    plume::desktop_app(&desktop).or_else(|| {
        let lower = desktop.to_ascii_lowercase();
        if lower == desktop {
            None
        } else {
            plume::desktop_app(&lower)
        }
    })
}

fn icon(theme: &gtk::IconTheme, id: &str) -> gtk::Image {
    if let Some(icon) = desktop_entry(id).and_then(|info| info.icon()) {
        let valid = if let Some(file_icon) = icon.downcast_ref::<gio::FileIcon>() {
            let file = file_icon.file();
            !file.is_native() || file.query_exists(gio::Cancellable::NONE)
        } else {
            theme.has_gicon(&icon)
        };
        if valid {
            return gtk::Image::from_gicon(&icon);
        }
    }
    let mapped = match id {
        "org.plume.Calendar" => "x-office-calendar",
        "org.plume.Net" => "network-wireless",
        "org.plume.Audio" => "audio-volume-high",
        "org.plume.Clipboard" => "edit-paste",
        "org.plume.ScreenshotUI" => "applets-screenshooter",
        _ => "",
    };
    let lower = id.to_ascii_lowercase();
    let short = lower.rsplit('.').next().unwrap_or_default();
    let name = [mapped, id, short, &lower]
        .into_iter()
        .find(|s| !s.is_empty() && theme.has_icon(s))
        .unwrap_or("application-x-executable");
    gtk::Image::from_icon_name(name)
}

pub struct Tile {
    pub button: gtk::Button,
    pub item: Item,
    image: gtk::Image,
    dot: gtk::Box,
}

impl Tile {
    pub fn new(dock: &Rc<Dock>, item: Item, icon_size: i32) -> Self {
        let image = icon(&dock.theme, &item.icon);
        image.set_pixel_size(icon_size.clamp(24, 64));
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("plume-dock-dot");
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&image));
        overlay.add_overlay(&dot);
        let button = gtk::Button::new();
        button.add_css_class("plume-dock-item");
        button.set_child(Some(&overlay));
        // Resolve the current window on every click: pins can change targets.
        button.connect_clicked(glib::clone!(
            #[weak]
            dock,
            move |button| {
                if let Some(item) = dock.lookup(button) {
                    dock.click(&item);
                }
            }
        ));
        let right = gtk::GestureClick::new();
        right.set_button(3);
        right.connect_pressed(glib::clone!(
            #[weak]
            dock,
            #[weak]
            button,
            move |_, _, _, _| {
                if let Some(item) = dock.lookup(&button) {
                    dock.menu(&button, &item);
                }
            }
        ));
        button.add_controller(right);
        Self { button, image, dot, item }
    }

    pub fn set_icon_size(&self, size: i32) {
        self.image.set_pixel_size(size.clamp(24, 64));
    }

    pub fn icon_widget(&self) -> &gtk::Image {
        &self.image
    }

    pub fn paint(&self, edge: Edge) {
        let item = &self.item;
        self.button.set_tooltip_text(Some(&item.title));
        self.button
            .update_property(&[gtk::accessible::Property::Label(&item.title)]);
        let (x, y) = match edge {
            Edge::Top => (Align::Center, Align::Start),
            Edge::Bottom => (Align::Center, Align::End),
            Edge::Left => (Align::Start, Align::Center),
            Edge::Right => (Align::End, Align::Center),
        };
        self.dot.set_halign(x);
        self.dot.set_valign(y);
        self.dot.set_visible(item.window.is_some());
        for (widget, class, enabled) in [
            (
                self.dot.upcast_ref::<gtk::Widget>(),
                "side",
                edge.vertical(),
            ),
            (self.button.upcast_ref(), "active", item.active),
            (self.button.upcast_ref(), "minimized", item.minimized),
        ] {
            if enabled {
                widget.add_css_class(class);
            } else {
                widget.remove_css_class(class);
            }
        }
    }
}
