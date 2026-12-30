//! Layer-shell popup windows (pure Rust replacement for `plume-popup.c` and `popup.c`).

use crate::{PanelEdge, PopupAnchor, layer_shell, panel_edge};
use gtk::{gdk, glib, prelude::*};
use std::ffi::CStr;

fn has_open_popover(widget: &gtk::Widget) -> bool {
    if !widget.is_mapped() {
        return false;
    }
    if widget.is::<gtk::Popover>() {
        return true;
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if has_open_popover(&current) {
            return true;
        }
        child = current.next_sibling();
    }
    false
}

pub fn init(window: &gtk::ApplicationWindow, card: &gtk::Box, name: &'static CStr) {
    window.set_decorated(false);
    window.add_css_class("plume-overlay");
    card.add_css_class("plume-surface");

    if layer_shell::is_supported() {
        layer_shell::init_popup(window.upcast_ref::<gtk::Window>(), name);
        window.connect_is_active_notify(|win| {
            if !win.is_active() && win.is_mapped() {
                let win = win.clone();
                glib::idle_add_local_once(move || {
                    if win.is_mapped()
                        && !win.is_active()
                        && !has_open_popover(win.upcast_ref::<gtk::Widget>())
                    {
                        win.close();
                    }
                });
            }
        });
        window.connect_hide(WidgetExt::unrealize);
    }

    let overlay = gtk::Overlay::new();
    let backdrop = gtk::Box::new(gtk::Orientation::Vertical, 0);
    window.set_child(Some(&overlay));
    overlay.set_child(Some(&backdrop));

    let frame = gtk::ScrolledWindow::new();
    frame.set_focusable(false);
    frame.set_propagate_natural_height(true);
    frame.set_propagate_natural_width(true);
    frame.set_child(Some(card));
    overlay.add_overlay(&frame);
    if !layer_shell::is_supported() {
        overlay.set_measure_overlay(&frame, true);
    }

    let click = gtk::GestureClick::new();
    click.set_button(0);
    let win_click = window.downgrade();
    click.connect_released(move |_, _, _, _| {
        if let Some(win) = win_click.upgrade() {
            win.close();
        }
    });
    backdrop.add_controller(click);

    let keys = gtk::EventControllerKey::new();
    let win_key = window.downgrade();
    keys.connect_key_pressed(move |_, keyval, _, _| {
        if keyval != gdk::Key::Escape {
            return glib::Propagation::Proceed;
        }
        if let Some(win) = win_key.upgrade() {
            win.close();
        }
        glib::Propagation::Stop
    });
    window.add_controller(keys);
}

pub fn place(card: &gtk::Box, anchor: PopupAnchor) {
    let edge = panel_edge();
    let side = matches!(edge, PanelEdge::Left | PanelEdge::Right);
    let mut x = gtk::Align::Center;
    let mut y = gtk::Align::Center;
    if !matches!(anchor, PopupAnchor::Center) {
        if side || !matches!(anchor, PopupAnchor::Clock) {
            let right = if side {
                matches!(edge, PanelEdge::Right)
            } else {
                matches!(anchor, PopupAnchor::Status)
            };
            x = if right {
                gtk::Align::End
            } else {
                gtk::Align::Start
            };
        }
        if !side || !matches!(anchor, PopupAnchor::Clock) {
            let bottom = if side {
                matches!(anchor, PopupAnchor::Status)
            } else {
                matches!(edge, PanelEdge::Bottom)
            };
            y = if bottom {
                gtk::Align::End
            } else {
                gtk::Align::Start
            };
        }
    }
    if let Some(frame) = card.ancestor(gtk::ScrolledWindow::static_type()) {
        frame.set_halign(x);
        frame.set_valign(y);
    }
    card.set_margin_top(12);
    card.set_margin_bottom(12);
    card.set_margin_start(12);
    card.set_margin_end(12);
}

pub fn setup(
    window: &gtk::ApplicationWindow,
    card: &gtk::Box,
    name: &'static CStr,
    anchor: PopupAnchor,
) {
    init(window, card, name);
    match anchor {
        PopupAnchor::Center => place(card, anchor),
        PopupAnchor::Clock | PopupAnchor::Status | PopupAnchor::Apps => {
            place(card, anchor);
            let card = card.clone();
            window.connect_show(move |_| place(&card, anchor));
        }
    }
}
