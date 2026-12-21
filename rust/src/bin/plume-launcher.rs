#![forbid(unsafe_code)]

use gtk::{Orientation, PolicyType, gdk, gio, glib, pango, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

#[derive(Clone, Copy)]
struct SearchOptions {
    descriptions: bool,
    commands: bool,
}

impl SearchOptions {
    const DEFAULT: Self = Self {
        descriptions: true,
        commands: false,
    };

    fn load() -> Self {
        let key = glib::KeyFile::new();
        let path = glib::user_config_dir().join("plume/search.ini");
        if key.load_from_file(path, glib::KeyFileFlags::NONE).is_err() {
            return Self::DEFAULT;
        }
        Self::from_key_file(&key)
    }

    fn from_key_file(key: &glib::KeyFile) -> Self {
        Self {
            descriptions: key
                .boolean("Search", "descriptions")
                .unwrap_or(Self::DEFAULT.descriptions),
            commands: key
                .boolean("Search", "commands")
                .unwrap_or(Self::DEFAULT.commands),
        }
    }
}

// Hidden rows sort last, so the visible results always form a contiguous range.
#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Rank {
    Exact,
    Prefix,
    Substring,
    Words,
    Description,
    Command,
    Hidden,
}

struct SearchText {
    name: glib::GString,
    keywords: glib::GString,
    description: glib::GString,
    command: glib::GString,
}

impl SearchText {
    fn new(name: &str, keywords: &str, description: &str, command: &str) -> Self {
        Self {
            name: glib::casefold(name),
            keywords: glib::casefold(keywords),
            description: glib::casefold(description),
            command: glib::casefold(command),
        }
    }

    fn rank(&self, query: &str, options: SearchOptions) -> Rank {
        if query.is_empty() || self.name == query {
            return Rank::Exact;
        }
        if self.name.starts_with(query) {
            return Rank::Prefix;
        }
        if self.name.contains(query) {
            return Rank::Substring;
        }
        let mut rank = Rank::Words;
        for word in query.split_whitespace() {
            if self.name.contains(word) || self.keywords.contains(word) {
                continue;
            }
            if options.descriptions && self.description.contains(word) {
                rank = rank.max(Rank::Description);
            } else if options.commands && self.command.contains(word) {
                rank = Rank::Command;
            } else {
                return Rank::Hidden;
            }
        }
        rank
    }
}

fn app_icon(app: &gio::AppInfo, size: i32) -> gtk::Image {
    let image = match app.icon() {
        Some(icon) => gtk::Image::from_gicon(&icon),
        None => gtk::Image::from_icon_name("application-x-executable-symbolic"),
    };
    image.set_pixel_size(size);
    image
}

struct AppRow {
    info: gio::AppInfo,
    pin: Option<gtk::Button>,
    text: SearchText,
    order: (Rank, glib::CollationKey),
}

impl AppRow {
    fn update_pin(&self, pins: &[String]) {
        let Some(pin) = &self.pin else { return };
        let pinned = self
            .info
            .id()
            .is_some_and(|id| pins.iter().any(|p| p == id.as_str()));
        let hint = if pinned {
            pin.set_icon_name("starred-symbolic");
            pin.add_css_class("pinned");
            "Открепить от дока"
        } else {
            pin.set_icon_name("non-starred-symbolic");
            pin.remove_css_class("pinned");
            "Закрепить в доке"
        };
        pin.set_tooltip_text(Some(hint));
        pin.update_property(&[gtk::accessible::Property::Label(hint)]);
    }
}

struct Launcher {
    window: glib::WeakRef<gtk::ApplicationWindow>,
    entry: gtk::Entry,
    favorites: gtk::Box,
    favorite_row: gtk::Box,
    message: gtk::Label,
    section: gtk::Label,
    scroll: gtk::ScrolledWindow,
    list: gtk::ListBox,
    rows: RefCell<HashMap<gtk::ListBoxRow, AppRow>>,
    monitor: gio::AppInfoMonitor,
    dirty: Cell<bool>,
    options: Cell<SearchOptions>,
}

