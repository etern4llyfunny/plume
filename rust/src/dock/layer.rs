//! Dock layer-shell configuration and autohide edge trigger.

use gtk::{Orientation, PolicyType, PositionType, gdk, gio, glib, prelude::*};
use plume::panel::{PanelConfig, dock_edge_for, parse_panel_ini};
use std::{
    env,
    ffi::{c_char, c_int, c_uint},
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DockConfig {
    pub enabled: bool,
    pub edge: Edge,
    pub autohide: bool,
    pub icon_size: i32,
    pub opacity: u32,
}

unsafe extern "C" {
    fn gtk_layer_is_supported() -> glib::ffi::gboolean;
    fn gtk_layer_init_for_window(window: *mut gtk::ffi::GtkWindow);
    fn gtk_layer_auto_exclusive_zone_enable(window: *mut gtk::ffi::GtkWindow);
    fn gtk_layer_set_exclusive_zone(window: *mut gtk::ffi::GtkWindow, exclusive_zone: c_int);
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

pub fn init_trigger(window: &gtk::ApplicationWindow) {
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
        gtk_layer_set_exclusive_zone(win, -1);
        gtk_layer_set_namespace(win, c"plume-dock-trigger".as_ptr());
        gtk_layer_set_keyboard_mode(win, NO_KEYBOARD);
    }
    // A hidden layer cannot reuse the old surface's frame clock on remap.
    window.connect_hide(WidgetExt::unrealize);
}

pub fn set_exclusive_auto(window: &gtk::ApplicationWindow, auto: bool) {
    let win = window.upcast_ref::<gtk::Window>().as_ptr();
    // SAFETY: initialized on the GTK main thread.
    unsafe {
        if gtk_layer_is_supported() == 0 {
            return;
        }
        if auto {
            gtk_layer_auto_exclusive_zone_enable(win);
        } else {
            gtk_layer_set_exclusive_zone(win, 0);
        }
    }
}

impl Edge {
    pub fn from_name(name: &str) -> Self {
        match name {
            "left" => Self::Left,
            "right" => Self::Right,
            "top" => Self::Top,
            _ => Self::Bottom,
        }
    }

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
                    gtk_layer_set_margin(win, edge, 0);
                }
            }
        }
        bar.set_margin_start(if self == Self::Left { 12 } else { 0 });
        bar.set_margin_end(if self == Self::Right { 12 } else { 0 });
        bar.set_margin_top(if self == Self::Top { 12 } else { 0 });
        bar.set_margin_bottom(if self == Self::Bottom { 12 } else { 0 });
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

    pub fn apply_trigger(self, window: &gtk::ApplicationWindow, strip: &gtk::Box) {
        let win = window.upcast_ref::<gtk::Window>().as_ptr();
        let (l, r, t, b) = match self {
            Self::Left => (true, false, true, true),
            Self::Right => (false, true, true, true),
            Self::Top => (true, true, true, false),
            Self::Bottom => (true, true, false, true),
        };
        // SAFETY: initialized by `init_trigger` before this call.
        unsafe {
            if gtk_layer_is_supported() != 0 {
                gtk_layer_set_anchor(win, Self::Left, l.into());
                gtk_layer_set_anchor(win, Self::Right, r.into());
                gtk_layer_set_anchor(win, Self::Top, t.into());
                gtk_layer_set_anchor(win, Self::Bottom, b.into());
                for edge in [Self::Left, Self::Right, Self::Top, Self::Bottom] {
                    gtk_layer_set_margin(win, edge, 0);
                }
            }
        }
        let display = WidgetExt::display(window);
        let monitor = window
            .surface()
            .and_then(|surface| display.monitor_at_surface(&surface))
            .or_else(|| display.monitors().item(0).and_downcast::<gdk::Monitor>());
        let (width, height) = monitor.map_or((1024, 720), |monitor| {
            let area = monitor.geometry();
            (area.width(), area.height())
        });
        let has_layer_shell = unsafe { gtk_layer_is_supported() != 0 };
        if self.vertical() {
            strip.set_hexpand(false);
            strip.set_vexpand(true);
            strip.set_size_request(6, if has_layer_shell { -1 } else { height.max(128) });
            window.set_default_size(6, if has_layer_shell { 0 } else { height.max(128) });
        } else {
            strip.set_hexpand(true);
            strip.set_vexpand(false);
            strip.set_size_request(if has_layer_shell { -1 } else { width.max(128) }, 6);
            window.set_default_size(if has_layer_shell { 0 } else { width.max(128) }, 6);
        }
    }
}

pub fn config_from_panel(cfg: &PanelConfig) -> DockConfig {
    let edge = Edge::from_name(dock_edge_for(&cfg.position, &cfg.dock_position));
    DockConfig {
        enabled: cfg.dock_enabled,
        edge,
        autohide: cfg.dock_autohide,
        icon_size: cfg.dock_icon_size.clamp(24, 64) as i32,
        opacity: cfg.dock_opacity.clamp(20, 100) as u32,
    }
}

pub fn settings(text: &str) -> DockConfig {
    config_from_panel(&parse_panel_ini(text))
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
    fn edge_is_opposite_panel_or_explicit_and_options_clamp() {
        let d = settings("");
        assert_eq!((d.enabled, d.edge, d.autohide, d.icon_size, d.opacity), (true, Edge::Bottom, false, 32, 100));

        let custom = settings("position=left\ndock_position=top\ndock_enabled=false\ndock_autohide=true\ndock_icon_size=99\ndock_opacity=73");
        assert_eq!((custom.enabled, custom.edge, custom.autohide, custom.icon_size, custom.opacity), (false, Edge::Top, true, 64, 73));

        let opp = settings("position=left\nposition = right\ndock_opacity=73");
        assert_eq!((opp.edge, opp.opacity), (Edge::Left, 73));

        assert_eq!(settings("position=bottom\ndock_opacity=9").opacity, 20);
        assert_eq!(settings("position=left\ndock_opacity=-5").opacity, 100);
        assert_eq!(settings("dock_opacity = 101").opacity, 100);
    }
}
