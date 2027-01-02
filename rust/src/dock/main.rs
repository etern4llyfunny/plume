#![deny(unsafe_code)]

#[allow(unsafe_code)]
mod layer;
mod model;
mod tile;
#[allow(unsafe_code)]
mod toplevel;

use gtk::{Orientation, gdk, gio, glib, prelude::*};
use layer::{DockShape, Edge};
use model::{Item, Pin};
use plume::panel::write_dock_state;
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};
use tile::{Tile, desktop_entry};
use toplevel::Tracker;

type HintKey = (u64, i32, i32, i32, i32, i32, i32);

struct Dock {
    window: gtk::ApplicationWindow,
    trigger: gtk::ApplicationWindow,
    bar: gtk::Box,
    scroll: gtk::ScrolledWindow,
    row: gtk::Box,
    separator: gtk::Separator,
    theme: gtk::IconTheme,
    css: gtk::CssProvider,
    edge: Cell<Edge>,
    shape: Cell<DockShape>,
    margin: Cell<i32>,
    enabled: Cell<bool>,
    autohide: Cell<bool>,
    revealed: Cell<bool>,
    trig_hovered: Cell<bool>,
    dock_hovered: Cell<bool>,
    has_items: Cell<bool>,
    icon_size: Cell<i32>,
    hide_timer: RefCell<Option<glib::SourceId>>,
    context: Option<gio::AppLaunchContext>,
    tracker: Tracker,
    _app_monitor: gio::AppInfoMonitor,
    pins: RefCell<Vec<Pin>>,
    tiles: RefCell<Vec<Tile>>,
    hints: RefCell<HashMap<toplevel::Id, HintKey>>,
    surface_gen: Cell<u64>,
    hints_dirty: Cell<bool>,
    hints_clock: RefCell<Option<(gdk::FrameClock, glib::SignalHandlerId)>>,
    popover: glib::WeakRef<gtk::Popover>,
}

impl Dock {
    fn new(app: &gtk::Application, context: Option<gio::AppLaunchContext>) -> Rc<Self> {
        plume::install_style(app);
        let window = gtk::ApplicationWindow::new(app);
        window.add_css_class("plume-dock-win");
        window.set_decorated(false);
        window.set_resizable(false);
        layer::init(&window);
        let bar = gtk::Box::new(Orientation::Horizontal, 4);
        bar.add_css_class("plume-dock-bar");
        window.set_child(Some(&bar));
        let scroll = gtk::ScrolledWindow::new();
        let row = gtk::Box::new(Orientation::Horizontal, 4);
        scroll.set_child(Some(&row));
        bar.append(&scroll);
        let separator = gtk::Separator::new(Orientation::Vertical);
        separator.set_visible(false);
        row.append(&separator);

        let trigger = gtk::ApplicationWindow::new(app);
        trigger.add_css_class("plume-dock-win");
        trigger.set_decorated(false);
        layer::init_trigger(&trigger);
        let strip = gtk::Box::new(Orientation::Horizontal, 0);
        strip.add_css_class("plume-dock-trigger");
        trigger.set_child(Some(&strip));

        let display = WidgetExt::display(&window);
        let theme = gtk::IconTheme::for_display(&display);
        let css = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_USER + 4,
        );
        let app_monitor = gio::AppInfoMonitor::get();
        let dock = Rc::new_cyclic(|weak: &std::rc::Weak<Self>| {
            let owner = weak.clone();
            let tracker = Tracker::new(move || {
                if let Some(dock) = owner.upgrade() {
                    dock.sync(false);
                }
            });
            Self {
                window,
                trigger,
                bar,
                scroll,
                row,
                separator,
                theme,
                css,
                context,
                tracker,
                _app_monitor: app_monitor.clone(),
                edge: Cell::new(Edge::Bottom),
                shape: Cell::new(DockShape::Auto),
                margin: Cell::new(12),
                enabled: Cell::new(true),
                autohide: Cell::new(false),
                revealed: Cell::new(false),
                trig_hovered: Cell::new(false),
                dock_hovered: Cell::new(false),
                has_items: Cell::new(false),
                icon_size: Cell::new(32),
                hide_timer: RefCell::new(None),
                pins: RefCell::default(),
                tiles: RefCell::default(),
                hints: RefCell::default(),
                surface_gen: Cell::new(0),
                hints_dirty: Cell::new(true),
                hints_clock: RefCell::new(None),
                popover: glib::WeakRef::new(),
            }
        });

