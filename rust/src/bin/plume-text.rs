#![forbid(unsafe_code)]

use gtk::{Orientation, gdk, gio, glib, pango, prelude::*};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Closing {
    None,
    Tab,
    Window,
}

fn format_tab_title(path: Option<&Path>, modified: bool) -> String {
    let base = path
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Новый файл".to_owned());
    if modified {
        format!("• {base}")
    } else {
        base
    }
}

fn shorten_home(path: &Path, home: &Path) -> String {
    let text = path.to_string_lossy();
    let home_text = home.to_string_lossy();
    if let Some(rest) = text.strip_prefix(home_text.as_ref())
        && rest.starts_with('/')
    {
        format!("~{rest}")
    } else {
        text.into_owned()
    }
}

fn format_status(line: i32, column: i32, path: Option<&Path>, home: &Path) -> String {
    match path {
        Some(path) => format!(
            "Строка {line}, столбец {column}  ·  UTF-8  ·  {}",
            shorten_home(path, home)
        ),
        None => format!("Строка {line}, столбец {column}  ·  UTF-8"),
    }
}

struct TextTab {
    page: gtk::ScrolledWindow,
    view: gtk::TextView,
    buf: gtk::TextBuffer,
    tab_lbl: gtk::Label,
    path: RefCell<Option<PathBuf>>,
    etag: RefCell<Option<glib::GString>>,
}

impl TextTab {
    fn update_title(&self) {
        let path = self.path.borrow();
        let title = format_tab_title(path.as_deref(), self.buf.is_modified());
        let tooltip = path
            .as_deref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Новый файл".to_owned());
        self.tab_lbl.set_text(&title);
        self.tab_lbl.set_tooltip_text(Some(&tooltip));
    }
}

struct TextApp {
    window: gtk::ApplicationWindow,
    notebook: gtk::Notebook,
    find_bar: gtk::Box,
    find_entry: gtk::Entry,
    replace_entry: gtk::Entry,
    status_lbl: gtk::Label,
    tabs: RefCell<Vec<Rc<TextTab>>>,
    pending: RefCell<Option<Rc<TextTab>>>,
    closing: Cell<Closing>,
    close_index: Cell<usize>,
    pending_gen: Cell<u64>,
    opening: Cell<bool>,
}

impl TextApp {
    fn show_error(&self, title: &str, message: &str) {
        gtk::AlertDialog::builder()
            .message(title)
            .detail(message)
            .build()
            .show(Some(&self.window));
    }

    fn current_tab(&self) -> Option<Rc<TextTab>> {
        let idx = self.notebook.current_page()? as usize;
        self.tabs.borrow().get(idx).cloned()
    }

    fn update_cursor_status(&self) {
        let Some(tab) = self.current_tab() else {
            return;
        };
        let iter = tab.buf.iter_at_mark(&tab.buf.get_insert());
        let home = glib::home_dir();
        let path = tab.path.borrow();
        self.status_lbl.set_text(&format_status(
            iter.line() + 1,
            iter.line_offset() + 1,
            path.as_deref(),
            &home,
        ));
    }

