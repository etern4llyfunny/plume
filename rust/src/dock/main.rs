#![deny(unsafe_code)]

#[allow(unsafe_code)]
mod layer;
mod model;
mod tile;
#[allow(unsafe_code)]
mod toplevel;

use gtk::{Orientation, gio, glib, prelude::*};
use layer::Edge;
use model::{Item, Pin};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
};
use tile::{Tile, desktop_entry};
use toplevel::Tracker;

struct Dock {
    window: gtk::ApplicationWindow,
    bar: gtk::Box,
    scroll: gtk::ScrolledWindow,
    row: gtk::Box,
    separator: gtk::Separator,
    theme: gtk::IconTheme,
    css: gtk::CssProvider,
    edge: Cell<Edge>,
    context: Option<gio::AppLaunchContext>,
    tracker: Tracker,
    _app_monitor: gio::AppInfoMonitor,
    pins: RefCell<Vec<Pin>>,
    tiles: RefCell<Vec<Tile>>,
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
                pins: RefCell::default(),
                tiles: RefCell::default(),
                popover: glib::WeakRef::new(),
            }
        });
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
        dock.window.connect_realize(glib::clone!(
            #[weak]
            dock,
            move |win| {
                if let Some(surface) = win.surface() {
                    let dock_enter = dock.clone();
                    surface.connect_enter_monitor(move |_, _| {
                        dock_enter.configure();
                    });
                }
            }
        ));
        dock.configure();
        dock.reload_pins();
        dock
    }

    fn configure(self: &Rc<Self>) {
        let path = glib::user_config_dir().join("plume/panel.ini");
        let (edge, opacity) = layer::settings(&std::fs::read_to_string(path).unwrap_or_default());
        self.css.load_from_string(&format!(
            ".plume-dock-bar {{ background: alpha(@plume_base, {}.{:02}); }}",
            opacity / 100,
            opacity % 100
        ));
        self.edge.set(edge);
        edge.apply(&self.window, &self.bar, &self.row, &self.scroll);
        self.separator.set_orientation(if edge.vertical() {
            Orientation::Horizontal
        } else {
            Orientation::Vertical
        });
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
                self.row
                    .reorder_child_after(&tile.button, previous.as_ref());
                tile
            } else {
                let tile = Tile::new(self, item);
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
        self.tiles.replace(tiles);
        self.window.set_visible(previous.is_some());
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
            if menu.parent().is_some() {
                menu.unparent();
            }
        }
    }

    fn menu(self: &Rc<Self>, button: &gtk::Button, item: &Item) {
        self.close_menu();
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
        menu.connect_closed(|menu| {
            if menu.parent().is_some() {
                menu.unparent();
            }
        });
        self.popover.set(Some(&menu));
        menu.popup();
    }
}

impl Drop for Dock {
    fn drop(&mut self) {
        self.close_menu();
    }
}

fn main() -> glib::ExitCode {
    let context = layer::renderer();
    let app = gtk::Application::new(
        Some("org.ouvert.plume.dock"),
        gio::ApplicationFlags::empty(),
    );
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