        // Hover controllers for autohide trigger strip and dock window.
        let trig_motion = gtk::EventControllerMotion::new();
        trig_motion.connect_enter(glib::clone!(
            #[weak]
            dock,
            move |_, _, _| {
                dock.on_pointer_enter(true);
            }
        ));
        trig_motion.connect_leave(glib::clone!(
            #[weak]
            dock,
            move |_| {
                dock.on_pointer_leave(true);
            }
        ));
        dock.trigger.add_controller(trig_motion);

        let dock_motion = gtk::EventControllerMotion::new();
        dock_motion.connect_enter(glib::clone!(
            #[weak]
            dock,
            move |_, _, _| {
                dock.on_pointer_enter(false);
            }
        ));
        dock_motion.connect_leave(glib::clone!(
            #[weak]
            dock,
            move |_| {
                dock.on_pointer_leave(false);
            }
        ));
        dock.window.add_controller(dock_motion);

        plume::watch(
            &dock.window,
            "pinned",
            glib::clone!(
                #[weak]
                dock,
                move || dock.reload_pins()
            ),
        );
        plume::watch(
            &dock.window,
            "panel.ini",
            glib::clone!(
                #[weak]
                dock,
                move || dock.configure()
            ),
        );
        plume::watch(
            &dock.window,
            "theme.ini",
            glib::clone!(
                #[weak]
                dock,
                move || dock.configure()
            ),
        );
        app_monitor.connect_changed(glib::clone!(
            #[weak]
            dock,
            move |_| dock.reload_pins()
        ));
        let display = WidgetExt::display(&dock.window);
        display.monitors().connect_items_changed(glib::clone!(
            #[weak]
            dock,
            move |_, _, _, _| dock.configure()
        ));
        dock.scroll.hadjustment().connect_value_changed(glib::clone!(
            #[weak]
            dock,
            move |_| {
                dock.hints_dirty.set(true);
            }
        ));
        dock.scroll.vadjustment().connect_value_changed(glib::clone!(
            #[weak]
            dock,
            move |_| {
                dock.hints_dirty.set(true);
            }
        ));
        dock.window.connect_realize(glib::clone!(
            #[weak]
            dock,
            move |win| {
                dock.surface_gen.set(dock.surface_gen.get().wrapping_add(1));
                dock.hints.borrow_mut().clear();
                dock.hints_dirty.set(true);
                dock.detach_hints_clock();
                if let Some(clock) = win.frame_clock() {
                    let weak = Rc::downgrade(&dock);
                    let handler = clock.connect_after_paint(move |_| {
                        if let Some(d) = weak.upgrade()
                            && d.hints_dirty.replace(false)
                        {
                            d.sync_minimize_hints();
                        }
                    });
                    dock.hints_clock.replace(Some((clock, handler)));
                }
                if let Some(surface) = win.surface() {
                    let dock_enter = Rc::downgrade(&dock);
                    surface.connect_enter_monitor(move |_, _| {
                        if let Some(d) = dock_enter.upgrade() {
                            let edge = d.edge.get();
                            edge.apply(
                                &d.window,
                                &d.bar,
                                &d.row,
                                &d.scroll,
                                d.shape.get(),
                                d.margin.get(),
                            );
                            if let Some(strip) = d.trigger.child().and_downcast::<gtk::Box>() {
                                edge.apply_trigger(&d.trigger, &strip);
                            }
                            d.mark_hints_dirty();
                        }
                    });
                }
            }
        ));
        dock.window.connect_unrealize(glib::clone!(
            #[weak]
            dock,
            move |_| {
                dock.detach_hints_clock();
                dock.surface_gen.set(dock.surface_gen.get().wrapping_add(1));
                dock.hints.borrow_mut().clear();
                dock.hints_dirty.set(true);
            }
        ));
        dock.reload_pins();
        dock.configure();
        dock
    }

    fn cancel_hide(&self) {
        if let Some(id) = self.hide_timer.take() {
            id.remove();
        }
    }

    fn is_hovered(&self) -> bool {
        self.trig_hovered.get() || self.dock_hovered.get()
    }

    fn on_pointer_enter(self: &Rc<Self>, is_trigger: bool) {
        if is_trigger {
            self.trig_hovered.set(true);
        } else {
            self.dock_hovered.set(true);
        }
        self.cancel_hide();
        if self.autohide.get() && self.enabled.get() && self.has_items.get() {
            self.revealed.set(true);
            self.update_visibility();
        }
    }

    fn on_pointer_leave(self: &Rc<Self>, is_trigger: bool) {
        if is_trigger {
            self.trig_hovered.set(false);
        } else {
            self.dock_hovered.set(false);
        }
        if self.is_hovered() || !self.autohide.get() || self.popover.upgrade().is_some() {
            return;
        }
        self.schedule_hide();
    }

    fn schedule_hide(self: &Rc<Self>) {
        if !self.autohide.get() || self.is_hovered() || self.popover.upgrade().is_some() {
            return;
        }
        self.cancel_hide();
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(380), move || {
            if let Some(dock) = weak.upgrade() {
                dock.hide_timer.replace(None);
                if dock.autohide.get() && !dock.is_hovered() && dock.popover.upgrade().is_none() {
                    dock.revealed.set(false);
                    dock.update_visibility();
                }
            }
        });
        self.hide_timer.replace(Some(id));
    }

    fn detach_hints_clock(&self) {
        if let Some((clock, handler)) = self.hints_clock.take() {
            clock.disconnect(handler);
        }
    }

    fn mark_hints_dirty(&self) {
        self.hints_dirty.set(true);
        if self.window.is_visible() {
            self.bar.queue_draw();
        }
    }

    fn clear_minimize_hints(&self) {
        let ids: Vec<_> = self.hints.borrow().keys().copied().collect();
        self.hints.borrow_mut().clear();
        if ids.is_empty() {
            return;
        }
        let Some(surface) = self.window.surface() else {
            return;
        };
        let mut sent = false;
        for id in ids {
            sent |= self.tracker.set_rectangle(id, &surface, 0, 0, 0, 0);
        }
        if sent {
            self.tracker.flush();
        }
    }

    fn sync_minimize_hints(&self) {
        let active_ids: HashSet<_> = self
            .tiles
            .borrow()
            .iter()
            .filter_map(|tile| tile.item.window)
            .collect();
        self.hints
            .borrow_mut()
            .retain(|id, _| active_ids.contains(id));
        if !self.window.is_visible() {
            return;
        }
        let Some(surface) = self.window.surface() else {
            return;
        };
        let surf_w = surface.width();
        let surf_h = surface.height();
        if surf_w <= 0 || surf_h <= 0 {
            self.hints_dirty.set(true);
            return;
        }
        let offset = self.window.surface_transform();
        let clip = self
            .scroll
            .compute_bounds(&self.window)
            .map(|b| (b.x(), b.y(), b.width(), b.height()));
        let surf_gen = self.surface_gen.get();
        let mut sent = false;
        let mut hints = self.hints.borrow_mut();
        for tile in self.tiles.borrow().iter() {
            let Some(id) = tile.item.window else {
                continue;
            };
            let Some(bounds) = tile.icon_widget().compute_bounds(&self.window) else {
                self.hints_dirty.set(true);
                continue;
            };
            let Some((x, y, w, h)) = hint_rect(
                (bounds.x(), bounds.y(), bounds.width(), bounds.height()),
                clip,
                offset,
                (surf_w, surf_h),
            ) else {
                self.hints_dirty.set(true);
                continue;
            };
            let entry = (surf_gen, surf_w, surf_h, x, y, w, h);
            if hints.get(&id) != Some(&entry)
                && self.tracker.set_rectangle(id, &surface, x, y, w, h)
            {
                hints.insert(id, entry);
                sent = true;
            }
        }
        drop(hints);
        if sent {
            self.tracker.flush();
        }
    }

    fn update_visibility(&self) {
        let active = self.enabled.get() && self.has_items.get();
        if !active {
            self.cancel_hide();
            self.trig_hovered.set(false);
            self.dock_hovered.set(false);
            self.revealed.set(false);
        }
        let show_dock = active && (!self.autohide.get() || self.revealed.get());
        let show_trigger = active && self.autohide.get() && !show_dock;
        if show_dock {
            self.window.present();
        } else {
            if !self.enabled.get() {
                self.clear_minimize_hints();
            }
            self.window.set_visible(false);
        }
        if show_trigger {
            self.trigger.present();
        } else {
            self.trigger.set_visible(false);
        }
        write_dock_state(show_dock);
    }

    fn configure(self: &Rc<Self>) {
        let path = glib::user_config_dir().join("plume/panel.ini");
        let cfg = layer::settings(&std::fs::read_to_string(path).unwrap_or_default());
        let btn_size = (cfg.icon_size + 16).max(36);
        let dock_bg_token = match plume::theme_style().as_str() {
            "liquid-glass" | "apple-classic" | "one-ui" | "material-you" => "@plume_card",
            _ => "@plume_base",
        };
        let shape_css = match cfg.shape {
            DockShape::Auto => String::new(),
            DockShape::Pill => ".plume-dock-bar { border-radius: 9999px; padding: 5px; }\n\
                 button.plume-dock-item { border-radius: 9999px; }\n"
                .to_owned(),
            DockShape::Rounded => {
                let r = cfg.radius.clamp(0, 48);
                let item_r = ((r as f64) * 0.65).round().clamp(0.0, 20.0) as i32;
                format!(
                    ".plume-dock-bar {{ border-radius: {r}px; }}\n\
                     button.plume-dock-item {{ border-radius: {item_r}px; }}\n"
                )
            }
            DockShape::Sharp => ".plume-dock-bar { border-radius: 0; }\n\
                 button.plume-dock-item { border-radius: 0; }\n"
                .to_owned(),
            DockShape::Flat => {
                let (pad, borders) = match cfg.edge {
                    Edge::Bottom => (
                        "4px 12px",
                        "border-left: none; border-right: none; border-bottom: none;",
                    ),
                    Edge::Top => (
                        "4px 12px",
                        "border-left: none; border-right: none; border-top: none;",
                    ),
                    Edge::Left => (
                        "12px 4px",
                        "border-top: none; border-bottom: none; border-left: none;",
                    ),
                    Edge::Right => (
                        "12px 4px",
                        "border-top: none; border-bottom: none; border-right: none;",
                    ),
                };
                format!(
                    ".plume-dock-bar {{ border-radius: 0; {borders} padding: {pad}; box-shadow: none; }}\n\
                     button.plume-dock-item {{ border-radius: 6px; }}\n"
                )
            }
        };
        self.css.load_from_string(&format!(
            ".plume-dock-bar {{ background: alpha({dock_bg_token}, {}.{:02}); }}\n\
             {shape_css}\
             button.plume-dock-item {{ min-width: {btn_size}px; min-height: {btn_size}px; }}\n\
             .plume-dock-trigger {{ background: rgba(0, 0, 0, 0.01); min-width: 6px; min-height: 6px; }}",
            cfg.opacity / 100,
            cfg.opacity % 100
        ));
        self.enabled.set(cfg.enabled);
        self.autohide.set(cfg.autohide);
        self.icon_size.set(cfg.icon_size);
        if !cfg.autohide {
            self.cancel_hide();
            self.revealed.set(false);
        }
        let edge_changed = self.edge.get() != cfg.edge;
        let remap = self.window.is_visible()
            && (self.shape.get().is_flat() != cfg.shape.is_flat()
                || (cfg.shape.is_flat() && edge_changed));
        self.edge.set(cfg.edge);
        self.shape.set(cfg.shape);
        self.margin.set(cfg.margin);
        if remap {
            self.window.set_visible(false);
        }
        if edge_changed && self.trigger.is_visible() {
            self.trigger.set_visible(false);
        }
        layer::set_exclusive_auto(&self.window, !cfg.autohide);
        cfg.edge.apply(
            &self.window,
            &self.bar,
            &self.row,
            &self.scroll,
            cfg.shape,
            cfg.margin,
        );
        if let Some(strip) = self.trigger.child().and_downcast::<gtk::Box>() {
            cfg.edge.apply_trigger(&self.trigger, &strip);
        }
        self.separator.set_orientation(if cfg.edge.vertical() {
            Orientation::Horizontal
        } else {
            Orientation::Vertical
        });
        for tile in self.tiles.borrow().iter() {
            tile.set_icon_size(cfg.icon_size);
        }
        self.sync(true);
    }

    fn reload_pins(self: &Rc<Self>) {
        let pins = plume::read_pins()
            .into_iter()
            .map(|id| {
                let name = desktop_entry(&id).map(|info| info.display_name().to_string());
                Pin { id, name }
            })
            .collect();
        self.pins.replace(pins);
        self.sync(true);
    }

    fn sync(self: &Rc<Self>, force: bool) {
        let items = model::layout(&self.pins.borrow(), &self.tracker.windows());
        let edge = self.edge.get();
        let icon_size = self.icon_size.get();
        let mut old = self.tiles.take();
        // Title and focus updates are frequent. Leave GTK children, their
        // textures and the open menu alone until the targets actually change.
        if !force
            && old.len() == items.len()
            && old
                .iter()
                .zip(&items)
                .all(|(tile, item)| tile.item.same_button(item) && tile.item.window == item.window)
        {
            for (tile, item) in old.iter_mut().zip(items) {
                if tile.item != item {
                    tile.item = item;
                    tile.paint(edge);
                }
            }
            self.tiles.replace(old);
            self.update_visibility();
            return;
        }
        self.close_menu();
        let pinned = items.iter().take_while(|item| item.pinned).count();
        let split = pinned > 0 && pinned < items.len();
        self.separator.set_visible(split);
        let mut previous: Option<gtk::Widget> = None;
        let mut tiles = Vec::with_capacity(items.len());
        for (index, item) in items.into_iter().enumerate() {
            if split && index == pinned {
                self.row
                    .reorder_child_after(&self.separator, previous.as_ref());
                previous = Some(self.separator.clone().upcast());
            }
            let tile = if let Some(index) = old.iter().position(|tile| tile.item.same_button(&item))
            {
                let mut tile = old.remove(index);
                tile.item = item;
                tile.set_icon_size(icon_size);
                self.row
                    .reorder_child_after(&tile.button, previous.as_ref());
                tile
            } else {
                let tile = Tile::new(self, item, icon_size);
                self.row.insert_child_after(&tile.button, previous.as_ref());
                tile
            };
            tile.paint(edge);
            previous = Some(tile.button.clone().upcast());
            tiles.push(tile);
        }
        for tile in old {
            self.row.remove(&tile.button);
        }
        self.has_items.set(previous.is_some());
        self.tiles.replace(tiles);
        self.update_visibility();
        self.sync_minimize_hints();
        self.mark_hints_dirty();
    }

    fn lookup(&self, button: &gtk::Button) -> Option<Item> {
        self.tiles
            .borrow()
            .iter()
            .find(|tile| &tile.button == button)
            .map(|tile| tile.item.clone())
    }

    fn launch(&self, info: &gio::AppInfo) {
        if let Err(error) = info.launch(&[], self.context.as_ref()) {
            eprintln!("plume-dock: {}: {error}", info.display_name());
        }
    }

    fn click(&self, item: &Item) {
        match item.window {
            None => {
                if let Some(info) = desktop_entry(&item.icon) {
                    self.launch(&info);
                }
            }
            Some(id) if item.minimized => {
                self.tracker.minimize(id, false);
                self.tracker.activate(id);
            }
            Some(id) if item.active => self.tracker.minimize(id, true),
            Some(id) => self.tracker.activate(id),
        }
    }

    fn close_menu(&self) {
        if let Some(menu) = self.popover.upgrade() {
            self.popover.set(None);
            menu.popdown();
            if menu.parent().is_some() {
                menu.unparent();
            }
        }
    }

    fn menu(self: &Rc<Self>, button: &gtk::Button, item: &Item) {
        self.close_menu();
        self.cancel_hide();
        let menu = gtk::Popover::new();
        menu.add_css_class("dock-menu");
        menu.set_position(self.edge.get().menu_position());
        menu.set_has_arrow(false);
        let list = gtk::Box::new(Orientation::Vertical, 4);
        list.add_css_class("plume-dock-ctx");
        let add = |text: &str, action: Box<dyn Fn(&Dock)>| {
            let choice = gtk::Button::with_label(text);
            choice.add_css_class("plume-action");
            if let Some(label) = choice.child().and_downcast::<gtk::Label>() {
                label.set_xalign(0.0);
            }
            let dock = Rc::downgrade(self);
            choice.connect_clicked(glib::clone!(
                #[weak]
                menu,
                move |_| {
                    menu.popdown();
                    if let Some(dock) = dock.upgrade() {
                        action(&dock);
                    }
                }
            ));
            list.append(&choice);
        };
        let info = desktop_entry(&item.icon);
        let desktop_id = if item.pinned {
            Some(item.icon.clone())
        } else {
            info.as_ref()
                .and_then(|app| app.id())
                .map(|id| id.to_string())
        };
        if let Some(info) = info {
            add("Новое окно", Box::new(move |dock| dock.launch(&info)));
        }
        if let Some(id) = desktop_id {
            let pins = self.pins.borrow();
            let pinned = pins.iter().find(|p| p.id.eq_ignore_ascii_case(&id));
            let label = if pinned.is_some() {
                "Открепить от дока"
            } else {
                "Закрепить в доке"
            };
            let id = pinned.map_or(id, |p| p.id.clone());
            add(
                label,
                Box::new(move |_| {
                    if let Err(error) = plume::toggle_pin(&id) {
                        eprintln!("plume-dock: {error}");
                    }
                }),
            );
        }
        if let Some(id) = item.window {
            let minimized = item.minimized;
            let label = if minimized {
                "Восстановить"
            } else {
                "Свернуть"
            };
            add(
                label,
                Box::new(move |dock| {
                    dock.tracker.minimize(id, !minimized);
                    if minimized {
                        dock.tracker.activate(id);
                    }
                }),
            );
            add("Закрыть окно", Box::new(move |dock| dock.tracker.close(id)));
        }
        menu.set_child(Some(&list));
        menu.set_parent(button);
        let dock_closed = Rc::downgrade(self);
        menu.connect_closed(move |menu| {
            if menu.parent().is_some() {
                menu.unparent();
            }
            if let Some(dock) = dock_closed.upgrade() {
                dock.popover.set(None);
                if dock.autohide.get() && !dock.is_hovered() {
                    dock.schedule_hide();
                }
            }
        });
        self.popover.set(Some(&menu));
        menu.popup();
    }
}