    fn add_tab(self: &Rc<Self>, path: Option<PathBuf>, text: &str) -> Rc<TextTab> {
        let scroll = gtk::ScrolledWindow::new();
        let view = gtk::TextView::new();
        view.add_css_class("pt-editor");
        view.set_monospace(true);
        view.set_wrap_mode(gtk::WrapMode::WordChar);
        let buf = view.buffer();
        buf.set_enable_undo(false);
        buf.set_text(text);
        let start = buf.start_iter();
        buf.place_cursor(&start);
        buf.set_enable_undo(true);
        buf.set_modified(false);
        scroll.set_child(Some(&view));

        let head = gtk::Box::new(Orientation::Horizontal, 8);
        let tab_lbl = gtk::Label::new(None);
        tab_lbl.set_width_chars(18);
        tab_lbl.set_max_width_chars(25);
        tab_lbl.set_ellipsize(pango::EllipsizeMode::Middle);
        let close = plume::icon_button(c"window-close-symbolic", c"Закрыть вкладку");
        head.append(&tab_lbl);
        head.append(&close);

        let tab = Rc::new(TextTab {
            page: scroll.clone(),
            view: view.clone(),
            buf: buf.clone(),
            tab_lbl,
            path: RefCell::new(path),
            etag: RefCell::new(None),
        });
        tab.update_title();

        buf.connect_modified_changed(glib::clone!(
            #[weak]
            tab,
            move |_| tab.update_title()
        ));
        buf.connect_cursor_position_notify(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.update_cursor_status()
        ));
        close.connect_clicked(glib::clone!(
            #[weak(rename_to = app)]
            self,
            #[weak]
            tab,
            move |_| app.request_close(Some(tab))
        ));