impl Launcher {
    fn error(&self, error: glib::Error) {
        self.message.set_text(error.message());
        self.message.set_visible(true);
    }

    fn launch(&self, info: &gio::AppInfo) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let context = WidgetExt::display(&window).app_launch_context();
        match info.launch(&[], Some(&context)) {
            Ok(()) => window.close(),
            Err(error) => self.error(error),
        }
    }

    fn launch_row(&self, row: &gtk::ListBoxRow) {
        if row.is_child_visible()
            && let Some(item) = self.rows.borrow().get(row)
        {
            self.launch(&item.info);
        }
    }

    fn update_pins(self: &Rc<Self>) {
        let pins = plume::read_pins();
        for item in self.rows.borrow().values() {
            item.update_pin(&pins);
        }
        while let Some(child) = self.favorite_row.first_child() {
            self.favorite_row.remove(&child);
        }
        for id in pins {
            let Some(info) = plume::desktop_app(&id) else {
                continue;
            };
            let name = info.display_name();
            let button = gtk::Button::new();
            button.add_css_class("favorite");
            button.set_tooltip_text(Some(&name));
            button.update_property(&[gtk::accessible::Property::Label(&name)]);
            let content = gtk::Box::new(Orientation::Vertical, 4);
            content.append(&app_icon(&info, 32));
            let short = if id.starts_with("plume-") {
                name.strip_suffix(" Plume").unwrap_or(&name)
            } else {
                &name
            };
            let label = gtk::Label::new(Some(short));
            label.set_ellipsize(pango::EllipsizeMode::End);
            label.set_max_width_chars(1);
            content.append(&label);
            button.set_child(Some(&content));
            let launcher = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(launcher) = launcher.upgrade() {
                    launcher.launch(&info);
                }
            });
            self.favorite_row.append(&button);
        }
        self.favorites.set_visible(
            self.entry.text().trim().is_empty() && self.favorite_row.first_child().is_some(),
        );
    }

    fn reload(self: &Rc<Self>) {
        self.list.remove_all();
        self.rows.borrow_mut().clear();
        for info in gio::AppInfo::all()
            .into_iter()
            .filter(|app| app.should_show())
        {
            let name = info.display_name();
            if name.is_empty() {
                continue;
            }
            let description = info.description().unwrap_or_default();
            let text = SearchText::new(
                &name,
                &plume::keywords(&info).join(" "),
                &description,
                &info.commandline().unwrap_or_default().to_string_lossy(),
            );
            let order = (Rank::Exact, glib::CollationKey::from(&text.name));
            let content = gtk::Box::new(Orientation::Horizontal, 12);
            content.append(&app_icon(&info, 24));
            let label = gtk::Label::new(Some(&name));
            label.set_xalign(0.0);
            label.set_ellipsize(pango::EllipsizeMode::End);
            label.set_hexpand(true);
            content.append(&label);
            let pin = info.id().filter(|id| !id.is_empty()).map(|id| {
                let button = gtk::Button::new();
                button.add_css_class("plume-icon");
                button.add_css_class("pin");
                let launcher = Rc::downgrade(self);
                button.connect_clicked(move |_| {
                    if let Err(error) = plume::toggle_pin(&id)
                        && let Some(launcher) = launcher.upgrade()
                    {
                        launcher.error(error);
                    }
                });
                content.append(&button);
                button
            });
            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&content));
            if !description.is_empty() {
                row.set_tooltip_text(Some(&description));
            }
            self.rows.borrow_mut().insert(
                row.clone(),
                AppRow {
                    info,
                    pin,
                    text,
                    order,
                },
            );
            self.list.append(&row);
        }
        self.update_pins();
        self.dirty.set(false);
    }

    fn search(&self) {
        let folded = glib::casefold(self.entry.text());
        let query = folded.trim();
        let options = self.options.get();
        // Reopening with an empty query usually leaves every row unchanged.
        let mut resort = false;
        let mut refilter = false;
        for item in self.rows.borrow_mut().values_mut() {
            let rank = item.text.rank(query, options);
            resort |= rank != item.order.0;
            refilter |= (rank == Rank::Hidden) != (item.order.0 == Rank::Hidden);
            item.order.0 = rank;
        }
        if resort {
            self.list.invalidate_sort();
        }
        if refilter {
            self.list.invalidate_filter();
        }
        let first = self
            .list
            .row_at_index(0)
            .filter(WidgetExt::is_child_visible);
        self.list.select_row(first.as_ref());
        self.scroll.vadjustment().set_value(0.0);
        self.favorites
            .set_visible(query.is_empty() && self.favorite_row.first_child().is_some());
        self.message.set_visible(false);
        self.section.set_text(if query.is_empty() {
            "Все приложения"
        } else {
            "Результаты поиска"
        });
    }

    fn move_selection(&self, direction: i32) {
        let index = self
            .list
            .selected_row()
            .map_or(0, |row| row.index() + direction);
        if index >= 0
            && let Some(row) = self.list.row_at_index(index)
            && row.is_child_visible()
        {
            self.list.select_row(Some(&row));
            if let Some(bounds) = row.compute_bounds(&self.list) {
                let top = bounds.y() as f64;
                self.scroll
                    .vadjustment()
                    .clamp_page(top, top + bounds.height() as f64);
            }
            self.entry.grab_focus_without_selecting();
        }
    }

    fn key(&self, key: gdk::Key) -> glib::Propagation {
        if self
            .window
            .upgrade()
            .and_then(|win| GtkWindowExt::focus(&win))
            .is_some_and(|focus| focus.is::<gtk::Button>())
        {
            return glib::Propagation::Proceed;
        }
        match key {
            gdk::Key::Down => self.move_selection(1),
            gdk::Key::Up => self.move_selection(-1),
            gdk::Key::Return | gdk::Key::KP_Enter => {
                if let Some(row) = self.list.selected_row() {
                    self.launch_row(&row);
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    fn show(self: &Rc<Self>) {
        self.options.set(SearchOptions::load());
        if self.dirty.get() {
            self.reload();
        }
        if self.entry.text().is_empty() {
            self.search();
        } else {
            self.entry.set_text("");
        }
        self.entry.grab_focus();
    }
}

fn activate(app: &gtk::Application, daemon: bool) {
    if let Some(window) = app.windows().first() {
        if window.is_visible() {
            window.close();
        } else {
            window.set_visible(true);
        }
        return;
    }
    let card = gtk::Box::new(Orientation::Vertical, 12);
    card.add_css_class("launcher");
    let window = plume::popup(app, &card, c"plume-launcher", plume::PopupAnchor::Apps);
    window.set_hide_on_close(daemon);
    let entry = gtk::Entry::new();
    entry.add_css_class("plume-search");
    entry.set_placeholder_text(Some("Поиск приложений"));
    entry.set_icon_from_icon_name(
        gtk::EntryIconPosition::Primary,
        Some("system-search-symbolic"),
    );
    card.append(&entry);

    let favorites = gtk::Box::new(Orientation::Vertical, 4);
    favorites.append(&plume::label("Закреплено в доке", "section-label"));
    let pins = gtk::ScrolledWindow::new();
    pins.set_policy(PolicyType::Automatic, PolicyType::Never);
    let favorite_row = gtk::Box::new(Orientation::Horizontal, 4);
    pins.set_child(Some(&favorite_row));
    favorites.append(&pins);
    card.append(&favorites);

    let message = plume::label("", "error");
    message.set_wrap(true);
    card.append(&message);
    let results = gtk::Box::new(Orientation::Vertical, 4);
    let section = plume::label("Все приложения", "section-label");
    results.append(&section);
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    scroll.set_vexpand(true);
    // Two to seven complete rows, including each pin button.
    const ROW_HEIGHT: i32 = 40;
    scroll.set_min_content_height(2 * ROW_HEIGHT);
    scroll.set_max_content_height(7 * ROW_HEIGHT);
    scroll.set_propagate_natural_height(true);
    results.append(&scroll);
    card.append(&results);
    let list = gtk::ListBox::new();
    list.add_css_class("plume-list");
    list.set_selection_mode(gtk::SelectionMode::Single);
    list.set_activate_on_single_click(true);
    let empty = plume::label("Приложений не найдено", "plume-muted");
    empty.set_xalign(0.5);
    list.set_placeholder(Some(&empty));
    scroll.set_child(Some(&list));

    let launcher = Rc::new(Launcher {
        window: window.downgrade(),
        entry,
        favorites,
        favorite_row,
        message,
        section,
        scroll,
        list,
        rows: RefCell::default(),
        monitor: gio::AppInfoMonitor::get(),
        dirty: Cell::new(true),
        options: Cell::new(SearchOptions::DEFAULT),
    });
    launcher.list.set_sort_func(glib::clone!(
        #[weak]
        launcher,
        #[upgrade_or]
        gtk::Ordering::Equal,
        move |a, b| {
            let rows = launcher.rows.borrow();
            rows[a].order.cmp(&rows[b].order).into()
        }
    ));
    launcher.list.set_filter_func(glib::clone!(
        #[weak]
        launcher,
        #[upgrade_or]
        false,
        move |row| launcher.rows.borrow()[row].order.0 != Rank::Hidden
    ));
    launcher.list.connect_row_activated(glib::clone!(
        #[weak]
        launcher,
        move |_, row| launcher.launch_row(row)
    ));
    launcher.entry.connect_changed(glib::clone!(
        #[weak]
        launcher,
        move |_| launcher.search()
    ));
    plume::watch(
        &window,
        "pinned",
        glib::clone!(
            #[weak]
            launcher,
            move || launcher.update_pins()
        ),
    );
    launcher.monitor.connect_changed(glib::clone!(
        #[weak]
        launcher,
        move |_| {
            launcher.dirty.set(true);
            if launcher
                .window
                .upgrade()
                .is_some_and(|window| window.is_visible())
            {
                launcher.reload();
                launcher.search();
            }
        }
    ));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        launcher,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| launcher.key(key)
    ));
    window.add_controller(keys);
    window.connect_show(move |_| launcher.show());
    window.set_visible(true);
}

fn main() -> glib::ExitCode {
    plume::run_popup("org.plume.Launcher", "plume-launcher", activate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> SearchText {
        SearchText::new(
            "Текст Plume",
            "Редактор Straße",
            "Открыть файл",
            "plume-text",
        )
    }

    #[test]
    fn whole_names_precede_prefixes_and_other_matches() {
        let text = example();
        let options = SearchOptions::from_key_file(&glib::KeyFile::new());
        let ranks = ["текст plume", "тек", "екст", "редактор", "файл", "missing"]
            .map(|query| text.rank(query, options));
        assert!(ranks.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(text.rank("", options), Rank::Exact);
        assert_eq!(text.rank("plume-text", options), Rank::Hidden);
    }

    #[test]
    fn words_can_match_different_fields_in_any_order() {
        let options = SearchOptions {
            descriptions: true,
            commands: true,
        };
        let text = example();
        assert_eq!(text.rank("strasse  текст", options), Rank::Words);
        assert_eq!(text.rank("файл\tред", options), Rank::Description);
        assert_eq!(text.rank("plume-text открыть", options), Rank::Command);
        assert_eq!(text.rank("открыть plume-text", options), Rank::Command);
        assert_eq!(text.rank("текст нет", options), Rank::Hidden);
    }

    #[test]
    fn search_options_are_independent() {
        let key = glib::KeyFile::new();
        key.set_boolean("Search", "descriptions", false);
        key.set_boolean("Search", "commands", true);
        let options = SearchOptions::from_key_file(&key);
        assert_eq!(example().rank("файл", options), Rank::Hidden);
        assert_eq!(example().rank("plume-text", options), Rank::Command);
    }
}