impl Drop for Dock {
    fn drop(&mut self) {
        self.detach_hints_clock();
        self.cancel_hide();
        self.close_menu();
        write_dock_state(false);
    }
}

fn hint_rect(
    item: (f32, f32, f32, f32),
    clip: Option<(f32, f32, f32, f32)>,
    offset: (f64, f64),
    surf: (i32, i32),
) -> Option<(i32, i32, i32, i32)> {
    let (surf_w, surf_h) = surf;
    if surf_w <= 0 || surf_h <= 0 || item.2 <= 0.0 || item.3 <= 0.0 {
        return None;
    }
    let mut x0 = item.0 as f64;
    let mut y0 = item.1 as f64;
    let mut x1 = x0 + item.2 as f64;
    let mut y1 = y0 + item.3 as f64;
    if let Some((cx, cy, cw, ch)) = clip
        && cw > 0.0
        && ch > 0.0
    {
        let c0x = cx as f64;
        let c0y = cy as f64;
        let c1x = c0x + cw as f64;
        let c1y = c0y + ch as f64;
        let ix0 = x0.max(c0x);
        let iy0 = y0.max(c0y);
        let ix1 = x1.min(c1x);
        let iy1 = y1.min(c1y);
        if ix1 > ix0 && iy1 > iy0 {
            x0 = ix0;
            y0 = iy0;
            x1 = ix1;
            y1 = iy1;
        } else {
            // Scrolled off-screen: aim at the closest point inside the visible dock viewport.
            let half_w = (16.0_f64.min(cw as f64)) * 0.5;
            let half_h = (16.0_f64.min(ch as f64)) * 0.5;
            let cx_pt = ((x0 + x1) * 0.5).clamp(c0x + half_w, c1x - half_w);
            let cy_pt = ((y0 + y1) * 0.5).clamp(c0y + half_h, c1y - half_h);
            x0 = cx_pt - half_w;
            y0 = cy_pt - half_h;
            x1 = cx_pt + half_w;
            y1 = cy_pt + half_h;
        }
    }
    let x = (x0 + offset.0).round().clamp(0.0, (surf_w - 1) as f64) as i32;
    let y = (y0 + offset.1).round().clamp(0.0, (surf_h - 1) as f64) as i32;
    let x_end = (x1 + offset.0).round().clamp((x + 1) as f64, surf_w as f64) as i32;
    let y_end = (y1 + offset.1).round().clamp((y + 1) as f64, surf_h as f64) as i32;
    Some((x, y, x_end - x, y_end - y))
}