        self.tabs.borrow_mut().push(tab.clone());
        let idx = self.notebook.append_page(&scroll, Some(&head));
        self.notebook.set_current_page(Some(idx));
        view.grab_focus();
        self.update_cursor_status();
        tab
    }

    fn open_file(self: &Rc<Self>, file: &gio::File) {
        let ensure_not_empty = |app: &Rc<Self>| {
            if app.tabs.borrow().is_empty() && IN_FLIGHT_OPENS.with(|s| s.borrow().is_empty()) {
                app.add_tab(None, "");
            }
        };
        let Some(raw_path) = file.path() else {
            self.show_error(
                "Не удалось открыть документ",
                "Выберите файл на подключённом диске.",
            );
            ensure_not_empty(self);
            return;
        };
        let path = std::fs::canonicalize(&raw_path).unwrap_or(raw_path);
        thread_local! {
            static IN_FLIGHT_OPENS: RefCell<std::collections::HashSet<PathBuf>> =
                RefCell::new(std::collections::HashSet::new());
        }
        let existing = {
            let tabs = self.tabs.borrow();
            tabs.iter()
                .position(|tab| {
                    tab.path
                        .borrow()
                        .as_deref()
                        .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()))
                        .as_deref()
                        == Some(path.as_path())
                })
                .map(|idx| (idx as u32, tabs[idx].view.clone()))
        };
        if let Some((idx, view)) = existing {
            self.notebook.set_current_page(Some(idx));
            view.grab_focus();
            return;
        }
        if !IN_FLIGHT_OPENS.with(|s| s.borrow_mut().insert(path.clone())) {
            return;
        }
        let info = match file.query_info(
            "standard::type,standard::size,etag::value",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        ) {
            Ok(info) => info,
            Err(error) => {
                IN_FLIGHT_OPENS.with(|s| s.borrow_mut().remove(&path));
                self.show_error("Не удалось открыть документ", error.message());
                ensure_not_empty(self);
                return;
            }
        };
        const MAX_DOC_BYTES: i64 = 64 * 1024 * 1024;
        if info.file_type() != gio::FileType::Regular {
            IN_FLIGHT_OPENS.with(|s| s.borrow_mut().remove(&path));
            self.show_error(
                "Не удалось открыть документ",
                "Выберите обычный текстовый файл.",
            );
            ensure_not_empty(self);
            return;
        }
        if info.size() > MAX_DOC_BYTES {
            IN_FLIGHT_OPENS.with(|s| s.borrow_mut().remove(&path));
            self.show_error(
                "Файл слишком большой",
                "Редактор поддерживает текстовые файлы размером до 64 МиБ.",
            );
            ensure_not_empty(self);
            return;
        }
        let etag = info.etag();
        let path_bg = path.clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let read_res = gio::spawn_blocking(move || -> Result<Vec<u8>, std::io::Error> {
                use std::io::Read;
                let mut f = std::fs::File::open(&path_bg)?;
                let mut out = Vec::new();
                let mut chunk = [0u8; 65536];
                loop {
                    match f.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            if (out.len() + n) as i64 > MAX_DOC_BYTES {
                                return Err(std::io::Error::new(
                                    std::io::ErrorKind::FileTooLarge,
                                    "Размер файла превышает 64 МиБ.",
                                ));
                            }
                            out.extend_from_slice(&chunk[..n]);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(e) => return Err(e),
                    }
                }
                Ok(out)
            })
            .await;
            IN_FLIGHT_OPENS.with(|s| s.borrow_mut().remove(&path));
            let Some(app) = weak.upgrade() else { return };
            let bytes = match read_res {
                Ok(Ok(data)) => data,
                Ok(Err(error)) => {
                    app.show_error("Не удалось открыть документ", &error.to_string());
                    if app.tabs.borrow().is_empty() && IN_FLIGHT_OPENS.with(|s| s.borrow().is_empty()) {
                        app.add_tab(None, "");
                    }
                    return;
                }
                Err(_) => {
                    app.show_error("Не удалось открыть документ", "Ошибка чтения файла.");
                    if app.tabs.borrow().is_empty() && IN_FLIGHT_OPENS.with(|s| s.borrow().is_empty()) {
                        app.add_tab(None, "");
                    }
                    return;
                }
            };
            let text = if !bytes.contains(&0) {
                std::str::from_utf8(&bytes).ok()
            } else {
                None
            };
            let Some(text) = text else {
                app.show_error(
                    "Не удалось открыть документ",
                    "Нужен текстовый файл в кодировке UTF-8 без нулевых байтов.",
                );
                if app.tabs.borrow().is_empty() && IN_FLIGHT_OPENS.with(|s| s.borrow().is_empty()) {
                    app.add_tab(None, "");
                }
                return;
            };
            // Re-check tabs in case the same file finished opening concurrently.
            let dup = {
                let tabs = app.tabs.borrow();
                tabs.iter()
                    .position(|tab| tab.path.borrow().as_deref() == Some(path.as_path()))
                    .map(|idx| (idx as u32, tabs[idx].view.clone()))
            };
            if let Some((idx, view)) = dup {
                app.notebook.set_current_page(Some(idx));
                view.grab_focus();
                return;
            }
            let tab = app.add_tab(Some(path), text);
            tab.etag.replace(etag);
        });
    }

    fn save_tab(&self, tab: &Rc<TextTab>, file: &gio::File) -> bool {
        let Some(raw_path) = file.path() else {
            self.show_error(
                "Не удалось сохранить документ",
                "Выберите папку на подключённом диске.",
            );
            return false;
        };
        let path = std::fs::canonicalize(&raw_path).unwrap_or(raw_path);
        let (start, end) = tab.buf.bounds();
        let text = tab.buf.text(&start, &end, true);
        let expected_owned = (tab.path.borrow().as_deref() == Some(path.as_path()))
            .then(|| tab.etag.borrow().clone())
            .flatten();
        match file.replace_contents(
            text.as_bytes(),
            expected_owned.as_deref(),
            false,
            gio::FileCreateFlags::NONE,
            gio::Cancellable::NONE,
        ) {
            Ok(new_etag) => {
                tab.path.replace(Some(path));
                tab.etag.replace(new_etag);
                tab.buf.set_modified(false);
                tab.update_title();
                self.update_cursor_status();
                true
            }
            Err(error) => {
                if error.matches(gio::IOErrorEnum::WrongEtag) {
                    self.show_error(
                        "Файл изменился на диске",
                        "Сохраните свою версию под другим именем с помощью Ctrl+Shift+S.",
                    );
                } else {
                    self.show_error("Не удалось сохранить документ", error.message());
                }
                false
            }
        }
    }

    fn cancel_operation(&self) {
        self.pending_gen.set(self.pending_gen.get().wrapping_add(1));
        self.pending.borrow_mut().take();
        self.closing.set(Closing::None);
    }

    fn finish_operation(self: &Rc<Self>, success: bool) {
        let mode = self.closing.get();
        if !success || mode == Closing::None {
            self.cancel_operation();
            return;
        }
        if mode == Closing::Window {
            self.close_index.set(self.close_index.get() + 1);
            self.confirm_close();
            return;
        }
        let Some(tab) = self.pending.borrow().clone() else {
            self.cancel_operation();
            return;
        };
        let page = self.notebook.page_num(&tab.page);
        self.cancel_operation();
        if let Some(page) = page {
            self.tabs.borrow_mut().remove(page as usize);
            self.notebook.remove_page(Some(page));
            self.update_cursor_status();
            if let Some(current) = self.current_tab() {
                current.view.grab_focus();
            }
        }
    }

    fn save_pending(self: &Rc<Self>, save_as: bool) {
        let Some(tab) = self.pending.borrow().clone() else {
            return;
        };
        let existing_file = tab.path.borrow().as_ref().map(gio::File::for_path);
        if let Some(file) = existing_file.as_ref()
            && !save_as
        {
            let ok = self.save_tab(&tab, file);
            self.finish_operation(ok);
            return;
        }
        let mut builder = gtk::FileDialog::builder().title("Сохранить как");
        if let Some(file) = existing_file.as_ref() {
            builder = builder.initial_file(file);
        } else {
            builder = builder.initial_name("Новый файл.txt");
        }
        let dialog = builder.build();
        let weak = Rc::downgrade(self);
        let epoch = self.pending_gen.get();
        dialog.save(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let Some(app) = weak.upgrade() else { return };
            if app.pending_gen.get() != epoch {
                return;
            }
            match result {
                Ok(file) => {
                    let ok = app
                        .pending
                        .borrow()
                        .clone()
                        .is_some_and(|pending| app.save_tab(&pending, &file));
                    app.finish_operation(ok);
                }
                Err(error) => {
                    if error.matches(gtk::DialogError::Failed) {
                        app.show_error("Не удалось выбрать файл", error.message());
                    }
                    app.finish_operation(false);
                }
            }
        });
    }

    fn save_current(self: &Rc<Self>, save_as: bool) {
        if self.pending.borrow().is_some() {
            return;
        }
        let Some(tab) = self.current_tab() else {
            return;
        };
        self.pending.replace(Some(tab));
        self.save_pending(save_as);
    }

    fn confirm_close(self: &Rc<Self>) {
        if self.closing.get() == Closing::Window {
            let next_modified = {
                let tabs = self.tabs.borrow();
                let mut idx = self.close_index.get();
                let mut found = None;
                while idx < tabs.len() {
                    if tabs[idx].buf.is_modified() {
                        found = Some(tabs[idx].clone());
                        break;
                    }
                    idx += 1;
                }
                self.close_index.set(idx);
                found
            };
            match next_modified {
                Some(tab) => {
                    self.pending.replace(Some(tab));
                }
                None => {
                    self.cancel_operation();
                    self.window.destroy();
                    return;
                }
            }
        }
        let Some(tab) = self.pending.borrow().clone() else {
            return;
        };
        if !tab.buf.is_modified() {
            self.finish_operation(true);
            return;
        }
        if let Some(page) = self.notebook.page_num(&tab.page) {
            self.notebook.set_current_page(Some(page));
        }
        let name = tab
            .path
            .borrow()
            .as_deref()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Новый файл".to_owned());
        let dialog = gtk::AlertDialog::builder()
            .message(format!("Сохранить изменения в «{name}»?"))
            .detail("Несохранённые изменения будут потеряны.")
            .buttons(["Отмена", "Не сохранять", "Сохранить"])
            .cancel_button(0)
            .default_button(2)
            .build();
        let weak = Rc::downgrade(self);
        let epoch = self.pending_gen.get();
        dialog.choose(Some(&self.window), gio::Cancellable::NONE, move |choice| {
            let Some(app) = weak.upgrade() else { return };
            if app.pending_gen.get() != epoch {
                return;
            }
            match choice {
                Ok(2) => app.save_pending(false),
                Ok(1) => app.finish_operation(true),
                _ => app.finish_operation(false),
            }
        });
    }

    fn request_close(self: &Rc<Self>, tab: Option<Rc<TextTab>>) {
        if self.pending.borrow().is_some() || self.opening.get() {
            return;
        }
        let single_tab_close = tab.is_some() && self.tabs.borrow().len() > 1;
        self.closing
            .set(if single_tab_close { Closing::Tab } else { Closing::Window });
        self.close_index.set(0);
        self.pending.replace(tab);
        self.confirm_close();
    }

    fn open_dialog(self: &Rc<Self>) {
        if self.opening.get() || self.pending.borrow().is_some() {
            return;
        }
        self.opening.set(true);
        let dialog = gtk::FileDialog::builder().title("Открыть файл").build();
        let weak = Rc::downgrade(self);
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let Some(app) = weak.upgrade() else { return };
            app.opening.set(false);
            match result {
                Ok(file) => app.open_file(&file),
                Err(error) => {
                    if error.matches(gtk::DialogError::Failed) {
                        app.show_error("Не удалось выбрать файл", error.message());
                    }
                }
            }
        });
    }

    fn find_next(&self) {
        let Some(tab) = self.current_tab() else {
            return;
        };
        let query = self.find_entry.text();
        self.find_entry.remove_css_class("error");
        if query.is_empty() {
            return;
        }
        let cursor = tab.buf.iter_at_mark(&tab.buf.get_insert());
        let found = cursor
            .forward_search(&query, gtk::TextSearchFlags::CASE_INSENSITIVE, None)
            .or_else(|| {
                tab.buf.start_iter().forward_search(
                    &query,
                    gtk::TextSearchFlags::CASE_INSENSITIVE,
                    None,
                )
            });
        let Some((mut start, end)) = found else {
            self.find_entry.add_css_class("error");
            return;
        };
        tab.buf.select_range(&end, &start);
        tab.view.scroll_to_iter(&mut start, 0.15, false, 0.0, 0.0);
    }

    fn replace_one(&self) {
        let Some(tab) = self.current_tab() else {
            return;
        };
        let query = self.find_entry.text();
        if query.is_empty() {
            return;
        }
        if let Some((mut start, mut end)) = tab.buf.selection_bounds()
            && let Some((match_start, match_end)) =
                start.forward_search(&query, gtk::TextSearchFlags::CASE_INSENSITIVE, Some(&end))
            && start == match_start
            && end == match_end
        {
            let replacement = self.replace_entry.text();
            tab.buf.begin_user_action();
            tab.buf.delete(&mut start, &mut end);
            tab.buf.insert(&mut start, &replacement);
            tab.buf.end_user_action();
        }
        self.find_next();
    }

    fn set_find_bar(&self, visible: bool) {
        self.find_bar.set_visible(visible);
        if visible {
            self.find_entry.grab_focus();
            self.find_entry.select_region(0, -1);
        } else if let Some(tab) = self.current_tab() {
            tab.view.grab_focus();
        }
    }

    fn handle_key(self: &Rc<Self>, key: gdk::Key, mods: gdk::ModifierType) -> glib::Propagation {
        if self.pending.borrow().is_some() || self.opening.get() {
            return glib::Propagation::Proceed;
        }
        if key == gdk::Key::Escape && self.find_bar.is_visible() {
            self.set_find_bar(false);
            return glib::Propagation::Stop;
        }
        if !mods.contains(gdk::ModifierType::CONTROL_MASK)
            || mods.intersects(gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK)
        {
            return glib::Propagation::Proceed;
        }
        match key.to_lower() {
            gdk::Key::n | gdk::Key::Cyrillic_te => {
                self.add_tab(None, "");
            }
            gdk::Key::o | gdk::Key::Cyrillic_shcha => self.open_dialog(),
            gdk::Key::s | gdk::Key::Cyrillic_yeru => {
                self.save_current(mods.contains(gdk::ModifierType::SHIFT_MASK));
            }
            gdk::Key::f | gdk::Key::Cyrillic_a => self.set_find_bar(true),
            gdk::Key::w | gdk::Key::Cyrillic_tse => self.request_close(self.current_tab()),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }
}

