//! Layer-shell window configuration for `plume-panel`.

use gtk::{gdk, glib, glib::translate::*, prelude::*};
use std::ffi::{c_char, c_int, c_uint};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Edge {
    Left = 0,
    Right = 1,
    Top = 2,
    Bottom = 3,
}

impl Edge {
    pub fn from_pref(pos: &str) -> Self {
        match pos {
            "bottom" => Self::Bottom,
            "left" => Self::Left,
            "right" => Self::Right,
            _ => Self::Top,
        }
    }

    pub fn vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

unsafe extern "C" {
    fn gtk_layer_is_supported() -> glib::ffi::gboolean;
    fn gtk_layer_init_for_window(window: *mut gtk::ffi::GtkWindow);
    fn gtk_layer_set_monitor(
        window: *mut gtk::ffi::GtkWindow,
        monitor: *mut gdk::ffi::GdkMonitor,
    );
    fn gtk_layer_auto_exclusive_zone_enable(window: *mut gtk::ffi::GtkWindow);
    fn gtk_layer_set_namespace(window: *mut gtk::ffi::GtkWindow, name: *const c_char);
    fn gtk_layer_set_layer(window: *mut gtk::ffi::GtkWindow, layer: c_uint);
    fn gtk_layer_set_keyboard_mode(window: *mut gtk::ffi::GtkWindow, mode: c_uint);
    fn gtk_layer_set_anchor(
        window: *mut gtk::ffi::GtkWindow,
        edge: Edge,
        anchor: glib::ffi::gboolean,
    );
    fn gtk_layer_set_margin(window: *mut gtk::ffi::GtkWindow, edge: Edge, margin: c_int);
}

pub fn init(window: &gtk::ApplicationWindow, monitor: &gdk::Monitor) {
    const TOP_LAYER: c_uint = 2;
    const NO_KEYBOARD: c_uint = 0;
    let win = window.upcast_ref::<gtk::Window>().as_ptr();
    // SAFETY: called on GTK main thread before the window is realized.
    unsafe {
        if gtk_layer_is_supported() == 0 {
            return;
        }
        gtk_layer_init_for_window(win);
        gtk_layer_set_monitor(win, monitor.to_glib_none().0);
        gtk_layer_set_layer(win, TOP_LAYER);
        gtk_layer_auto_exclusive_zone_enable(win);
        gtk_layer_set_namespace(win, c"plume-panel".as_ptr());
        gtk_layer_set_keyboard_mode(win, NO_KEYBOARD);
    }
}

pub fn apply_geometry(window: &gtk::ApplicationWindow, edge: Edge, margin_x: i32, margin_y: i32) {
    let win = window.upcast_ref::<gtk::Window>().as_ptr();
    let (left, right, top, bottom) = match edge {
        Edge::Bottom => (true, true, false, true),
        Edge::Left => (true, false, true, true),
        Edge::Right => (false, true, true, true),
        Edge::Top => (true, true, true, false),
    };
    let (ml, mr, mt, mb) = match edge {
        Edge::Bottom => (margin_x, margin_x, 0, margin_y),
        Edge::Left => (margin_x, 0, margin_y, margin_y),
        Edge::Right => (0, margin_x, margin_y, margin_y),
        Edge::Top => (margin_x, margin_x, margin_y, 0),
    };
    // SAFETY: window was initialized by `init` on the GTK main thread.
    unsafe {
        if gtk_layer_is_supported() == 0 {
            return;
        }
        gtk_layer_set_anchor(win, Edge::Left, left.into());
        gtk_layer_set_anchor(win, Edge::Right, right.into());
        gtk_layer_set_anchor(win, Edge::Top, top.into());
        gtk_layer_set_anchor(win, Edge::Bottom, bottom.into());
        gtk_layer_set_margin(win, Edge::Left, ml);
        gtk_layer_set_margin(win, Edge::Right, mr);
        gtk_layer_set_margin(win, Edge::Top, mt);
        gtk_layer_set_margin(win, Edge::Bottom, mb);
    }
}