fn main() -> glib::ExitCode {
    let context = layer::renderer();
    let app = gtk::Application::new(
        Some("org.ouvert.plume.dock"),
        gio::ApplicationFlags::empty(),
    );
    let _hold = app.hold();
    let dock = Rc::new(OnceCell::new());
    app.connect_activate(glib::clone!(
        #[weak]
        dock,
        move |app| {
            dock.get_or_init(|| Dock::new(app, context.clone()));
        }
    ));
    app.run()
}

#[cfg(test)]
mod tests {
    use super::hint_rect;

    #[test]
    fn hint_rect_tracks_icon_and_clamps_to_scroll_viewport() {
        assert_eq!(
            hint_rect((100.0, 12.0, 40.0, 40.0), Some((10.0, 0.0, 300.0, 64.0)), (2.0, 3.0), (320, 70)),
            Some((102, 15, 40, 40))
        );
        // Partially scrolled past the left edge.
        assert_eq!(
            hint_rect((0.0, 12.0, 40.0, 40.0), Some((20.0, 0.0, 200.0, 64.0)), (0.0, 0.0), (240, 64)),
            Some((20, 12, 20, 40))
        );
        // Completely scrolled past the right edge.
        assert_eq!(
            hint_rect((280.0, 12.0, 40.0, 40.0), Some((20.0, 0.0, 200.0, 64.0)), (0.0, 0.0), (240, 64)),
            Some((204, 24, 16, 16))
        );
        assert_eq!(hint_rect((10.0, 10.0, 0.0, 40.0), None, (0.0, 0.0), (240, 64)), None);
        assert_eq!(hint_rect((10.0, 10.0, 40.0, 40.0), None, (0.0, 0.0), (0, 64)), None);
    }
}