fn ensure_window(gtk_app: &gtk::Application, slot: &Rc<RefCell<Option<Rc<TextApp>>>>) -> Rc<TextApp> {
    if let Some(existing) = slot.borrow().as_ref() {
        return existing.clone();
    }
    let window = plume::app_window(gtk_app);
    window.add_css_class("pt-win");
    window.set_title(Some("Текстовый редактор — Plume"));
    window.set_default_size(900, 620);

    let header = plume::header_bar();
    let title = plume::label("Редактор Plume", "title");
    title.set_ellipsize(pango::EllipsizeMode::End);
    header.set_title_widget(Some(&title));

    let b_new = plume::icon_button(c"document-new-symbolic", c"Новый документ (Ctrl+N)");
    let b_open = plume::icon_button(c"document-open-symbolic", c"Открыть документ (Ctrl+O)");
    let b_save = gtk::Button::with_label("Сохранить");
    b_save.add_css_class("pt-btn");
    b_save.set_tooltip_text(Some("Сохранить (Ctrl+S)"));
    header.pack_start(&b_new);
    header.pack_start(&b_open);
    header.pack_start(&b_save);

    let find_btn = plume::icon_button(c"edit-find-symbolic", c"Найти и заменить (Ctrl+F)");
    let save_as_btn = plume::icon_button(
        c"document-save-as-symbolic",
        c"Сохранить как… (Ctrl+Shift+S)",
    );
    header.pack_end(&find_btn);
    header.pack_end(&save_as_btn);
    window.set_titlebar(Some(&header));

    let find_bar = gtk::Box::new(Orientation::Horizontal, 8);
    find_bar.add_css_class("pt-findbar");
    find_bar.set_visible(false);
    let find_entry = gtk::Entry::new();
    find_entry.set_width_chars(6);
    find_entry.add_css_class("pt-entry");
    find_entry.set_placeholder_text(Some("Найти"));
    find_entry.set_hexpand(true);
    let replace_entry = gtk::Entry::new();
    replace_entry.set_width_chars(6);
    replace_entry.add_css_class("pt-entry");
    replace_entry.set_placeholder_text(Some("Заменить на"));
    replace_entry.set_hexpand(true);
    let b_find = gtk::Button::with_label("Далее");
    let b_rep = gtk::Button::with_label("Заменить");
    b_find.add_css_class("pt-btn");
    b_rep.add_css_class("pt-btn");
    let hide_find = plume::icon_button(c"window-close-symbolic", c"Закрыть поиск (Esc)");
    find_bar.append(&find_entry);
    find_bar.append(&replace_entry);
    find_bar.append(&b_find);
    find_bar.append(&b_rep);
    find_bar.append(&hide_find);

    let notebook = gtk::Notebook::new();
    notebook.set_vexpand(true);
    notebook.set_scrollable(true);

    let sbar = gtk::Box::new(Orientation::Horizontal, 8);
    sbar.add_css_class("pt-status");
    let status_lbl = gtk::Label::new(Some("Готов"));
    status_lbl.set_xalign(0.0);
    status_lbl.set_ellipsize(pango::EllipsizeMode::Middle);
    sbar.append(&status_lbl);

    let root = gtk::Box::new(Orientation::Vertical, 0);
    root.append(&find_bar);
    root.append(&notebook);
    root.append(&sbar);
    window.set_child(Some(&root));

    let app = Rc::new(TextApp {
        window: window.clone(),
        notebook,
        find_bar,
        find_entry,
        replace_entry,
        status_lbl,
        tabs: RefCell::default(),
        pending: RefCell::default(),
        closing: Cell::new(Closing::None),
        close_index: Cell::new(0),
        pending_gen: Cell::new(0),
        opening: Cell::new(false),
    });

    b_new.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| {
            if app.pending.borrow().is_some() || app.opening.get() {
                return;
            }
            app.add_tab(None, "");
        }
    ));
    b_open.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.open_dialog()
    ));
    b_save.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.save_current(false)
    ));
    find_btn.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.set_find_bar(!app.find_bar.is_visible())
    ));
    hide_find.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.set_find_bar(!app.find_bar.is_visible())
    ));
    save_as_btn.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.save_current(true)
    ));
    b_find.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.find_next()
    ));
    b_rep.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| {
            if app.pending.borrow().is_some() || app.opening.get() {
                return;
            }
            app.replace_one();
        }
    ));
    app.find_entry.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_| app.find_next()
    ));
    app.replace_entry.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_| {
            if app.pending.borrow().is_some() || app.opening.get() {
                return;
            }
            app.replace_one();
        }
    ));
    app.notebook.connect_switch_page(glib::clone!(
        #[weak]
        app,
        move |_, _, _| {
            glib::idle_add_local_once(glib::clone!(
                #[weak]
                app,
                move || app.update_cursor_status()
            ));
        }
    ));
    window.connect_close_request(glib::clone!(
        #[weak]
        app,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_| {
            app.request_close(None);
            glib::Propagation::Stop
        }
    ));

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        app,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, mods| app.handle_key(key, mods)
    ));
    window.add_controller(keys);

    let slot_weak = Rc::downgrade(slot);
    window.connect_destroy(move |_| {
        if let Some(slot) = slot_weak.upgrade() {
            slot.borrow_mut().take();
        }
    });

    slot.replace(Some(app.clone()));
    app
}

