#![forbid(unsafe_code)]

mod menus;
mod model;
mod ops;
mod views;

use gtk::{Align, Orientation, PolicyType, gdk, gio, glib, pango, prelude::*};
use model::{
    JobKind, SortMode, ViewMode, ViewSettings, display_title_for_file, is_directory, is_home,
    object_word, step_icon_size,
};
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    path::PathBuf,
    rc::{Rc, Weak},
    time::Duration,
};

pub struct FileTab {
    app: Weak<FileApp>,
    pub location: RefCell<gio::File>,
    history: RefCell<Vec<gio::File>>,
    history_index: Cell<usize>,
    search: RefCell<String>,
    pub search_folded: RefCell<Option<String>>,
    pub show_hidden: Cell<bool>,
    pub view_mode: Cell<ViewMode>,
    pub sort_mode: Cell<SortMode>,
    pub descending: Cell<bool>,
    pub folders_first: Cell<bool>,
    has_free_space: Cell<bool>,
    free_space: Cell<u64>,
    pub directory: gtk::DirectoryList,
    pub filter: gtk::CustomFilter,
    pub filtered: gtk::FilterListModel,
    pub sorter: gtk::CustomSorter,
    pub sorted: gtk::SortListModel,
    pub selection: gtk::MultiSelection,
    pub page: gtk::Overlay,
    view_stack: gtk::Stack,
    views: OnceCell<[gtk::Widget; 3]>,
    empty: gtk::Box,
    empty_icon: gtk::Image,
    empty_title: gtk::Label,
    empty_hint: gtk::Label,
    sort_arrows: OnceCell<[Option<gtk::Image>; 4]>,
    date_head: OnceCell<gtk::Button>,
    tab_button: gtk::Button,
    tab_holder: gtk::Box,
    tab_label: gtk::Label,
    pub item_positions: RefCell<HashMap<gtk::Widget, glib::WeakRef<gtk::ListItem>>>,
    pub context_popovers: RefCell<HashMap<gtk::Widget, gtk::PopoverMenu>>,
    dir_monitor: RefCell<Option<gio::FileMonitor>>,
    reload_timer: RefCell<Option<glib::SourceId>>,
}

impl Drop for FileTab {
    fn drop(&mut self) {
        self.clear_dir_watch();
    }
}

impl FileTab {
    fn clear_dir_watch(&self) {
        if let Some(id) = self.reload_timer.borrow_mut().take() {
            id.remove();
        }
        if let Some(mon) = self.dir_monitor.borrow_mut().take() {
            mon.cancel();
        }
    }

    fn watch_directory(self: &Rc<Self>, file: &gio::File) {
        self.clear_dir_watch();
        // GtkDirectoryList's internal monitor stops updating after an atomic
        // rename replaces a tracked file (observed on GTK 4.24.2 / GLib 2.90.2).
        if file.is_native()
            && let Ok(monitor) =
                file.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
        {
            self.directory.set_monitored(false);
            let weak = Rc::downgrade(self);
            let watch_dir = file.clone();
            monitor.connect_changed(move |_, _, _, event| {
                if matches!(
                    event,
                    gio::FileMonitorEvent::Changed | gio::FileMonitorEvent::AttributeChanged
                ) {
                    return;
                }
                let Some(tab) = weak.upgrade() else {
                    return;
                };
                if let Some(old) = tab.reload_timer.borrow_mut().take() {
                    old.remove();
                }
                let weak_inner = Rc::downgrade(&tab);
                let reload_dir = watch_dir.clone();
                let id = glib::timeout_add_local_once(Duration::from_millis(150), move || {
                    let Some(tab) = weak_inner.upgrade() else {
                        return;
                    };
                    tab.reload_timer.borrow_mut().take();
                    if !tab.location.borrow().equal(&reload_dir) {
                        return;
                    }
                    tab.directory.set_file(None::<&gio::File>);
                    tab.directory.set_file(Some(&reload_dir));
                });
                tab.reload_timer.replace(Some(id));
            });
            self.dir_monitor.replace(Some(monitor));
        } else {
            self.directory.set_monitored(true);
        }
    }
    pub fn selected_files(&self) -> Vec<gio::File> {
        let selection = self.selection.selection();
        let loc = self.location.borrow();
        let mut out = Vec::with_capacity(selection.size() as usize);
        if let Some((it, first)) = gtk::BitsetIter::init_first(&selection) {
            if let Some(info) = self.sorted.item(first).and_downcast::<gio::FileInfo>() {
                out.push(loc.child(info.name()));
            }
            for pos in it {
                if let Some(info) = self.sorted.item(pos).and_downcast::<gio::FileInfo>() {
                    out.push(loc.child(info.name()));
                }
            }
        }
        out
    }

    fn active_view(&self) -> Option<gtk::Widget> {
        self.views
            .get()
            .map(|views| views[self.view_mode.get() as usize].clone())
    }

    fn focus_active_view(&self) {
        if let Some(view) = self.active_view() {
            view.grab_focus();
        }
    }

    fn update_empty_state(&self, count: u32, error: Option<&glib::Error>) {
        let visible = !self.directory.is_loading() && count == 0;
        self.empty.set_visible(visible);
        if !visible {
            return;
        }
        let location = self.location.borrow();
        let (icon, title, hint): (&str, &str, String) = if let Some(err) = error {
            (
                "dialog-warning-symbolic",
                "Не удалось открыть папку",
                err.message().to_owned(),
            )
        } else if self.search_folded.borrow().is_some() {
            (
                "system-search-symbolic",
                "Ничего не найдено",
                "Измените запрос или очистите поле поиска".to_owned(),
            )
        } else if !self.show_hidden.get() && self.directory.n_items() > 0 {
            (
                "folder-symbolic",
                "Здесь только скрытые файлы",
                "Нажмите Ctrl+H, чтобы их показать".to_owned(),
            )
        } else if location.has_uri_scheme("trash") {
            (
                "user-trash-symbolic",
                "Корзина пуста",
                "Здесь появятся удалённые файлы".to_owned(),
            )
        } else if location.has_uri_scheme("network") {
            (
                "network-workgroup-symbolic",
                "Нет доступных устройств",
                "Проверьте подключение к сети и нажмите F5".to_owned(),
            )
        } else {
            (
                "folder-symbolic",
                "Папка пуста",
                "Создать папку можно с помощью Ctrl+Shift+N".to_owned(),
            )
        };
        self.empty_icon.set_icon_name(Some(icon));
        self.empty_title.set_text(title);
        self.empty_hint.set_text(&hint);
    }

    fn matches_filter(&self, info: &gio::FileInfo) -> bool {
        if !self.show_hidden.get() && info.is_hidden() {
            return false;
        }
        let needle = self.search_folded.borrow();
        let Some(needle) = needle.as_ref() else {
            return true;
        };
        let name = info.display_name().to_lowercase();
        name.contains(needle.as_str())
    }

    fn compare_items(&self, left: &gio::FileInfo, right: &gio::FileInfo) -> gtk::Ordering {
        let left_dir = is_directory(left);
        let right_dir = is_directory(right);
        if self.folders_first.get() && left_dir != right_dir {
            return if left_dir {
                gtk::Ordering::Smaller
            } else {
                gtk::Ordering::Larger
            };
        }
        let mut ord = match self.sort_mode.get() {
            SortMode::Size => left.size().cmp(&right.size()),
            SortMode::Type => left.content_type().cmp(&right.content_type()),
            SortMode::Modified => left
                .attribute_uint64("time::modified")
                .cmp(&right.attribute_uint64("time::modified")),
            SortMode::Name => std::cmp::Ordering::Equal,
        };
        if ord == std::cmp::Ordering::Equal {
            let l = left.display_name().to_lowercase();
            let r = right.display_name().to_lowercase();
            ord = l.cmp(&r).then_with(|| left.display_name().cmp(&right.display_name()));
        }
        if self.descending.get() {
            ord = ord.reverse();
        }
        match ord {
            std::cmp::Ordering::Less => gtk::Ordering::Smaller,
            std::cmp::Ordering::Greater => gtk::Ordering::Larger,
            std::cmp::Ordering::Equal => gtk::Ordering::Equal,
        }
    }
}

pub struct FileApp {
    pub application: gtk::Application,
    pub window: RefCell<Option<gtk::ApplicationWindow>>,
    header: RefCell<Option<gtk::HeaderBar>>,
    toolbar: RefCell<Option<gtk::Box>>,
    tabs_box: RefCell<Option<gtk::Box>>,
    pages: RefCell<Option<gtk::Stack>>,
    breadcrumbs: RefCell<Option<gtk::Box>>,
    path_entry: RefCell<Option<gtk::Entry>>,
    path_stack: RefCell<Option<gtk::Stack>>,
    search_entry: RefCell<Option<gtk::SearchEntry>>,
    search_button: RefCell<Option<gtk::Button>>,
    search_signal: RefCell<Option<glib::SignalHandlerId>>,
    pub status: RefCell<Option<gtk::Label>>,
    pub transfers: RefCell<Option<gtk::Box>>,
    pub running_transfers: RefCell<Vec<gtk::Box>>,
    back_button: RefCell<Option<gtk::Button>>,
    forward_button: RefCell<Option<gtk::Button>>,
    up_button: RefCell<Option<gtk::Button>>,
    list_button: RefCell<Option<gtk::Button>>,
    grid_button: RefCell<Option<gtk::Button>>,
    sidebar: RefCell<Option<gtk::Box>>,
    sidebar_files: RefCell<HashMap<gtk::Widget, gio::File>>,
    content: RefCell<Option<gtk::Box>>,
    sidebar_scroll: RefCell<Option<gtk::ScrolledWindow>>,
    places: RefCell<Option<gtk::MenuButton>>,
    refresh_button: RefCell<Option<gtk::Button>>,
    narrow: Cell<bool>,
    pub tabs: RefCell<Vec<Rc<FileTab>>>,
    pub active: RefCell<Option<Rc<FileTab>>>,
    pub clipboard_files: RefCell<Vec<gio::File>>,
    pub clipboard_provider: RefCell<Option<gdk::ContentProvider>>,
    pub pending_paste: RefCell<Option<gio::Cancellable>>,
    pub clipboard_cut: Cell<bool>,
    volumes: RefCell<Option<gio::VolumeMonitor>>,
    volume_handlers: RefCell<Vec<glib::SignalHandlerId>>,
    pub thumb_cache: RefCell<HashMap<String, gdk::Texture>>,
    pub thumb_tokens: RefCell<HashMap<gtk::Image, u64>>,
    thumb_seq: Cell<u64>,
    actions_ready: Cell<bool>,
    pub default_view_mode: Cell<ViewMode>,
    pub default_sort_mode: Cell<SortMode>,
    pub default_descending: Cell<bool>,
    pub default_folders_first: Cell<bool>,
    pub icon_size: Cell<i32>,
}

