//! The dock occupies the edge opposite Waybar.

use gtk::{Orientation, PolicyType, PositionType, gdk, gio, glib, prelude::*};
use std::{
    env,
    ffi::{c_char, c_uint},
    path::Path,
};

// Values from gtk4-layer-shell.h (GtkLayerShellEdge).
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
    fn gtk_layer_auto_exclusive_zone_enable(window: *mut gtk::ffi::GtkWindow);
    fn gtk_layer_set_namespace(window: *mut gtk::ffi::GtkWindow, name: *const c_char);
    fn gtk_layer_set_layer(window: *mut gtk::ffi::GtkWindow, layer: c_uint);
    fn gtk_layer_set_keyboard_mode(window: *mut gtk::ffi::GtkWindow, mode: c_uint);
    fn gtk_layer_set_anchor(
        window: *mut gtk::ffi::GtkWindow,
        edge: Edge,
        anchor: glib::ffi::gboolean,
    );
    fn gtk_layer_set_margin(window: *mut gtk::ffi::GtkWindow, edge: Edge, margin: i32);
}

pub fn init(window: &gtk::ApplicationWindow) {
    const TOP_LAYER: c_uint = 2;
    const NO_KEYBOARD: c_uint = 0;
    let win = window.upcast_ref::<gtk::Window>().as_ptr();
    // SAFETY: the window is live on the GTK thread and hasn't been mapped yet.
    unsafe {
        if gtk_layer_is_supported() == 0 {
            return;
        }
        gtk_layer_init_for_window(win);
        gtk_layer_set_layer(win, TOP_LAYER);
        gtk_layer_auto_exclusive_zone_enable(win);
        gtk_layer_set_namespace(win, c"plume-dock".as_ptr());
        gtk_layer_set_keyboard_mode(win, NO_KEYBOARD);
    }
    // A hidden layer cannot reuse the old surface's frame clock on remap.
    window.connect_hide(WidgetExt::unrealize);
}

impl Edge {
    pub fn vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub fn menu_position(self) -> PositionType {
        match self {
            Self::Left => PositionType::Right,
            Self::Right => PositionType::Left,
            Self::Top => PositionType::Bottom,
            Self::Bottom => PositionType::Top,
        }
    }

    pub fn apply(
        self,
        window: &gtk::ApplicationWindow,
        bar: &gtk::Box,
        row: &gtk::Box,
        scroll: &gtk::ScrolledWindow,
    ) {
        let win = window.upcast_ref::<gtk::Window>().as_ptr();
        // SAFETY: the window was initialized by init() before this call.
        unsafe {
            if gtk_layer_is_supported() != 0 {
                for edge in [Self::Left, Self::Right, Self::Top, Self::Bottom] {
                    gtk_layer_set_anchor(win, edge, (self == edge).into());
                    gtk_layer_set_margin(win, edge, if self == edge { 12 } else { 0 });
                }
            }
        }
        let vertical = self.vertical();
        let orientation = if vertical {
            Orientation::Vertical
        } else {
            Orientation::Horizontal
        };
        bar.set_orientation(orientation);
        row.set_orientation(orientation);
        let display = WidgetExt::display(window);
        let monitor = window
            .surface()
            .and_then(|surface| display.monitor_at_surface(&surface))
            .or_else(|| display.monitors().item(0).and_downcast::<gdk::Monitor>());
        let (width, height) = monitor.map_or((1024, 720), |monitor| {
            let area = monitor.geometry();
            (area.width(), area.height())
        });
        if vertical {
            scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
            scroll.set_max_content_width(-1);
            scroll.set_max_content_height((height - 80).max(96));
        } else {
            scroll.set_policy(PolicyType::Automatic, PolicyType::Never);
            scroll.set_max_content_width((width - 80).max(96));
            scroll.set_max_content_height(-1);
        }
        scroll.set_propagate_natural_width(!vertical);
        scroll.set_propagate_natural_height(vertical);
    }
}

pub fn settings(text: &str) -> (Edge, u32) {
    let mut edge = Edge::Bottom;
    let mut opacity = 100;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "position" => {
                edge = match value {
                    "left" => Edge::Right,
                    "right" => Edge::Left,
                    "bottom" => Edge::Top,
                    _ => Edge::Bottom,
                }
            }
            "dock_opacity" => {
                opacity = if value.len() <= 9 && value.bytes().all(|b| b.is_ascii_digit()) {
                    value.parse::<u32>().unwrap_or(100).clamp(20, 100)
                } else {
                    100
                }
            }
            _ => {}
        }
    }
    (edge, opacity)
}

// On NVIDIA only the dock needs Cairo. Keep the session's original renderer
// for applications launched by the dock.
pub fn renderer() -> Option<gio::AppLaunchContext> {
    let original = env::var_os("GSK_RENDERER");
    if original.as_ref().is_some_and(|s| s != "gl") || !Path::new("/sys/module/nvidia_drm").is_dir()
    {
        return None;
    }
    // SAFETY: called first in main, before GTK, GIO or any threads are started.
    unsafe { env::set_var("GSK_RENDERER", "cairo") };
    let context = gio::AppLaunchContext::new();
    match original {
        Some(value) => context.setenv("GSK_RENDERER", value),
        None => context.unsetenv("GSK_RENDERER"),
    }
    Some(context)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_is_opposite_panel_and_last_preference_wins() {
        assert_eq!(settings(""), (Edge::Bottom, 100));
        assert_eq!(
            settings("position=left\nposition = right\ndock_opacity=73"),
            (Edge::Left, 73)
        );
        assert_eq!(settings("position=bottom\ndock_opacity=9"), (Edge::Top, 20));
        assert_eq!(
            settings("position=left\ndock_opacity=-5"),
            (Edge::Right, 100)
        );
        assert_eq!(settings("dock_opacity = 101"), (Edge::Bottom, 100));
    }
}