fn main() -> glib::ExitCode {
    let gtk_app = gtk::Application::new(
        Some("org.ouvert.plume.text"),
        gio::ApplicationFlags::HANDLES_OPEN,
    );
    let state: Rc<RefCell<Option<Rc<TextApp>>>> = Rc::default();
    gtk_app.connect_activate(glib::clone!(
        #[strong]
        state,
        move |gtk_app| {
            let app = ensure_window(gtk_app, &state);
            if app.tabs.borrow().is_empty() {
                app.add_tab(None, "");
            }
            app.window.present();
        }
    ));
    gtk_app.connect_open(glib::clone!(
        #[strong]
        state,
        move |gtk_app, files, _| {
            let app = ensure_window(gtk_app, &state);
            if app.closing.get() == Closing::Window {
                app.cancel_operation();
            }
            for file in files {
                app.open_file(file);
            }
            if files.is_empty() && app.tabs.borrow().is_empty() {
                app.add_tab(None, "");
            }
            app.window.present();
        }
    ));
    gtk_app.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_titles_reflect_untitled_and_modified_state() {
        assert_eq!(format_tab_title(None, false), "Новый файл");
        assert_eq!(format_tab_title(None, true), "• Новый файл");
        assert_eq!(
            format_tab_title(Some(Path::new("/tmp/notes.txt")), false),
            "notes.txt"
        );
        assert_eq!(
            format_tab_title(Some(Path::new("/tmp/notes.txt")), true),
            "• notes.txt"
        );
    }

    #[test]
    fn status_shortens_home_prefix_without_matching_siblings() {
        let home = Path::new("/home/user");
        assert_eq!(
            format_status(2, 5, Some(Path::new("/home/user/doc.txt")), home),
            "Строка 2, столбец 5  ·  UTF-8  ·  ~/doc.txt"
        );
        assert_eq!(
            format_status(1, 1, Some(Path::new("/home/user2/doc.txt")), home),
            "Строка 1, столбец 1  ·  UTF-8  ·  /home/user2/doc.txt"
        );
        assert_eq!(format_status(1, 1, None, home), "Строка 1, столбец 1  ·  UTF-8");
    }
}
