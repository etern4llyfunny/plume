#![forbid(unsafe_code)]

use gtk::{Align, ContentFit, Orientation, gdk, gio, glib, pango, prelude::*};
use plume::PanelEdge;
use std::{
    cell::{Cell, RefCell},
    ffi::{CStr, CString},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

fn icon_margins(edge: PanelEdge, scale_percent: i32) -> (i32, i32, i32) {
    let percent = scale_percent.clamp(75, 150);
    let top = match edge {
        PanelEdge::Top => 40 * percent / 100,
        PanelEdge::Bottom => 70,
        _ => 0,
    };
    let bottom = match edge {
        PanelEdge::Bottom => 40 * percent / 100,
        PanelEdge::Top => 70,
        _ => 0,
    };
    let left = match edge {
        PanelEdge::Left => 48 * percent / 100,
        PanelEdge::Right => 70,
        _ => 0,
    };
    (12 + top, 12 + bottom, 12 + left)
}

struct Output {
    window: gtk::ApplicationWindow,
    picture: gtk::Picture,
    icons: gtk::FlowBox,
    popover: RefCell<Option<gtk::Popover>>,
}

impl Drop for Output {
    fn drop(&mut self) {
        if let Some(popover) = self.popover.take()
            && popover.parent().is_some()
        {
            popover.unparent();
        }
        self.window.destroy();
    }
}

impl Output {
    fn new(app: &gtk::Application, monitor: &gdk::Monitor) -> Rc<Self> {
        let window = gtk::ApplicationWindow::new(app);
        window.add_css_class("plume-desktop-bg");
        plume::desktop_layer_init(&window, monitor);

        let area = gtk::Overlay::new();
        window.set_child(Some(&area));
        let picture = gtk::Picture::new();
        picture.set_can_shrink(true);
        picture.set_content_fit(ContentFit::Cover);
        area.set_child(Some(&picture));

        let icons = gtk::FlowBox::new();
        icons.set_selection_mode(gtk::SelectionMode::None);
        icons.set_orientation(Orientation::Vertical);
        icons.set_min_children_per_line(1);
        icons.set_max_children_per_line(100);
        icons.set_halign(Align::Start);
        area.add_overlay(&icons);

        let output = Rc::new(Self {
            window,
            picture,
            icons,
            popover: RefCell::new(None),
        });
        let right = gtk::GestureClick::new();
        right.set_button(3);
        right.connect_pressed(glib::clone!(
            #[weak]
            output,
            #[weak]
            area,
            move |_, _, x, y| output.show_menu(&area, x, y)
        ));
        area.add_controller(right);
        output.window.present();
        output
    }

    fn show_menu(&self, anchor: &gtk::Overlay, x: f64, y: f64) {
        let mut slot = self.popover.borrow_mut();
        let popover = slot.get_or_insert_with(|| {
            let pop = gtk::Popover::new();
            pop.add_css_class("plume-dmenu");
            pop.set_parent(anchor);
            pop.set_has_arrow(false);

            let menu = gtk::Box::new(Orientation::Vertical, 3);
            let add = |icon: &CStr,
                       label: &CStr,
                       cmd: &'static CStr,
                       arg: Option<&'static CStr>,
                       hint: Option<&CStr>| {
                let button = plume::action_with_hint(icon, label, hint);
                button.connect_clicked(glib::clone!(
                    #[weak]
                    pop,
                    move |_| {
                        pop.popdown();
                        plume::start(cmd, arg);
                    }
                ));
                menu.append(&button);
            };
            add(c"folder-symbolic", c"Файлы", c"plume-files", None, Some(c"Super+E"));
            add(
                c"utilities-terminal-symbolic",
                c"Терминал Plume",
                c"plume-terminal",
                None,
                Some(c"Super+↵"),
            );
            add(
                c"camera-photo-symbolic",
                c"Снимок экрана",
                c"plume-screenshot-ui",
                None,
                Some(c"Print"),
            );
            menu.append(&gtk::Separator::new(Orientation::Horizontal));
            add(
                c"preferences-desktop-wallpaper-symbolic",
                c"Изменить фон…",
                c"plume-settings",
                Some(c"--page=appearance"),
                None,
            );
            add(
                c"video-display-symbolic",
                c"Дисплеи…",
                c"plume-settings",
                Some(c"--page=displays"),
                None,
            );
            add(
                c"preferences-system-symbolic",
                c"Настройки",
                c"plume-settings",
                None,
                Some(c"Super+I"),
            );
            pop.set_child(Some(&menu));
            pop
        });
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.popup();
    }

    fn add_icon(&self, file: gio::File, name: &str, icon: &gio::Icon, directory: bool) {
        let content = gtk::Box::new(Orientation::Vertical, 5);
        let image = gtk::Image::from_gicon(icon);
        image.set_pixel_size(42);
        let label = gtk::Label::new(Some(name));
        label.set_max_width_chars(12);
        label.set_ellipsize(pango::EllipsizeMode::Middle);
        content.append(&image);
        content.append(&label);

        let button = gtk::Button::new();
        button.add_css_class("desktop-item");
        button.set_tooltip_text(Some(name));
        button.set_child(Some(&content));
        button.connect_clicked(move |_| {
            let uri = file.uri();
            if directory {
                if let Ok(arg) = CString::new(uri.as_str()) {
                    plume::start(c"plume-files", Some(&arg));
                }
            } else {
                gio::AppInfo::launch_default_for_uri_async(
                    &uri,
                    gio::AppLaunchContext::NONE,
                    gio::Cancellable::NONE,
                    |_| {},
                );
            }
        });
        self.icons.append(&button);
    }
}

struct Desktop {
    app: gtk::Application,
    outputs: RefCell<Vec<Rc<Output>>>,
    files: gtk::DirectoryList,
    background: RefCell<Option<gdk::Texture>>,
    path: RefCell<Option<PathBuf>>,
    show_icons: Cell<bool>,
    pending: RefCell<Option<glib::SourceId>>,
}

impl Drop for Desktop {
    fn drop(&mut self) {
        if let Some(id) = self.pending.borrow_mut().take() {
            id.remove();
        }
    }
}

impl Desktop {
    fn paint(&self) {
        let texture = self.background.borrow();
        for output in self.outputs.borrow().iter() {
            output.picture.set_paintable(texture.as_ref());
        }
    }

    fn position_icons(&self) {
        let outputs = self.outputs.borrow();
        let Some(first) = outputs.first() else {
            return;
        };
        let scale = plume::pref(c"panel.ini", c"scale", c"100")
            .parse::<i32>()
            .unwrap_or(100);
        let (top, bottom, left) = icon_margins(plume::panel_edge(), scale);
        first.icons.set_margin_top(top);
        first.icons.set_margin_bottom(bottom);
        first.icons.set_margin_start(left);
    }

    fn refresh_icons(&self) {
        let outputs = self.outputs.borrow();
        let Some(first) = outputs.first() else {
            return;
        };
        first.icons.remove_all();
        if !self.show_icons.get() {
            return;
        }
        first.add_icon(
            gio::File::for_path(glib::home_dir()),
            "Домой",
            &gio::ThemedIcon::new("user-home").upcast::<gio::Icon>(),
            true,
        );
        first.add_icon(
            gio::File::for_uri("trash:///"),
            "Корзина",
            &gio::ThemedIcon::new("user-trash").upcast::<gio::Icon>(),
            true,
        );
        for index in 0..self.files.n_items() {
            let Some(info) = self.files.item(index).and_downcast::<gio::FileInfo>() else {
                continue;
            };
            if info.is_hidden() || info.is_backup() {
                continue;
            }
            let Some(file) = info.attribute_object("standard::file").and_downcast::<gio::File>()
            else {
                continue;
            };
            let Some(icon) = info.icon() else {
                continue;
            };
            first.add_icon(
                file,
                &info.display_name(),
                &icon,
                info.file_type() == gio::FileType::Directory,
            );
        }
    }

    fn schedule_icons(self: &Rc<Self>) {
        if self.pending.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(80), move || {
            if let Some(desktop) = weak.upgrade() {
                desktop.pending.borrow_mut().take();
                desktop.refresh_icons();
            }
        });
        self.pending.replace(Some(id));
    }

    fn update_icons(self: &Rc<Self>) {
        let enabled = plume::pref(c"desktop.ini", c"show_icons", c"false") == "true";
        self.show_icons.set(enabled);
        let folder = enabled
            .then(|| glib::user_special_dir(glib::UserDirectory::Desktop))
            .flatten()
            .filter(|dir| dir != &glib::home_dir())
            .map(gio::File::for_path);
        self.files.set_file(folder.as_ref());
        self.schedule_icons();
    }

    fn load_background(self: &Rc<Self>, path: PathBuf) {
        if self.path.borrow().as_deref() == Some(path.as_path()) {
            return;
        }
        self.path.replace(Some(path.clone()));
        let path_str = path.to_string_lossy().into_owned();
        let weak = Rc::downgrade(self);
        plume::load_texture_async(&path_str, move |result| {
            let Some(desktop) = weak.upgrade() else {
                return;
            };
            if desktop.path.borrow().as_deref() != Some(path.as_path()) {
                return;
            }
            match result {
                Ok(texture) => {
                    desktop.background.replace(Some(texture));
                    desktop.paint();
                }
                Err(error) => {
                    eprintln!("Обои: {error}");
                    desktop.load_background(plume::default_wallpaper(plume::is_light_theme()));
                }
            }
        });
    }

    fn update_wallpaper(self: &Rc<Self>) {
        let pref_path = glib::user_config_dir().join("plume/wallpaper");
        let chosen = std::fs::read_to_string(pref_path)
            .ok()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .map(PathBuf::from)
            .filter(|path| Path::is_file(path));
        let path = chosen.unwrap_or_else(|| plume::default_wallpaper(plume::is_light_theme()));
        self.load_background(path);
    }

    fn monitors_changed(self: &Rc<Self>, monitors: &gio::ListModel) {
        self.outputs.borrow_mut().clear();
        let mut created = Vec::with_capacity(monitors.n_items() as usize);
        for index in 0..monitors.n_items() {
            if let Some(monitor) = monitors.item(index).and_downcast::<gdk::Monitor>() {
                created.push(Output::new(&self.app, &monitor));
            }
        }
        self.outputs.replace(created);
        self.paint();
        self.position_icons();
        self.schedule_icons();
    }
}