fn icon_button(icon: &str, tip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("pf-icon-button");
    button.set_tooltip_text(Some(tip));
    button
}

fn clear_box(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

fn bookmarks_path() -> PathBuf {
    glib::user_config_dir().join("plume").join("files-bookmarks")
}

impl FileApp {
    fn new(application: &gtk::Application) -> Rc<Self> {
        Rc::new(Self {
            application: application.clone(),
            window: RefCell::new(None),
            header: RefCell::new(None),
            toolbar: RefCell::new(None),
            tabs_box: RefCell::new(None),
            pages: RefCell::new(None),
            breadcrumbs: RefCell::new(None),
            path_entry: RefCell::new(None),
            path_stack: RefCell::new(None),
            search_entry: RefCell::new(None),
            search_button: RefCell::new(None),
            search_signal: RefCell::new(None),
            status: RefCell::new(None),
            transfers: RefCell::new(None),
            running_transfers: RefCell::new(Vec::new()),
            back_button: RefCell::new(None),
            forward_button: RefCell::new(None),
            up_button: RefCell::new(None),
            list_button: RefCell::new(None),
            grid_button: RefCell::new(None),
            sidebar: RefCell::new(None),
            sidebar_files: RefCell::new(HashMap::new()),
            content: RefCell::new(None),
            sidebar_scroll: RefCell::new(None),
            places: RefCell::new(None),
            refresh_button: RefCell::new(None),
            narrow: Cell::new(false),
            tabs: RefCell::new(Vec::new()),
            active: RefCell::new(None),
            clipboard_files: RefCell::new(Vec::new()),
            clipboard_provider: RefCell::new(None),
            pending_paste: RefCell::new(None),
            clipboard_cut: Cell::new(false),
            volumes: RefCell::new(None),
            volume_handlers: RefCell::new(Vec::new()),
            thumb_cache: RefCell::new(HashMap::new()),
            thumb_tokens: RefCell::new(HashMap::new()),
            thumb_seq: Cell::new(0),
            actions_ready: Cell::new(false),
            default_view_mode: Cell::new(ViewMode::List),
            default_sort_mode: Cell::new(SortMode::Name),
            default_descending: Cell::new(false),
            default_folders_first: Cell::new(true),
            icon_size: Cell::new(64),
        })
    }

    pub fn next_thumb_token(&self) -> u64 {
        let next = self.thumb_seq.get().wrapping_add(1);
        self.thumb_seq.set(next);
        next
    }

    pub fn show_message(&self, message: &str) {
        if let Some(window) = self.window.borrow().as_ref() {
            gtk::AlertDialog::builder()
                .message(message)
                .build()
                .show(Some(window));
        }
    }

    fn load_view_settings(&self) {
        let settings = ViewSettings::load();
        self.default_view_mode.set(settings.view_mode);
        self.default_sort_mode.set(settings.sort_mode);
        self.default_descending.set(settings.descending);
        self.default_folders_first.set(settings.folders_first);
        self.icon_size.set(settings.icon_size);
    }

    pub fn save_view_settings(&self) {
        let settings = ViewSettings {
            view_mode: self.default_view_mode.get(),
            sort_mode: self.default_sort_mode.get(),
            descending: self.default_descending.get(),
            folders_first: self.default_folders_first.get(),
            icon_size: self.icon_size.get(),
        };
        if let Err(err) = settings.save() {
            self.show_message(&err);
        }
    }

    fn queue_window_redraw(&self) {
        if let Some(w) = self.header.borrow().as_ref() {
            w.queue_draw();
        }
        if let Some(w) = self.toolbar.borrow().as_ref() {
            w.queue_draw();
        }
        if let Some(w) = self.path_stack.borrow().as_ref() {
            w.queue_draw();
        }
        if let Some(w) = self.breadcrumbs.borrow().as_ref() {
            w.queue_draw();
        }
        if let Some(w) = self.pages.borrow().as_ref() {
            w.queue_draw();
        }
        if let Some(active) = self.active.borrow().as_ref() {
            active.page.queue_draw();
        }
        if let Some(w) = self.window.borrow().as_ref() {
            w.queue_draw();
        }
    }

    pub fn update_status(&self) {
        let Some(tab) = self.active.borrow().clone() else {
            return;
        };
        let error = tab.directory.error();
        let count = tab.filtered.n_items();
        tab.update_empty_state(count, error.as_ref());
        let Some(status) = self.status.borrow().clone() else {
            return;
        };
        if error.is_some() {
            status.set_text("Нажмите F5, чтобы повторить попытку");
            return;
        }
        let selected = tab.selection.selection().size();
        let text = if tab.directory.is_loading() {
            "Загрузка…".to_owned()
        } else if selected > 0 {
            format!("Выбрано {selected} из {count}")
        } else if tab.has_free_space.get() {
            format!(
                "{count} {} · {} свободно",
                object_word(count),
                glib::format_size(tab.free_space.get())
            )
        } else {
            format!("{count} {}", object_word(count))
        };
        status.set_text(&text);
    }

    pub fn request_free_space(self: &Rc<Self>, tab: &Rc<FileTab>) {
        tab.has_free_space.set(false);
        let location = tab.location.borrow().clone();
        let app_weak = Rc::downgrade(self);
        location.clone().query_filesystem_info_async(
            "filesystem::free",
            glib::Priority::DEFAULT,
            gio::Cancellable::NONE,
            move |result| {
                let Some(app) = app_weak.upgrade() else {
                    return;
                };
                if app.window.borrow().is_none() {
                    return;
                }
                let info = result.ok();
                let tabs = app.tabs.borrow().clone();
                for item in tabs {
                    if !item.location.borrow().equal(&location) {
                        continue;
                    }
                    if let Some(info) = info.as_ref()
                        && info.has_attribute("filesystem::free")
                    {
                        item.has_free_space.set(true);
                        item.free_space
                            .set(info.attribute_uint64("filesystem::free"));
                    } else {
                        item.has_free_space.set(false);
                    }
                }
                app.update_status();
            },
        );
    }

    fn update_sidebar_active(&self) {
        let Some(sidebar) = self.sidebar.borrow().clone() else {
            return;
        };
        let current = self
            .active
            .borrow()
            .as_ref()
            .map(|t| t.location.borrow().clone());
        let files = self.sidebar_files.borrow();
        let mut child = sidebar.first_child();
        while let Some(widget) = child {
            let target = if widget.is::<gtk::Box>() {
                widget.first_child()
            } else {
                Some(widget.clone())
            };
            if let Some(btn) = target
                && btn.is::<gtk::Button>()
            {
                let active = files
                    .get(&btn)
                    .is_some_and(|file| current.as_ref().is_some_and(|cur| cur.equal(file)));
                if active {
                    btn.add_css_class("pf-active");
                } else {
                    btn.remove_css_class("pf-active");
                }
            }
            child = widget.next_sibling();
        }
    }

    fn show_search(&self, searching: bool) {
        let narrow = self.narrow.get();
        if let Some(entry) = self.search_entry.borrow().as_ref() {
            entry.set_visible(!narrow || searching);
            entry.set_hexpand(narrow);
        }
        if let Some(stack) = self.path_stack.borrow().as_ref() {
            stack.set_visible(!narrow || !searching);
        }
        if let Some(button) = self.search_button.borrow().as_ref() {
            button.set_icon_name(if searching {
                "window-close-symbolic"
            } else {
                "system-search-symbolic"
            });
            button.set_tooltip_text(Some(if searching {
                "Закрыть поиск"
            } else {
                "Поиск (Ctrl+F)"
            }));
        }
    }

    pub fn update_view_actions(&self) {
        let Some(tab) = self.active.borrow().clone() else {
            return;
        };
        if let Some(arrows) = tab.sort_arrows.get() {
            let active_idx = tab.sort_mode.get() as usize;
            let icon = if tab.descending.get() {
                "pan-down-symbolic"
            } else {
                "pan-up-symbolic"
            };
            for (i, arrow) in arrows.iter().enumerate() {
                if let Some(arrow) = arrow {
                    arrow.set_visible(i == active_idx);
                    arrow.set_icon_name(Some(icon));
                }
            }
        }
        if let Some(list_btn) = self.list_button.borrow().as_ref() {
            list_btn.remove_css_class("pf-active");
            if tab.view_mode.get() == ViewMode::List {
                list_btn.add_css_class("pf-active");
            }
        }
        if let Some(grid_btn) = self.grid_button.borrow().as_ref() {
            grid_btn.remove_css_class("pf-active");
            if tab.view_mode.get() == ViewMode::Icons {
                grid_btn.add_css_class("pf-active");
            }
        }
        let states: [(&str, glib::Variant); 4] = [
            ("view", tab.view_mode.get().as_str().to_variant()),
            ("sort", tab.sort_mode.get().as_str().to_variant()),
            ("descending", tab.descending.get().to_variant()),
            ("folders-first", tab.folders_first.get().to_variant()),
        ];
        for (name, val) in states {
            if let Some(action) = self
                .application
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                action.set_state(&val);
            }
        }
    }

    fn update_location(self: &Rc<Self>) {
        let Some(tab) = self.active.borrow().clone() else {
            return;
        };
        let location = tab.location.borrow().clone();
        if let Some(window) = self.window.borrow().as_ref() {
            window.set_title(Some(&display_title_for_file(&location)));
        }
        if let Some(back) = self.back_button.borrow().as_ref() {
            back.set_sensitive(tab.history_index.get() > 0);
        }
        if let Some(fwd) = self.forward_button.borrow().as_ref() {
            fwd.set_sensitive(tab.history_index.get() + 1 < tab.history.borrow().len());
        }
        if let Some(up) = self.up_button.borrow().as_ref() {
            up.set_sensitive(location.parent().is_some());
        }
        if let Some(crumbs) = self.breadcrumbs.borrow().clone() {
            clear_box(&crumbs);
            let mut parts = Vec::new();
            let mut cur = Some(location.clone());
            while let Some(part) = cur {
                let stop = is_home(&part);
                parts.push(part.clone());
                if stop {
                    break;
                }
                cur = part.parent();
            }
            for (idx, file) in parts.into_iter().rev().enumerate() {
                if idx > 0 {
                    let sep = gtk::Label::new(Some("›"));
                    sep.add_css_class("pf-muted");
                    crumbs.append(&sep);
                }
                let title = display_title_for_file(&file);
                let button = gtk::Button::with_label(&title);
                if let Some(label) = button.child().and_downcast::<gtk::Label>() {
                    label.set_max_width_chars(26);
                    label.set_ellipsize(pango::EllipsizeMode::Middle);
                }
                button.set_tooltip_text(Some(&title));
                button.add_css_class("pf-crumb");
                let app_weak = Rc::downgrade(self);
                button.connect_clicked(move |_| {
                    if let Some(app) = app_weak.upgrade()
                        && let Some(active) = app.active.borrow().clone()
                    {
                        app.navigate(&active, &file, true);
                    }
                });
                crumbs.append(&button);
            }
        }
        if let Some(path_entry) = self.path_entry.borrow().as_ref() {
            path_entry.set_text(&location.parse_name());
        }
        if let Some(search_entry) = self.search_entry.borrow().clone() {
            let handler = self.search_signal.borrow();
            if let Some(id) = handler.as_ref() {
                search_entry.block_signal(id);
            }
            search_entry.set_text(&tab.search.borrow());
            if let Some(id) = handler.as_ref() {
                search_entry.unblock_signal(id);
            }
        }
        if let Some(stack) = self.path_stack.borrow().as_ref() {
            stack.set_visible_child_name("crumbs");
        }
        self.show_search(tab.search_folded.borrow().is_some());
        self.update_sidebar_active();
        self.update_view_actions();
        self.update_status();
        self.queue_window_redraw();
    }

    fn navigate(self: &Rc<Self>, tab: &Rc<FileTab>, file: &gio::File, add_history: bool) {
        if tab.location.borrow().equal(file) {
            return;
        }
        if add_history {
            let mut history = tab.history.borrow_mut();
            let keep = tab.history_index.get() + 1;
            history.truncate(keep);
            history.push(file.clone());
            tab.history_index.set(history.len() - 1);
        }
        if tab.search_folded.borrow().is_some() {
            tab.search.borrow_mut().clear();
            tab.search_folded.replace(None);
            tab.filter.changed(gtk::FilterChange::Different);
        }
        tab.location.replace(file.clone());
        tab.watch_directory(file);
        tab.directory.set_file(Some(file));
        self.request_free_space(tab);
        tab.tab_label.set_text(&display_title_for_file(file));
        if self
            .active
            .borrow()
            .as_ref()
            .is_some_and(|active| Rc::ptr_eq(active, tab))
        {
            self.update_location();
        } else {
            self.queue_window_redraw();
        }
    }

    fn open_file(self: &Rc<Self>, tab: &Rc<FileTab>, file: &gio::File, in_new_tab: bool) {
        if file.is_native() {
            let ftype =
                file.query_file_type(gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE);
            self.open_file_typed(tab, file, ftype, in_new_tab);
            return;
        }
        let app_weak = Rc::downgrade(self);
        let tab_weak = Rc::downgrade(tab);
        let file_clone = file.clone();
        file.query_info_async(
            "standard::type",
            gio::FileQueryInfoFlags::NONE,
            glib::Priority::DEFAULT,
            gio::Cancellable::NONE,
            move |res| {
                let (Some(app), Some(tab)) = (app_weak.upgrade(), tab_weak.upgrade()) else {
                    return;
                };
                let ftype = res
                    .map(|info| info.file_type())
                    .unwrap_or(gio::FileType::Unknown);
                app.open_file_typed(&tab, &file_clone, ftype, in_new_tab);
            },
        );
    }

    fn open_file_typed(
        self: &Rc<Self>,
        tab: &Rc<FileTab>,
        file: &gio::File,
        ftype: gio::FileType,
        in_new_tab: bool,
    ) {
        if matches!(ftype, gio::FileType::Directory | gio::FileType::Mountable) {
            if in_new_tab {
                self.create_tab(file);
            } else {
                self.navigate(tab, file, true);
            }
            return;
        }
        let uri = file.uri();
        if let Err(error) = gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE) {
            self.show_message(error.message());
        }
    }

    fn set_active_tab(self: &Rc<Self>, tab: &Rc<FileTab>) {
        self.active.replace(Some(tab.clone()));
        if let Some(pages) = self.pages.borrow().as_ref() {
            pages.set_visible_child(&tab.page);
        }
        for item in self.tabs.borrow().iter() {
            item.tab_button.remove_css_class("pf-tab-active");
            item.tab_holder.remove_css_class("pf-tab-active");
        }
        tab.tab_button.add_css_class("pf-tab-active");
        tab.tab_holder.add_css_class("pf-tab-active");
        self.update_location();
        tab.focus_active_view();
    }

    fn set_view_mode(&self, mode: ViewMode) {
        let Some(tab) = self.active.borrow().clone() else {
            return;
        };
        tab.view_mode.set(mode);
        self.default_view_mode.set(mode);
        tab.view_stack.set_visible_child_name(mode.as_str());
        tab.page.queue_draw();
        self.update_view_actions();
        self.save_view_settings();
    }

    fn create_tab(self: &Rc<Self>, file: &gio::File) {
        let directory = gtk::DirectoryList::new(
            Some(
                "standard::name,standard::display-name,standard::type,standard::icon,\
                 standard::content-type,standard::size,standard::is-hidden,\
                 time::modified,time::modified-usec,trash::orig-path",
            ),
            None::<&gio::File>,
        );
        let filter = gtk::CustomFilter::new(|_| true);
        let filtered = gtk::FilterListModel::new(Some(directory.clone()), Some(filter.clone()));
        let sorter = gtk::CustomSorter::new(|_, _| gtk::Ordering::Equal);
        let sorted = gtk::SortListModel::new(Some(filtered.clone()), Some(sorter.clone()));
        let selection = gtk::MultiSelection::new(Some(sorted.clone()));

        let view_mode = self.default_view_mode.get();
        let view_stack = gtk::Stack::new();
        view_stack.add_css_class("pf-view-stack");
        view_stack.set_transition_type(gtk::StackTransitionType::None);
        let page = gtk::Overlay::new();
        page.set_child(Some(&view_stack));

        let empty = gtk::Box::new(Orientation::Vertical, 6);
        empty.add_css_class("pf-empty");
        empty.set_can_target(false);
        empty.set_halign(Align::Center);
        empty.set_valign(Align::Center);
        let empty_icon = gtk::Image::new();
        empty_icon.set_pixel_size(52);
        let empty_title = plume::label("", "plume-heading");
        empty_title.set_xalign(0.5);
        let empty_hint = plume::label("", "pf-muted");
        empty_hint.set_xalign(0.5);
        empty_hint.set_wrap(true);
        empty_hint.set_wrap_mode(pango::WrapMode::WordChar);
        empty_hint.set_max_width_chars(48);
        empty_hint.set_justify(gtk::Justification::Center);
        empty.append(&empty_icon);
        empty.append(&empty_title);
        empty.append(&empty_hint);
        page.add_overlay(&empty);

        let tab_button = gtk::Button::new();
        tab_button.add_css_class("pf-tab");
        let tab_box = gtk::Box::new(Orientation::Horizontal, 8);
        tab_box.append(&gtk::Image::from_icon_name("folder-symbolic"));
        let tab_label = gtk::Label::new(Some(&display_title_for_file(file)));
        tab_label.set_ellipsize(pango::EllipsizeMode::End);
        tab_label.set_size_request(72, -1);
        tab_box.append(&tab_label);
        tab_button.set_child(Some(&tab_box));
        let tab_holder = gtk::Box::new(Orientation::Horizontal, 0);
        tab_holder.add_css_class("pf-tab-holder");
        let close = icon_button("window-close-symbolic", "Закрыть вкладку");
        close.add_css_class("pf-tab-close");
        tab_holder.append(&tab_button);
        tab_holder.append(&close);

        let tab = Rc::new(FileTab {
            app: Rc::downgrade(self),
            location: RefCell::new(file.clone()),
            history: RefCell::new(vec![file.clone()]),
            history_index: Cell::new(0),
            search: RefCell::new(String::new()),
            search_folded: RefCell::new(None),
            show_hidden: Cell::new(false),
            view_mode: Cell::new(view_mode),
            sort_mode: Cell::new(self.default_sort_mode.get()),
            descending: Cell::new(self.default_descending.get()),
            folders_first: Cell::new(self.default_folders_first.get()),
            has_free_space: Cell::new(false),
            free_space: Cell::new(0),
            directory,
            filter,
            filtered,
            sorter,
            sorted,
            selection,
            page,
            view_stack,
            views: OnceCell::new(),
            empty,
            empty_icon,
            empty_title,
            empty_hint,
            sort_arrows: OnceCell::new(),
            date_head: OnceCell::new(),
            tab_button,
            tab_holder,
            tab_label,
            item_positions: RefCell::default(),
            context_popovers: RefCell::default(),
            dir_monitor: RefCell::default(),
            reload_timer: RefCell::default(),
        });

        let tab_weak = Rc::downgrade(&tab);
        tab.filter.set_filter_func(move |item| {
            let Some(tab) = tab_weak.upgrade() else {
                return true;
            };
            item.downcast_ref::<gio::FileInfo>()
                .is_none_or(|info| tab.matches_filter(info))
        });

        let tab_weak = Rc::downgrade(&tab);
        tab.sorter.set_sort_func(move |left, right| {
            let Some(tab) = tab_weak.upgrade() else {
                return gtk::Ordering::Equal;
            };
            let (Some(left), Some(right)) = (
                left.downcast_ref::<gio::FileInfo>(),
                right.downcast_ref::<gio::FileInfo>(),
            ) else {
                return gtk::Ordering::Equal;
            };
            tab.compare_items(left, right)
        });

        let (name_head, name_arrow) = views::make_sort_button("Имя", SortMode::Name, &tab);
        name_head.set_hexpand(true);
        let (size_head, size_arrow) = views::make_sort_button("Размер", SortMode::Size, &tab);
        size_head.set_size_request(104, -1);
        let (date_head, date_arrow) =
            views::make_sort_button("Изменён", SortMode::Modified, &tab);
        date_head.set_size_request(152, -1);
        date_head.set_visible(!self.narrow.get());
        let _ = tab.sort_arrows.set([
            Some(name_arrow),
            Some(size_arrow),
            None,
            Some(date_arrow),
        ]);
        let _ = tab.date_head.set(date_head.clone());

        let list = gtk::ListView::new(
            Some(tab.selection.clone()),
            Some(views::list_factory(&tab, &date_head)),
        );
        list.set_single_click_activate(false);
        list.add_css_class("pf-list");
        list.connect_activate(glib::clone!(
            #[weak]
            tab,
            move |_, pos| on_activate_item(&tab, pos)
        ));
        views::add_context_menu(&list, &tab);
        views::add_drop_target(&list, &tab);

        let list_area = gtk::Box::new(Orientation::Vertical, 0);
        list_area.add_css_class("pf-list-area");
        let head = gtk::Box::new(Orientation::Horizontal, 0);
        head.add_css_class("pf-list-head");
        head.append(&name_head);
        head.append(&size_head);
        head.append(&date_head);
        list_area.append(&head);
        let list_scroll = gtk::ScrolledWindow::new();
        list_scroll.add_css_class("pf-scroll");
        list_scroll.set_vexpand(true);
        list_scroll.set_child(Some(&list));
        list_area.append(&list_scroll);

        let grid = gtk::GridView::new(
            Some(tab.selection.clone()),
            Some(views::grid_factory(&tab, self)),
        );
        grid.set_min_columns(2);
        grid.set_max_columns(12);
        grid.set_single_click_activate(false);
        grid.add_css_class("pf-grid");
        grid.connect_activate(glib::clone!(
            #[weak]
            tab,
            move |_, pos| on_activate_item(&tab, pos)
        ));
        views::add_context_menu(&grid, &tab);
        views::add_drop_target(&grid, &tab);
        let grid_scroll = gtk::ScrolledWindow::new();
        grid_scroll.add_css_class("pf-scroll");
        grid_scroll.set_vexpand(true);
        grid_scroll.set_child(Some(&grid));

        let compact = gtk::GridView::new(
            Some(tab.selection.clone()),
            Some(views::compact_factory(&tab)),
        );
        compact.set_min_columns(1);
        compact.set_max_columns(8);
        compact.add_css_class("pf-compact");
        compact.connect_activate(glib::clone!(
            #[weak]
            tab,
            move |_, pos| on_activate_item(&tab, pos)
        ));
        views::add_context_menu(&compact, &tab);
        views::add_drop_target(&compact, &tab);
        let compact_scroll = gtk::ScrolledWindow::new();
        compact_scroll.add_css_class("pf-scroll");
        compact_scroll.set_vexpand(true);
        compact_scroll.set_child(Some(&compact));

        let _ = tab.views.set([
            grid.upcast(),
            list.upcast(),
            compact.upcast(),
        ]);
        tab.view_stack.add_named(&list_area, Some("list"));
        tab.view_stack.add_named(&grid_scroll, Some("icons"));
        tab.view_stack.add_named(&compact_scroll, Some("compact"));
        tab.view_stack.set_visible_child_name(view_mode.as_str());

        if let Some(pages) = self.pages.borrow().as_ref() {
            pages.add_child(&tab.page);
        }
        if let Some(tabs_box) = self.tabs_box.borrow().as_ref() {
            tabs_box.append(&tab.tab_holder);
        }

        tab.tab_button.connect_clicked(glib::clone!(
            #[weak(rename_to = app)]
            self,
            #[weak]
            tab,
            move |_| app.set_active_tab(&tab)
        ));
        close.connect_clicked(glib::clone!(
            #[weak(rename_to = app)]
            self,
            #[weak]
            tab,
            move |_| app.close_tab(&tab)
        ));

        tab.filtered.connect_items_changed(glib::clone!(
            #[weak]
            tab,
            move |_, _, _, _| {
                if let Some(app) = tab.app.upgrade()
                    && app
                        .active
                        .borrow()
                        .as_ref()
                        .is_some_and(|active| Rc::ptr_eq(active, &tab))
                {
                    app.update_status();
                    tab.page.queue_draw();
                }
            }
        ));
        tab.selection.connect_selection_changed(glib::clone!(
            #[weak]
            tab,
            move |_, _, _| {
                if let Some(app) = tab.app.upgrade()
                    && app
                        .active
                        .borrow()
                        .as_ref()
                        .is_some_and(|active| Rc::ptr_eq(active, &tab))
                {
                    app.update_status();
                }
            }
        ));
        let on_loading = glib::clone!(
            #[weak]
            tab,
            move |_: &gtk::DirectoryList| {
                if let Some(app) = tab.app.upgrade()
                    && app
                        .active
                        .borrow()
                        .as_ref()
                        .is_some_and(|active| Rc::ptr_eq(active, &tab))
                {
                    app.update_status();
                    app.queue_window_redraw();
                }
            }
        );
        tab.directory.connect_loading_notify(on_loading.clone());
        tab.directory.connect_error_notify(on_loading);
        tab.watch_directory(file);
        tab.directory.set_file(Some(file));

        self.tabs.borrow_mut().push(tab.clone());
        self.request_free_space(&tab);
        self.set_active_tab(&tab);
    }

    fn close_tab(self: &Rc<Self>, tab: &Rc<FileTab>) {
        let (index, len) = {
            let tabs = self.tabs.borrow();
            let Some(pos) = tabs.iter().position(|item| Rc::ptr_eq(item, tab)) else {
                return;
            };
            (pos, tabs.len())
        };
        if len == 1 {
            if let Some(window) = self.window.borrow().as_ref() {
                window.close();
            }
            return;
        }
        let is_active = self
            .active
            .borrow()
            .as_ref()
            .is_some_and(|active| Rc::ptr_eq(active, tab));
        if is_active {
            let next = {
                let tabs = self.tabs.borrow();
                tabs[if index > 0 { index - 1 } else { index + 1 }].clone()
            };
            self.set_active_tab(&next);
        }
        if let Some(tabs_box) = self.tabs_box.borrow().as_ref() {
            tabs_box.remove(&tab.tab_holder);
        }
        if let Some(pages) = self.pages.borrow().as_ref() {
            pages.remove(&tab.page);
        }
        tab.clear_dir_watch();
        tab.item_positions.borrow_mut().clear();
        tab.context_popovers.borrow_mut().clear();
        self.tabs.borrow_mut().remove(index);
    }

    fn show_path_entry(&self) {
        let Some(active) = self.active.borrow().clone() else {
            return;
        };
        self.show_search(false);
        let path = active.location.borrow().parse_name();
        if let Some(entry) = self.path_entry.borrow().as_ref() {
            entry.set_text(&path);
            if let Some(stack) = self.path_stack.borrow().as_ref() {
                stack.set_visible_child_name("entry");
            }
            entry.grab_focus();
            entry.select_region(0, -1);
        }
    }

    fn on_path_activate(self: &Rc<Self>, entry: &gtk::Entry) {
        let raw = entry.text();
        let text = raw.trim();
        let Some(active) = self.active.borrow().clone() else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let file = if text == "~" || text.starts_with("~/") {
            let home = gio::File::for_path(glib::home_dir());
            if text.len() > 2 {
                home.resolve_relative_path(&text[2..])
            } else {
                home
            }
        } else if text.starts_with('/')
            || text.contains("://")
            || text == "trash:"
            || text == "network:"
        {
            gio::File::for_parse_name(text)
        } else {
            active.location.borrow().resolve_relative_path(text)
        };
        if file.is_native() {
            if file.query_file_type(gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE)
                == gio::FileType::Regular
            {
                self.open_file(&active, &file, false);
            } else {
                self.navigate(&active, &file, true);
            }
        } else {
            let app_weak = Rc::downgrade(self);
            let tab_weak = Rc::downgrade(&active);
            let origin = active.location.borrow().clone();
            let file_clone = file.clone();
            file.query_info_async(
                "standard::type",
                gio::FileQueryInfoFlags::NONE,
                glib::Priority::DEFAULT,
                gio::Cancellable::NONE,
                move |res| {
                    let (Some(app), Some(tab)) = (app_weak.upgrade(), tab_weak.upgrade()) else {
                        return;
                    };
                    if !tab.location.borrow().equal(&origin) {
                        return;
                    }
                    if res.is_ok_and(|info| info.file_type() == gio::FileType::Regular) {
                        app.open_file_typed(&tab, &file_clone, gio::FileType::Regular, false);
                    } else {
                        app.navigate(&tab, &file_clone, true);
                    }
                },
            );
        }
        if let Some(stack) = self.path_stack.borrow().as_ref() {
            stack.set_visible_child_name("crumbs");
        }
    }

    fn on_search_changed(&self, entry: &gtk::SearchEntry) {
        let Some(tab) = self.active.borrow().clone() else {
            return;
        };
        let query = entry.text();
        tab.search.replace(query.to_string());
        tab.search_folded
            .replace((!query.is_empty()).then(|| query.to_lowercase()));
        tab.filter.changed(gtk::FilterChange::Different);
        self.update_status();
    }

    fn stop_search(&self) {
        if let Some(entry) = self.search_entry.borrow().as_ref() {
            entry.set_text("");
        }
        self.show_search(false);
        if let Some(active) = self.active.borrow().as_ref() {
            active.focus_active_view();
        }
    }

    fn toggle_search(&self) {
        let visible = self
            .search_entry
            .borrow()
            .as_ref()
            .is_some_and(|w| w.is_visible());
        if visible {
            self.stop_search();
        } else if let Some(window) = self.window.borrow().as_ref() {
            let _ = WidgetExt::activate_action(window, "app.search", None);
        }
    }

    fn on_back(self: &Rc<Self>) {
        let Some(tab) = self.active.borrow().clone() else {
            return;
        };
        let idx = tab.history_index.get();
        if idx > 0 {
            let target = {
                let history = tab.history.borrow();
                history[idx - 1].clone()
            };
            tab.history_index.set(idx - 1);
            self.navigate(&tab, &target, false);
        }
    }

    fn on_forward(self: &Rc<Self>) {
        let Some(tab) = self.active.borrow().clone() else {
            return;
        };
        let idx = tab.history_index.get();
        let target = {
            let history = tab.history.borrow();
            (idx + 1 < history.len()).then(|| history[idx + 1].clone())
        };
        if let Some(target) = target {
            tab.history_index.set(idx + 1);
            self.navigate(&tab, &target, false);
        }
    }

    fn on_up(self: &Rc<Self>) {
        let Some(tab) = self.active.borrow().clone() else {
            return;
        };
        let parent = tab.location.borrow().parent();
        if let Some(parent) = parent {
            self.navigate(&tab, &parent, true);
        }
    }

    fn on_refresh(self: &Rc<Self>) {
        let Some(tab) = self.active.borrow().clone() else {
            return;
        };
        let location = tab.location.borrow().clone();
        tab.directory.set_file(None::<&gio::File>);
        tab.directory.set_file(Some(&location));
        self.request_free_space(&tab);
    }

    fn on_add_tab(self: &Rc<Self>) {
        let file = self
            .active
            .borrow()
            .as_ref()
            .map_or_else(|| gio::File::for_path(glib::home_dir()), |tab| tab.location.borrow().clone());
        self.create_tab(&file);
    }

    fn add_place(self: &Rc<Self>, sidebar: &gtk::Box, label: &str, icon: &str, file: &gio::File) {
        let button = gtk::Button::new();
        button.add_css_class("pf-place");
        let row = gtk::Box::new(Orientation::Horizontal, 8);
        row.append(&gtk::Image::from_icon_name(icon));
        let text = gtk::Label::new(Some(label));
        text.set_xalign(0.0);
        row.append(&text);
        button.set_child(Some(&row));
        self.sidebar_files
            .borrow_mut()
            .insert(button.clone().upcast(), file.clone());
        let file = file.clone();
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| {
                if app.narrow.get()
                    && let Some(places) = app.places.borrow().as_ref()
                {
                    places.popdown();
                }
                let active = app.active.borrow().clone();
                if let Some(active) = active {
                    app.navigate(&active, &file, true);
                }
            }
        ));
        sidebar.append(&button);
    }

    fn add_user_place(
        self: &Rc<Self>,
        sidebar: &gtk::Box,
        label: &str,
        icon: &str,
        dir: glib::UserDirectory,
    ) {
        if let Some(path) = glib::user_special_dir(dir) {
            self.add_place(sidebar, label, icon, &gio::File::for_path(path));
        }
    }

    fn add_volume(self: &Rc<Self>, sidebar: &gtk::Box, volume: &gio::Volume) {
        let name = volume.name();
        let button = gtk::Button::new();
        button.add_css_class("pf-place");
        let row = gtk::Box::new(Orientation::Horizontal, 8);
        let image = gtk::Image::from_gicon(&volume.symbolic_icon());
        row.append(&image);
        let label = gtk::Label::new(Some(&name));
        label.set_xalign(0.0);
        row.append(&label);
        button.set_child(Some(&row));
        let volume = volume.clone();
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| {
                if app.narrow.get()
                    && let Some(places) = app.places.borrow().as_ref()
                {
                    places.popdown();
                }
                let parent = app.window.borrow().clone();
                let op = gtk::MountOperation::new(parent.as_ref());
                let app_weak = Rc::downgrade(&app);
                let vol = volume.clone();
                volume.mount(
                    gio::MountMountFlags::NONE,
                    Some(&op),
                    gio::Cancellable::NONE,
                    move |result| {
                        let Some(app) = app_weak.upgrade() else {
                            return;
                        };
                        match result {
                            Ok(()) => {
                                if let Some(mount) = vol.get_mount()
                                    && let Some(active) = app.active.borrow().clone()
                                {
                                    app.navigate(&active, &mount.root(), true);
                                }
                                if app.window.borrow().is_some() {
                                    app.build_sidebar();
                                }
                            }
                            Err(err) => {
                                if app.window.borrow().is_some() {
                                    app.show_message(err.message());
                                }
                            }
                        }
                    },
                );
            }
        ));
        sidebar.append(&button);
    }

    fn build_sidebar(self: &Rc<Self>) {
        let Some(sidebar) = self.sidebar.borrow().clone() else {
            return;
        };
        clear_box(&sidebar);
        self.sidebar_files.borrow_mut().clear();

        let places_label = plume::label("Места", "pf-section-label");
        sidebar.append(&places_label);
        self.add_place(
            &sidebar,
            "Домой",
            "user-home-symbolic",
            &gio::File::for_path(glib::home_dir()),
        );
        self.add_user_place(
            &sidebar,
            "Рабочий стол",
            "user-desktop-symbolic",
            glib::UserDirectory::Desktop,
        );
        self.add_user_place(
            &sidebar,
            "Документы",
            "folder-documents-symbolic",
            glib::UserDirectory::Documents,
        );
        self.add_user_place(
            &sidebar,
            "Загрузки",
            "folder-download-symbolic",
            glib::UserDirectory::Downloads,
        );
        self.add_user_place(
            &sidebar,
            "Изображения",
            "folder-pictures-symbolic",
            glib::UserDirectory::Pictures,
        );
        self.add_place(
            &sidebar,
            "Корзина",
            "user-trash-symbolic",
            &gio::File::for_uri("trash:///"),
        );

        if let Ok(content) = std::fs::read_to_string(bookmarks_path()) {
            let mut added_header = false;
            for line in content.lines() {
                if line.is_empty() {
                    continue;
                }
                let file = gio::File::for_uri(line);
                if !added_header {
                    sidebar.append(&plume::label("Закладки", "pf-section-label"));
                    added_header = true;
                }
                let title = file
                    .basename()
                    .map_or_else(|| line.to_owned(), |b| b.to_string_lossy().into_owned());
                self.add_place(&sidebar, &title, "folder-symbolic", &file);
            }
        }

        sidebar.append(&plume::label("Устройства", "pf-section-label"));
        if let Some(monitor) = self.volumes.borrow().as_ref() {
            let system_root = gio::File::for_path("/");
            for mount in monitor.mounts() {
                let root = mount.root();
                if !root.equal(&system_root) {
                    if mount.can_eject() || mount.can_unmount() {
                        let row = gtk::Box::new(Orientation::Horizontal, 2);
                        let button = gtk::Button::new();
                        button.add_css_class("pf-place");
                        button.set_hexpand(true);
                        let inner = gtk::Box::new(Orientation::Horizontal, 8);
                        inner.append(&gtk::Image::from_icon_name("drive-removable-media-symbolic"));
                        let text = gtk::Label::new(Some(&mount.name()));
                        text.set_xalign(0.0);
                        text.set_ellipsize(pango::EllipsizeMode::End);
                        inner.append(&text);
                        button.set_child(Some(&inner));
                        self.sidebar_files
                            .borrow_mut()
                            .insert(button.clone().upcast(), root.clone());
                        let root_nav = root.clone();
                        button.connect_clicked(glib::clone!(
                            #[weak(rename_to = app)]
                            self,
                            move |_| {
                                if app.narrow.get()
                                    && let Some(places) = app.places.borrow().as_ref()
                                {
                                    places.popdown();
                                }
                                if let Some(active) = app.active.borrow().clone() {
                                    app.navigate(&active, &root_nav, true);
                                }
                            }
                        ));
                        let eject = icon_button("media-eject-symbolic", "Безопасно извлечь");
                        let mount_clone = mount.clone();
                        let root_eject = root.clone();
                        eject.connect_clicked(glib::clone!(
                            #[weak(rename_to = app)]
                            self,
                            move |_| {
                                if !app.running_transfers.borrow().is_empty() {
                                    app.show_message(
                                        "Дождитесь завершения копирования файлов перед извлечением устройства.",
                                    );
                                    return;
                                }
                                let parent = app.window.borrow().clone();
                                let op = gtk::MountOperation::new(parent.as_ref());
                                let app_weak = Rc::downgrade(&app);
                                let root_after = root_eject.clone();
                                let done = move |res: Result<(), glib::Error>| {
                                    let Some(app) = app_weak.upgrade() else { return };
                                    match res {
                                        Ok(()) => {
                                            let home = gio::File::for_path(glib::home_dir());
                                            for tab in app.tabs.borrow().clone() {
                                                let loc = tab.location.borrow().clone();
                                                if loc.equal(&root_after) || loc.has_prefix(&root_after) {
                                                    app.navigate(&tab, &home, true);
                                                }
                                            }
                                            app.build_sidebar();
                                            if let Some(status) = app.status.borrow().as_ref() {
                                                status.set_text("Устройство безопасно извлечено");
                                            }
                                        }
                                        Err(err) => {
                                            if app.window.borrow().is_some() {
                                                app.show_message(err.message());
                                            }
                                        }
                                    }
                                };
                                if mount_clone.can_eject() {
                                    mount_clone.eject_with_operation(
                                        gio::MountUnmountFlags::NONE,
                                        Some(&op),
                                        gio::Cancellable::NONE,
                                        done,
                                    );
                                } else {
                                    mount_clone.unmount_with_operation(
                                        gio::MountUnmountFlags::NONE,
                                        Some(&op),
                                        gio::Cancellable::NONE,
                                        done,
                                    );
                                }
                            }
                        ));
                        row.append(&button);
                        row.append(&eject);
                        sidebar.append(&row);
                    } else {
                        self.add_place(
                            &sidebar,
                            &mount.name(),
                            "drive-removable-media-symbolic",
                            &root,
                        );
                    }
                }
            }
            for volume in monitor.volumes() {
                if volume.get_mount().is_none() {
                    self.add_volume(&sidebar, &volume);
                }
            }
        }
        self.add_place(
            &sidebar,
            "Сеть",
            "network-workgroup-symbolic",
            &gio::File::for_uri("network:///"),
        );
        self.update_sidebar_active();
    }

    fn toggle_bookmark(self: &Rc<Self>) {
        let Some(active) = self.active.borrow().clone() else {
            return;
        };
        let path = bookmarks_path();
        if let Some(dir) = path.parent()
            && std::fs::create_dir_all(dir).is_err()
        {
            self.show_message("Не удалось создать каталог настроек закладок.");
            return;
        }
        let existing = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => {
                self.show_message(&format!("Не удалось прочитать закладки: {err}"));
                return;
            }
        };
        let uri = active.location.borrow().uri();
        let mut updated = String::new();
        let mut found = false;
        for line in existing.lines() {
            if line.is_empty() {
                continue;
            }
            if line == uri.as_str() {
                found = true;
                continue;
            }
            updated.push_str(line);
            updated.push('\n');
        }
        if !found {
            updated.push_str(&uri);
            updated.push('\n');
        }
        if let Err(err) = plume::runtime::write_changed(&path, &updated) {
            self.show_message(&err.to_string());
        } else {
            self.build_sidebar();
        }
    }

    fn change_icon_size(&self, direction: i32) {
        let next = step_icon_size(self.icon_size.get(), direction);
        if next == self.icon_size.get() {
            return;
        }
        self.icon_size.set(next);
        for tab in self.tabs.borrow().iter() {
            views::update_icon_widgets(tab.page.upcast_ref(), next);
            tab.page.queue_resize();
        }
        self.save_view_settings();
    }

    fn open_selected(self: &Rc<Self>, in_new_tab: bool) {
        let Some(active) = self.active.borrow().clone() else {
            return;
        };
        for (idx, file) in active.selected_files().into_iter().enumerate() {
            self.open_file(&active, &file, in_new_tab || idx > 0);
        }
    }

    fn duplicate_selected(self: &Rc<Self>) {
        let Some(active) = self.active.borrow().clone() else {
            return;
        };
        let files = active.selected_files();
        if files.is_empty() {
            return;
        }
        let destination = active.location.borrow().clone();
        ops::start_job(self, JobKind::Copy, files, Some(destination), None);
    }

    fn archive_selected(self: &Rc<Self>, extract: bool, name: Option<&str>) {
        let Some(active) = self.active.borrow().clone() else {
            return;
        };
        let files = active.selected_files();
        if files.is_empty() {
            self.show_message("Сначала выберите файлы.");
            return;
        }
        let destination = active.location.borrow().clone();
        ops::start_job(
            self,
            if extract {
                JobKind::Extract
            } else {
                JobKind::Archive
            },
            files,
            Some(destination),
            name.map(str::to_owned),
        );
    }

    fn open_terminal(&self, selected_only: bool) {
        let Some(active) = self.active.borrow().clone() else {
            return;
        };
        let folder = if selected_only {
            let files = active.selected_files();
            if files.len() != 1 {
                return;
            }
            files[0].clone()
        } else {
            active.location.borrow().clone()
        };
        let Some(path) = folder.path() else {
            self.show_message("Терминал можно открыть только в локальной папке.");
            return;
        };
        let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::NONE);
        let dir_arg = path.as_os_str();
        if let Err(err) = launcher.spawn(&[
            std::ffi::OsStr::new("plume-terminal"),
            std::ffi::OsStr::new("--directory"),
            dir_arg,
        ]) {
            self.show_message(err.message());
        }
    }

    fn register_actions(self: &Rc<Self>) {
        if self.actions_ready.get() {
            return;
        }
        self.actions_ready.set(true);
        let app = &self.application;

        let stateless = [
            "new-tab",
            "close-tab",
            "new-folder",
            "rename",
            "copy",
            "copy-path",
            "cut",
            "paste",
            "duplicate",
            "archive",
            "archive-tar",
            "extract",
            "trash",
            "delete",
            "restore",
            "empty-trash",
            "properties",
            "open-with",
            "bookmark",
            "open",
            "open-new-tab",
            "hidden",
            "refresh",
            "location",
            "search",
            "grid",
            "list",
            "compact",
            "zoom-in",
            "zoom-out",
            "zoom-reset",
            "terminal",
            "terminal-selected",
        ];
        for name in stateless {
            let action = gio::SimpleAction::new(name, None);
            let app_weak = Rc::downgrade(self);
            let action_name = name;
            action.connect_activate(move |_, _| {
                let Some(state) = app_weak.upgrade() else {
                    return;
                };
                state.handle_action(action_name);
            });
            app.add_action(&action);
        }

        let stateful: [(&str, Option<&glib::VariantTy>, glib::Variant); 4] = [
            ("view", Some(glib::VariantTy::STRING), "list".to_variant()),
            ("sort", Some(glib::VariantTy::STRING), "name".to_variant()),
            ("descending", None, false.to_variant()),
            ("folders-first", None, true.to_variant()),
        ];
        for (name, ptype, initial) in stateful {
            let action = gio::SimpleAction::new_stateful(name, ptype, &initial);
            let app_weak = Rc::downgrade(self);
            let action_name = name;
            action.connect_change_state(move |_, value| {
                let Some(state) = app_weak.upgrade() else {
                    return;
                };
                let Some(value) = value else {
                    return;
                };
                let Some(tab) = state.active.borrow().clone() else {
                    return;
                };
                match action_name {
                    "view" => {
                        if let Some(mode) = value.str() {
                            state.set_view_mode(ViewMode::from_name(mode));
                        }
                        return;
                    }
                    "sort" => {
                        if let Some(mode) = value.str() {
                            let sort = SortMode::from_name(mode);
                            tab.sort_mode.set(sort);
                            state.default_sort_mode.set(sort);
                        }
                    }
                    "descending" => {
                        if let Some(flag) = value.get::<bool>() {
                            tab.descending.set(flag);
                            state.default_descending.set(flag);
                        }
                    }
                    "folders-first" => {
                        if let Some(flag) = value.get::<bool>() {
                            tab.folders_first.set(flag);
                            state.default_folders_first.set(flag);
                        }
                    }
                    _ => return,
                }
                tab.sorter.changed(gtk::SorterChange::Different);
                state.update_view_actions();
                state.save_view_settings();
            });
            app.add_action(&action);
        }

        let bindings = [
            ("app.new-tab", "<Control>t"),
            ("app.close-tab", "<Control>w"),
            ("app.new-folder", "<Control><Shift>n"),
            ("app.rename", "F2"),
            ("app.copy", "<Control>c"),
            ("app.copy-path", "<Control><Shift>c"),
            ("app.cut", "<Control>x"),
            ("app.paste", "<Control>v"),
            ("app.duplicate", "<Control>d"),
            ("app.trash", "Delete"),
            ("app.delete", "<Shift>Delete"),
            ("app.properties", "<Alt>Return"),
            ("app.hidden", "<Control>h"),
            ("app.bookmark", "<Control>b"),
            ("app.refresh", "F5"),
            ("app.location", "<Control>l"),
            ("app.search", "<Control>f"),
            ("app.grid", "<Control>1"),
            ("app.list", "<Control>2"),
            ("app.compact", "<Control>3"),
            ("app.zoom-in", "<Control>plus"),
            ("app.zoom-out", "<Control>minus"),
            ("app.zoom-reset", "<Control>0"),
        ];
        for (action, accel) in bindings {
            if action == "app.zoom-in" {
                app.set_accels_for_action(action, &[accel, "<Control>equal"]);
            } else {
                app.set_accels_for_action(action, &[accel]);
            }
        }
    }

    fn handle_action(self: &Rc<Self>, name: &str) {
        let is_virtual = self
            .active
            .borrow()
            .as_ref()
            .is_some_and(|tab| {
                let loc = tab.location.borrow();
                loc.has_uri_scheme("trash") || loc.has_uri_scheme("network")
            });
        let is_native = self
            .active
            .borrow()
            .as_ref()
            .is_some_and(|tab| tab.location.borrow().is_native());
        if is_virtual
            && matches!(
                name,
                "new-folder" | "rename" | "cut" | "paste" | "duplicate" | "bookmark"
            )
        {
            return;
        }
        if !is_native && matches!(name, "archive" | "archive-tar" | "extract") {
            return;
        }
        match name {
            "new-tab" => self.on_add_tab(),
            "close-tab" => {
                let active = self.active.borrow().clone();
                if let Some(active) = active {
                    self.close_tab(&active);
                }
            }
            "new-folder" => ops::ask_name(self, JobKind::Mkdir),
            "rename" => ops::ask_name(self, JobKind::Rename),
            "copy" => ops::copy_selection(self, false),
            "copy-path" => ops::copy_paths(self),
            "cut" => ops::copy_selection(self, true),
            "paste" => ops::paste_files(self),
            "duplicate" => self.duplicate_selected(),
            "archive" => self.archive_selected(false, Some("Архив.zip")),
            "archive-tar" => self.archive_selected(false, Some("Архив.tar.gz")),
            "extract" => self.archive_selected(true, None),
            "trash" => ops::delete_selection(self, false),
            "delete" => ops::delete_selection(self, true),
            "restore" => ops::restore_selection(self),
            "empty-trash" => ops::empty_trash(self),
            "properties" => ops::show_properties(self),
            "open-with" => ops::show_open_with(self),
            "bookmark" => self.toggle_bookmark(),
            "open" => self.open_selected(false),
            "open-new-tab" => self.open_selected(true),
            "hidden" => {
                let tab = self.active.borrow().clone();
                if let Some(tab) = tab {
                    tab.show_hidden.set(!tab.show_hidden.get());
                    tab.filter.changed(gtk::FilterChange::Different);
                }
            }
            "refresh" => self.on_refresh(),
            "location" => self.show_path_entry(),
            "search" => {
                if let Some(stack) = self.path_stack.borrow().as_ref() {
                    stack.set_visible_child_name("crumbs");
                }
                self.show_search(true);
                if let Some(entry) = self.search_entry.borrow().as_ref() {
                    entry.grab_focus();
                    entry.select_region(0, -1);
                }
            }
            "grid" => self.set_view_mode(ViewMode::Icons),
            "list" => self.set_view_mode(ViewMode::List),
            "compact" => self.set_view_mode(ViewMode::Compact),
            "zoom-in" => self.change_icon_size(1),
            "zoom-out" => self.change_icon_size(-1),
            "zoom-reset" => self.change_icon_size(0),
            "terminal" => self.open_terminal(false),
            "terminal-selected" => self.open_terminal(true),
            _ => {}
        }
    }

    fn set_compact_layout(&self, narrow: bool) {
        if self.narrow.get() == narrow {
            return;
        }
        self.narrow.set(narrow);
        let (Some(places), Some(sidebar), Some(content)) = (
            self.places.borrow().clone(),
            self.sidebar_scroll.borrow().clone(),
            self.content.borrow().clone(),
        ) else {
            return;
        };
        let popup = places.popover().and_downcast::<gtk::Popover>();
        if narrow {
            content.remove(&sidebar);
            sidebar.set_min_content_height(310);
            if let Some(popup) = popup {
                popup.set_child(Some(&sidebar));
            }
        } else {
            if let Some(popup) = popup {
                popup.popdown();
                popup.set_child(None::<&gtk::Widget>);
            }
            sidebar.set_min_content_height(-1);
            content.prepend(&sidebar);
        }
        places.set_visible(narrow);
        if let Some(btn) = self.grid_button.borrow().as_ref() {
            btn.set_visible(!narrow);
        }
        if let Some(btn) = self.list_button.borrow().as_ref() {
            btn.set_visible(!narrow);
        }
        if let Some(btn) = self.refresh_button.borrow().as_ref() {
            btn.set_visible(!narrow);
        }
        if let Some(btn) = self.search_button.borrow().as_ref() {
            btn.set_visible(narrow);
        }
        let searching = self
            .active
            .borrow()
            .as_ref()
            .is_some_and(|tab| tab.search_folded.borrow().is_some())
            || self
                .search_entry
                .borrow()
                .as_ref()
                .is_some_and(|entry| entry.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN));
        self.show_search(searching);
        for tab in self.tabs.borrow().iter() {
            if let Some(date_head) = tab.date_head.get() {
                date_head.set_visible(!narrow);
            }
        }
    }

    fn on_key_pressed(
        self: &Rc<Self>,
        key: gdk::Key,
        state: gdk::ModifierType,
    ) -> glib::Propagation {
        let entry_visible = self
            .path_stack
            .borrow()
            .as_ref()
            .and_then(gtk::Stack::visible_child_name)
            .is_some_and(|name| name == "entry");
        if key == gdk::Key::Escape && entry_visible {
            if let Some(stack) = self.path_stack.borrow().as_ref() {
                stack.set_visible_child_name("crumbs");
            }
            if let Some(active) = self.active.borrow().as_ref() {
                active.focus_active_view();
            }
            return glib::Propagation::Stop;
        }
        let has_search = self
            .active
            .borrow()
            .as_ref()
            .is_some_and(|tab| tab.search_folded.borrow().is_some())
            || (self.narrow.get()
                && self
                    .search_entry
                    .borrow()
                    .as_ref()
                    .is_some_and(|w| w.is_visible()));
        if key == gdk::Key::Escape && has_search {
            self.stop_search();
            return glib::Propagation::Stop;
        }
        if state.contains(gdk::ModifierType::ALT_MASK) && key == gdk::Key::Left {
            self.on_back();
            return glib::Propagation::Stop;
        }
        if state.contains(gdk::ModifierType::ALT_MASK) && key == gdk::Key::Right {
            self.on_forward();
            return glib::Propagation::Stop;
        }
        let focus_editable = self
            .window
            .borrow()
            .as_ref()
            .and_then(GtkWindowExt::focus)
            .is_some_and(|w| w.is::<gtk::Editable>());
        if key == gdk::Key::BackSpace
            && !state.contains(gdk::ModifierType::CONTROL_MASK)
            && !focus_editable
        {
            self.on_up();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    }

    fn on_window_destroy(&self) {
        ops::cancel_paste(self);
        self.window.replace(None);
        self.header.replace(None);
        self.toolbar.replace(None);
        self.tabs_box.replace(None);
        self.pages.replace(None);
        self.breadcrumbs.replace(None);
        self.path_entry.replace(None);
        self.path_stack.replace(None);
        self.search_entry.replace(None);
        self.search_button.replace(None);
        self.search_signal.replace(None);
        self.status.replace(None);
        self.transfers.replace(None);
        self.back_button.replace(None);
        self.forward_button.replace(None);
        self.up_button.replace(None);
        self.list_button.replace(None);
        self.grid_button.replace(None);
        self.sidebar.replace(None);
        self.sidebar_files.borrow_mut().clear();
        self.content.replace(None);
        self.sidebar_scroll.replace(None);
        self.places.replace(None);
        self.refresh_button.replace(None);
        self.active.replace(None);
        for tab in self.tabs.borrow().iter() {
            tab.clear_dir_watch();
            tab.item_positions.borrow_mut().clear();
            tab.context_popovers.borrow_mut().clear();
        }
        self.tabs.borrow_mut().clear();
        if let Some(monitor) = self.volumes.borrow_mut().take() {
            for id in self.volume_handlers.borrow_mut().drain(..) {
                monitor.disconnect(id);
            }
        }
        self.thumb_cache.borrow_mut().clear();
        self.thumb_tokens.borrow_mut().clear();
    }

    fn ensure_window(self: &Rc<Self>) {
        if self.window.borrow().is_some() {
            return;
        }
        self.load_view_settings();
        self.register_actions();

        let window = plume::app_window(&self.application);
        let allow_close = Rc::new(Cell::new(false));
        let allow_close_cb = allow_close.clone();
        window.connect_close_request(glib::clone!(
            #[weak(rename_to = app)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |win| {
                if allow_close_cb.get() || app.running_transfers.borrow().is_empty() {
                    return glib::Propagation::Proceed;
                }
                let dialog = gtk::AlertDialog::builder()
                    .message("Идёт копирование или перемещение файлов")
                    .detail("Если закрыть окно сейчас, передача продолжится в фоне. Не извлекай флешку до её завершения.")
                    .buttons(["Остаться", "Закрыть окно"])
                    .cancel_button(0)
                    .default_button(0)
                    .build();
                let allow_after = allow_close_cb.clone();
                let win_after = win.clone();
                dialog.choose(Some(win), gio::Cancellable::NONE, move |choice| {
                    if choice == Ok(1) {
                        allow_after.set(true);
                        win_after.close();
                    }
                });
                glib::Propagation::Stop
            }
        ));
        window.connect_destroy(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.on_window_destroy()
        ));
        window.add_css_class("pf-window");
        window.set_title(Some("Файлы"));
        window.set_default_size(950, 620);

        let header = plume::header_bar();
        window.set_titlebar(Some(&header));
        let tabs_box = gtk::Box::new(Orientation::Horizontal, 0);
        tabs_box.add_css_class("pf-tab-strip");
        let tabs_scroll = gtk::ScrolledWindow::new();
        tabs_scroll.add_css_class("pf-tabs-scroll");
        tabs_scroll.set_policy(PolicyType::Automatic, PolicyType::Never);
        tabs_scroll.set_propagate_natural_width(true);
        tabs_scroll.set_max_content_width(680);
        tabs_scroll.set_child(Some(&tabs_box));
        let tabs_title = gtk::Box::new(Orientation::Horizontal, 4);
        tabs_title.add_css_class("pf-tabs-title");
        tabs_title.append(&tabs_scroll);
        let add_tab = icon_button("list-add-symbolic", "Новая вкладка");
        add_tab.connect_clicked(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.on_add_tab()
        ));
        tabs_title.append(&add_tab);
        header.pack_start(&tabs_title);
        header.set_title_widget(Some(&gtk::Box::new(Orientation::Horizontal, 0)));

        let main_box = gtk::Box::new(Orientation::Vertical, 0);
        window.set_child(Some(&main_box));
        let toolbar = gtk::Box::new(Orientation::Horizontal, 4);
        toolbar.add_css_class("pf-toolbar");
        let places = gtk::MenuButton::new();
        places.set_icon_name("sidebar-show-symbolic");
        places.set_popover(Some(&gtk::Popover::new()));
        places.set_tooltip_text(Some("Места и устройства"));
        toolbar.append(&places);

        let back_button = icon_button("go-previous-symbolic", "Назад");
        let forward_button = icon_button("go-next-symbolic", "Вперёд");
        let up_button = icon_button("go-up-symbolic", "На уровень выше");
        let refresh_button = icon_button("view-refresh-symbolic", "Обновить");
        back_button.connect_clicked(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.on_back()
        ));
        forward_button.connect_clicked(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.on_forward()
        ));
        up_button.connect_clicked(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.on_up()
        ));
        refresh_button.connect_clicked(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.on_refresh()
        ));
        toolbar.append(&back_button);
        toolbar.append(&forward_button);
        toolbar.append(&up_button);
        toolbar.append(&refresh_button);

        let path_stack = gtk::Stack::new();
        path_stack.set_transition_type(gtk::StackTransitionType::None);
        path_stack.set_hexpand(true);
        path_stack.add_css_class("pf-path");
        let crumb_row = gtk::Box::new(Orientation::Horizontal, 2);
        crumb_row.set_hexpand(true);
        let breadcrumbs = gtk::Box::new(Orientation::Horizontal, 1);
        breadcrumbs.set_hexpand(true);
        breadcrumbs.add_css_class("pf-breadcrumbs");
        let crumb_scroll = gtk::ScrolledWindow::new();
        crumb_scroll.set_hexpand(true);
        crumb_scroll.set_policy(PolicyType::External, PolicyType::Never);
        crumb_scroll.set_child(Some(&breadcrumbs));
        crumb_scroll.set_tooltip_text(Some("Нажмите, чтобы ввести путь (Ctrl+L)"));
        crumb_scroll.hadjustment().connect_changed(|adj| {
            adj.set_value(adj.upper());
        });
        let crumb_click = gtk::GestureClick::new();
        crumb_click.set_button(1);
        let scroll_for_pick = crumb_scroll.clone();
        crumb_click.connect_released(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_, _, x, y| {
                let hit_button = scroll_for_pick
                    .pick(x, y, gtk::PickFlags::DEFAULT)
                    .is_some_and(|w| {
                        w.is::<gtk::Button>() || w.ancestor(gtk::Button::static_type()).is_some()
                    });
                if !hit_button {
                    app.show_path_entry();
                }
            }
        ));
        crumb_scroll.add_controller(crumb_click);
        let edit_path_button = gtk::Button::from_icon_name("document-edit-symbolic");
        edit_path_button.add_css_class("pf-crumb");
        edit_path_button.set_tooltip_text(Some("Ввести путь (Ctrl+L)"));
        edit_path_button.update_property(&[gtk::accessible::Property::Label("Ввести путь")]);
        edit_path_button.connect_clicked(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.show_path_entry()
        ));
        crumb_row.append(&crumb_scroll);
        crumb_row.append(&edit_path_button);
        path_stack.add_named(&crumb_row, Some("crumbs"));
        let path_entry = gtk::Entry::new();
        path_entry.set_width_chars(6);
        path_entry.connect_activate(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |entry| app.on_path_activate(entry)
        ));
        let path_focus = gtk::EventControllerFocus::new();
        let stack_for_focus = path_stack.clone();
        path_focus.connect_leave(move |ctrl| {
            let ctrl = ctrl.clone();
            let stack = stack_for_focus.clone();
            glib::idle_add_local_once(move || {
                if !ctrl.contains_focus()
                    && stack.visible_child_name().as_deref() == Some("entry")
                {
                    stack.set_visible_child_name("crumbs");
                }
            });
        });
        path_entry.add_controller(path_focus);
        path_stack.add_named(&path_entry, Some("entry"));
        toolbar.append(&path_stack);

        let search_entry = gtk::SearchEntry::new();
        search_entry.add_css_class("pf-search");
        search_entry.set_tooltip_text(Some("Поиск в текущей папке"));
        search_entry.set_placeholder_text(Some("Поиск в папке"));
        let search_signal = search_entry.connect_changed(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |entry| app.on_search_changed(entry)
        ));
        search_entry.connect_stop_search(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.stop_search()
        ));
        toolbar.append(&search_entry);

        let search_button = icon_button("system-search-symbolic", "Поиск (Ctrl+F)");
        search_button.connect_clicked(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.toggle_search()
        ));
        toolbar.append(&search_button);

        let grid_button = icon_button("view-grid-symbolic", "Плитка");
        let list_button = icon_button("view-list-symbolic", "Список");
        grid_button.connect_clicked(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.set_view_mode(ViewMode::Icons)
        ));
        list_button.connect_clicked(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.set_view_mode(ViewMode::List)
        ));
        toolbar.append(&grid_button);
        toolbar.append(&list_button);

        let menu_button = gtk::MenuButton::new();
        menu_button.set_icon_name("open-menu-symbolic");
        menu_button.set_create_popup_func(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |button| {
                if let Some(active) = app.active.borrow().clone() {
                    let model = menus::create_menu(&active, true);
                    button.set_menu_model(Some(&model));
                    if let Some(popover) = button.popover() {
                        popover.add_css_class("pf-menu");
                    }
                }
            }
        ));
        toolbar.append(&menu_button);
        main_box.append(&toolbar);

        let content = gtk::Box::new(Orientation::Horizontal, 0);
        content.set_vexpand(true);
        let sidebar = gtk::Box::new(Orientation::Vertical, 2);
        sidebar.add_css_class("pf-sidebar");
        let sidebar_scroll = gtk::ScrolledWindow::new();
        sidebar_scroll.add_css_class("pf-sidebar-scroll");
        sidebar_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
        sidebar_scroll.set_child(Some(&sidebar));
        content.append(&sidebar_scroll);
        let pages = gtk::Stack::new();
        pages.add_css_class("pf-pages");
        pages.set_transition_type(gtk::StackTransitionType::None);
        pages.set_hexpand(true);
        content.append(&pages);
        main_box.append(&content);

        let transfers = gtk::Box::new(Orientation::Vertical, 0);
        for row in self.running_transfers.borrow().iter() {
            transfers.append(row);
        }
        main_box.append(&transfers);

        let status = gtk::Label::new(None);
        status.set_xalign(0.0);
        status.set_ellipsize(pango::EllipsizeMode::End);
        status.add_css_class("pf-status");
        main_box.append(&status);

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = app)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| app.on_key_pressed(key, state)
        ));
        window.add_controller(keys);

        let monitor = gio::VolumeMonitor::get();
        let handlers = vec![
            monitor.connect_mount_added(glib::clone!(
                #[weak(rename_to = app)]
                self,
                move |_, _| {
                    if app.window.borrow().is_some() {
                        app.build_sidebar();
                    }
                }
            )),
            monitor.connect_mount_removed(glib::clone!(
                #[weak(rename_to = app)]
                self,
                move |_, _| {
                    if app.window.borrow().is_some() {
                        app.build_sidebar();
                    }
                }
            )),
            monitor.connect_volume_added(glib::clone!(
                #[weak(rename_to = app)]
                self,
                move |_, _| {
                    if app.window.borrow().is_some() {
                        app.build_sidebar();
                    }
                }
            )),
            monitor.connect_volume_removed(glib::clone!(
                #[weak(rename_to = app)]
                self,
                move |_, _| {
                    if app.window.borrow().is_some() {
                        app.build_sidebar();
                    }
                }
            )),
        ];

        self.window.replace(Some(window.clone()));
        self.header.replace(Some(header));
        self.toolbar.replace(Some(toolbar));
        self.tabs_box.replace(Some(tabs_box));
        self.pages.replace(Some(pages));
        self.breadcrumbs.replace(Some(breadcrumbs));
        self.path_entry.replace(Some(path_entry));
        self.path_stack.replace(Some(path_stack));
        self.search_entry.replace(Some(search_entry));
        self.search_button.replace(Some(search_button));
        self.search_signal.replace(Some(search_signal));
        self.status.replace(Some(status));
        self.transfers.replace(Some(transfers));
        self.back_button.replace(Some(back_button));
        self.forward_button.replace(Some(forward_button));
        self.up_button.replace(Some(up_button));
        self.list_button.replace(Some(list_button));
        self.grid_button.replace(Some(grid_button));
        self.sidebar.replace(Some(sidebar));
        self.content.replace(Some(content));
        self.sidebar_scroll.replace(Some(sidebar_scroll));
        self.places.replace(Some(places));
        self.refresh_button.replace(Some(refresh_button));
        self.volumes.replace(Some(monitor));
        self.volume_handlers.replace(handlers);

        self.build_sidebar();
        // Let Wayfire allocate a small tiled window before measuring the wide toolbar.
        self.narrow.set(false);
        self.set_compact_layout(true);
        window.connect_realize(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |win| {
                if let Some(surface) = win.surface() {
                    surface.connect_layout(glib::clone!(
                        #[weak]
                        app,
                        move |surface, width, _| {
                            if app
                                .window
                                .borrow()
                                .as_ref()
                                .and_then(|w| w.surface())
                                .is_some_and(|s| s == *surface)
                            {
                                app.set_compact_layout(width < 740);
                            }
                        }
                    ));
                }
            }
        ));
    }

    fn on_activate(self: &Rc<Self>) {
        self.ensure_window();
        if self.active.borrow().is_none() {
            let home = gio::File::for_path(glib::home_dir());
            self.create_tab(&home);
        }
        if let Some(window) = self.window.borrow().as_ref() {
            window.present();
        }
    }

    fn on_open(self: &Rc<Self>, files: &[gio::File]) {
        self.ensure_window();
        for file in files {
            if file.query_file_type(gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE)
                == gio::FileType::Regular
            {
                if self.active.borrow().is_none() {
                    self.on_activate();
                }
                if let Some(active) = self.active.borrow().clone() {
                    self.open_file(&active, file, false);
                }
            } else {
                self.create_tab(file);
            }
        }
        self.on_activate();
    }
}

fn on_activate_item(tab: &Rc<FileTab>, pos: u32) {
    let Some(info) = tab.sorted.item(pos).and_downcast::<gio::FileInfo>() else {
        return;
    };
    let file = tab.location.borrow().child(info.name());
    if let Some(app) = tab.app.upgrade() {
        app.open_file(tab, &file, false);
    }
}

fn main() -> glib::ExitCode {
    let application = gtk::Application::builder()
        .application_id("org.plume.Files")
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    let app = FileApp::new(&application);
    application.connect_activate(glib::clone!(
        #[strong]
        app,
        move |_| app.on_activate()
    ));
    application.connect_open(glib::clone!(
        #[strong]
        app,
        move |_, files, _| app.on_open(files)
    ));
    application.run()
}
