//! Direct bindings to `libgtk4-layer-shell` without C glue files.

use gtk::{
    gdk, glib,
    glib::translate::*,
    prelude::*,
};
use std::ffi::{CStr, c_char, c_int, c_uint};

pub const LAYER_BACKGROUND: c_uint = 0;
pub const LAYER_TOP: c_uint = 2;
pub const LAYER_OVERLAY: c_uint = 3;

pub const KEYBOARD_NONE: c_uint = 0;
pub const KEYBOARD_EXCLUSIVE: c_uint = 1;
pub const KEYBOARD_ON_DEMAND: c_uint = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Edge {
    Left = 0,
    Right = 1,
    Top = 2,
    Bottom = 3,
}

unsafe extern "C" {
    fn gtk_layer_is_supported() -> glib::ffi::gboolean;
    fn gtk_layer_init_for_window(window: *mut gtk::ffi::GtkWindow);
    fn gtk_layer_set_monitor(
        window: *mut gtk::ffi::GtkWindow,
        monitor: *mut gdk::ffi::GdkMonitor,
    );
    fn gtk_layer_set_layer(window: *mut gtk::ffi::GtkWindow, layer: c_uint);
    fn gtk_layer_set_namespace(window: *mut gtk::ffi::GtkWindow, name: *const c_char);
    fn gtk_layer_set_anchor(
        window: *mut gtk::ffi::GtkWindow,
        edge: c_uint,
        anchor: glib::ffi::gboolean,
    );
    fn gtk_layer_set_margin(window: *mut gtk::ffi::GtkWindow, edge: c_uint, margin: c_int);
    fn gtk_layer_set_exclusive_zone(window: *mut gtk::ffi::GtkWindow, exclusive_zone: c_int);
    fn gtk_layer_set_keyboard_mode(window: *mut gtk::ffi::GtkWindow, mode: c_uint);
}

pub fn is_supported() -> bool {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: safe query on the GTK main thread.
    unsafe { gtk_layer_is_supported() != 0 }
}

pub fn init_popup(window: &gtk::Window, namespace: &CStr) {
    assert!(gtk::is_initialized_main_thread());
    let win = window.as_ptr();
    // SAFETY: window is live on GTK's main thread and has not been realized yet.
    unsafe {
        gtk_layer_init_for_window(win);
        gtk_layer_set_namespace(win, namespace.as_ptr());
        gtk_layer_set_layer(win, LAYER_OVERLAY);
        for edge in 0..4u32 {
            gtk_layer_set_anchor(win, edge, 1);
        }
        gtk_layer_set_keyboard_mode(win, KEYBOARD_EXCLUSIVE);
    }
}

pub fn init_desktop(window: &gtk::ApplicationWindow, monitor: &gdk::Monitor) {
    assert!(gtk::is_initialized_main_thread());
    window.set_decorated(false);
    if !is_supported() {
        return;
    }
    let win = window.upcast_ref::<gtk::Window>().as_ptr();
    // SAFETY: window is live on GTK's main thread and monitor is a valid GdkMonitor.
    unsafe {
        gtk_layer_init_for_window(win);
        gtk_layer_set_monitor(win, monitor.to_glib_none().0);
        gtk_layer_set_layer(win, LAYER_BACKGROUND);
        gtk_layer_set_namespace(win, c"plume-desktop".as_ptr());
        for edge in 0..4u32 {
            gtk_layer_set_anchor(win, edge, 1);
        }
        gtk_layer_set_exclusive_zone(win, -1);
        gtk_layer_set_keyboard_mode(win, KEYBOARD_ON_DEMAND);
    }
}

pub fn init_osd(window: &gtk::ApplicationWindow) {
    assert!(gtk::is_initialized_main_thread());
    window.connect_realize(|widget| {
        if let Some(surface) = widget.surface() {
            let empty = gtk::cairo::Region::create();
            surface.set_input_region(Some(&empty));
        }
    });
    window.set_decorated(false);
    if !is_supported() {
        return;
    }
    let win = window.upcast_ref::<gtk::Window>().as_ptr();
    // SAFETY: window is live on GTK's main thread and has not been realized yet.
    unsafe {
        gtk_layer_init_for_window(win);
        gtk_layer_set_namespace(win, c"plume-osd".as_ptr());
        gtk_layer_set_layer(win, LAYER_OVERLAY);
        gtk_layer_set_anchor(win, Edge::Bottom as c_uint, 1);
        gtk_layer_set_margin(win, Edge::Bottom as c_uint, 46);
        gtk_layer_set_keyboard_mode(win, KEYBOARD_NONE);
    }
}