fn activate(app: &gtk::Application) {
    if !app.windows().is_empty() {
        return;
    }
    std::mem::forget(app.hold());
    plume::install_style(app);

    let files = gtk::DirectoryList::new(Some("standard::*"), gio::File::NONE);
    let desktop = Rc::new(Desktop {
        app: app.clone(),
        outputs: RefCell::default(),
        files,
        background: RefCell::default(),
        path: RefCell::default(),
        show_icons: Cell::new(false),
        pending: RefCell::new(None),
    });

    desktop.files.connect_items_changed(glib::clone!(
        #[weak]
        desktop,
        move |_, _, _, _| desktop.schedule_icons()
    ));
    if let Some(display) = gdk::Display::default() {
        let monitors = display.monitors();
        monitors.connect_items_changed(glib::clone!(
            #[weak]
            desktop,
            move |model, _, _, _| desktop.monitors_changed(model)
        ));
        desktop.monitors_changed(&monitors);
    }
    plume::watch(
        &desktop.files,
        "wallpaper",
        glib::clone!(
            #[weak]
            desktop,
            move || desktop.update_wallpaper()
        ),
    );
    plume::watch(
        &desktop.files,
        "theme.ini",
        glib::clone!(
            #[weak]
            desktop,
            move || desktop.update_wallpaper()
        ),
    );
    plume::watch(
        &desktop.files,
        "panel.ini",
        glib::clone!(
            #[weak]
            desktop,
            move || desktop.position_icons()
        ),
    );
    plume::watch(
        &desktop.files,
        "desktop.ini",
        glib::clone!(
            #[weak]
            desktop,
            move || desktop.update_icons()
        ),
    );
    desktop.update_wallpaper();
    desktop.update_icons();

    // Keep the Desktop controller alive until application shutdown.
    let keep = desktop.clone();
    app.connect_shutdown(move |_| {
        let _ = &keep;
    });
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::new(Some("org.plume.Desktop"), gio::ApplicationFlags::empty());
    app.connect_activate(activate);
    app.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_margins_follow_panel_edge_and_clamp_scale() {
        assert_eq!(icon_margins(PanelEdge::Top, 100), (52, 82, 12));
        assert_eq!(icon_margins(PanelEdge::Top, 50), (42, 82, 12));
        assert_eq!(icon_margins(PanelEdge::Top, 200), (72, 82, 12));
        assert_eq!(icon_margins(PanelEdge::Bottom, 125), (82, 62, 12));
        assert_eq!(icon_margins(PanelEdge::Left, 100), (12, 12, 60));
        assert_eq!(icon_margins(PanelEdge::Right, 100), (12, 12, 82));
    }
}
