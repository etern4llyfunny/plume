#![forbid(unsafe_code)]

use gtk::{Orientation, PolicyType, gdk, gio, glib, pango, prelude::*};
use plume::history::{self, ClipItem};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    env,
    ffi::OsStr,
    rc::Rc,
};

fn single_line_preview(text: &str) -> String {
    // The original data remains intact for search and copying.
    let mut chars = text.chars();
    let mut preview: String = chars.by_ref().take(256)
        .map(|ch| match ch {
            '\n' | '\r' | '\t' => ' ',
            other => other,
        })
        .collect();
    if chars.next().is_some() {
        preview.push('…');
    }
    preview
}

fn matches_query(item: &ClipItem, folded_query: Option<&str>) -> bool {
    let Some(query) = folded_query else {
        return true;
    };
    let haystack = if item.is_image {
        "изображение png"
    } else {
        item.data.as_str()
    };
    glib::casefold(haystack).contains(query)
}

struct ClipState {
    window: glib::WeakRef<gtk::ApplicationWindow>,
    card: gtk::Box,
    search: gtk::SearchEntry,
    list: gtk::Box,
    clear: gtk::Button,
    status: gtk::Label,
    first: RefCell<Option<gtk::Button>>,
    confirm: Cell<bool>,
    items: RefCell<Vec<ClipItem>>,
    thumbs: RefCell<HashMap<String, Option<gdk::Texture>>>,
}

impl ClipState {
    fn set_status(&self, text: &str) {
        self.status.set_text(text);
        self.status.set_visible(!text.is_empty());
    }

    fn copy_item(self: &Rc<Self>, item: &ClipItem) {
        let Some(bytes) = history::bytes(item) else {
            self.confirm.set(false);
            self.clear.set_label("Очистить");
            self.clear.remove_css_class("destructive");
            self.set_status("Запись больше недоступна");
            return;
        };
        let mime = if item.is_image {
            "image/png"
        } else {
            "text/plain;charset=utf-8"
        };
        let argv = [OsStr::new("wl-copy"), OsStr::new("--type"), OsStr::new(mime)];
        let Ok(copy) = gio::Subprocess::newv(&argv, gio::SubprocessFlags::STDIN_PIPE) else {
            self.set_status("Для копирования нужен wl-copy");
            return;
        };
        self.card.set_sensitive(false);
        let cancel = gio::Cancellable::new();
        let cancel_timeout = cancel.clone();
        let proc_timeout = copy.clone();
        let timer: std::rc::Rc<std::cell::Cell<Option<glib::SourceId>>> =
            std::rc::Rc::new(std::cell::Cell::new(None));
        let timer_fire = timer.clone();
        timer.set(Some(glib::timeout_add_seconds_local_once(5, move || {
            timer_fire.take();
            cancel_timeout.cancel();
            proc_timeout.force_exit();
        })));
        let timer_done = timer.clone();
        let state = Rc::downgrade(self);
        let process = copy.clone();
        copy.communicate_async(Some(&bytes), Some(&cancel), move |result| {
            if let Some(id) = timer_done.take() {
                id.remove();
            }
            let ok = result.is_ok() && process.is_successful();
            let Some(state) = state.upgrade() else { return };
            let Some(window) = state.window.upgrade() else {
                return;
            };
            if ok {
                window.close();
            } else {
                state.card.set_sensitive(true);
                state.set_status("Не удалось поместить запись в буфер");
            }
        });
    }

    fn remove_items(self: &Rc<Self>, target: Option<&ClipItem>) {
        if !history::remove(target) {
            self.set_status("Не удалось обновить историю");
            return;
        }
        self.items.replace(history::read());
        self.rebuild();
    }

    fn toggle_pin(self: &Rc<Self>, target: &ClipItem) {
        if !history::toggle_pin(target) {
            self.set_status("Не удалось обновить историю");
            return;
        }
        self.items.replace(history::read());
        self.rebuild();
    }

    fn rebuild(self: &Rc<Self>) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        self.first.replace(None);
        self.confirm.set(false);
        self.clear.set_label("Очистить");
        self.clear.remove_css_class("destructive");
        let items = self.items.borrow();
        self.clear.set_visible(!items.is_empty());
        let enabled = history::enabled();
        self.set_status(if enabled {
            ""
        } else {
            "Запись истории отключена"
        });

        let raw_query = self.search.text();
        let folded = (!raw_query.is_empty()).then(|| glib::casefold(raw_query));
        let mut shown = 0;
        for item in items.iter() {
            if !matches_query(item, folded.as_deref()) {
                continue;
            }
            let button = gtk::Button::new();
            button.add_css_class("clip-item");
            if item.pinned {
                button.add_css_class("pinned");
            }
            button.set_hexpand(true);
            let row = gtk::Box::new(Orientation::Horizontal, 12);
            if item.is_image {
                let cached = {
                    let mut cache = self.thumbs.borrow_mut();
                    cache
                        .entry(item.data.clone())
                        .or_insert_with(|| plume::thumbnail_texture(&item.data, 64))
                        .clone()
                };
                let image = match cached {
                    Some(texture) => gtk::Image::from_paintable(Some(&texture)),
                    None => gtk::Image::from_icon_name("image-x-generic-symbolic"),
                };
                image.set_pixel_size(32);
                let label = gtk::Label::new(Some("Изображение PNG"));
                label.set_xalign(0.0);
                row.append(&image);
                row.append(&label);
            } else {
                let icon = gtk::Image::from_icon_name("text-x-generic-symbolic");
                icon.set_pixel_size(16);
                icon.set_size_request(32, -1);
                icon.add_css_class("clip-text-icon");
                row.append(&icon);
                let label = gtk::Label::new(Some(&single_line_preview(&item.data)));
                label.set_xalign(0.0);
                label.set_ellipsize(pango::EllipsizeMode::End);
                label.set_wrap(true);
                label.set_wrap_mode(pango::WrapMode::WordChar);
                label.set_lines(2);
                label.set_max_width_chars(32);
                row.append(&label);
            }
            button.set_child(Some(&row));

            let state = Rc::downgrade(self);
            let item_for_copy = item.clone();
            button.connect_clicked(move |_| {
                if let Some(state) = state.upgrade() {
                    state.copy_item(&item_for_copy);
                }
            });

            let line = gtk::Box::new(Orientation::Horizontal, 4);
            line.append(&button);
            let pin = plume::icon_button(
                c"view-pin-symbolic",
                if item.pinned {
                    c"Открепить запись"
                } else {
                    c"Закрепить запись"
                },
            );
            pin.add_css_class("clip-pin");
            if item.pinned {
                pin.add_css_class("pinned");
            }
            let state_pin = Rc::downgrade(self);
            let item_for_pin = item.clone();
            pin.connect_clicked(move |_| {
                if let Some(state) = state_pin.upgrade() {
                    state.toggle_pin(&item_for_pin);
                }
            });
            pin.set_valign(gtk::Align::Center);
            line.append(&pin);
            let forget = plume::icon_button(c"window-close-symbolic", c"Удалить запись");
            let state = Rc::downgrade(self);
            let item_for_remove = item.clone();
            forget.connect_clicked(move |_| {
                if let Some(state) = state.upgrade() {
                    state.remove_items(Some(&item_for_remove));
                }
            });
            forget.set_valign(gtk::Align::Center);
            line.append(&forget);
            self.list.append(&line);
            if shown == 0 {
                self.first.replace(Some(button));
            }
            shown += 1;
        }
        if shown == 0 {
            let empty = gtk::Label::new(Some(if folded.is_some() {
                "Ничего не найдено"
            } else if enabled {
                "Здесь появятся скопированные тексты и изображения"
            } else {
                "История пуста"
            }));
            empty.set_wrap(true);
            empty.set_justify(gtk::Justification::Center);
            empty.set_max_width_chars(34);
            empty.set_vexpand(true);
            empty.set_valign(gtk::Align::Center);
            empty.add_css_class("clip-muted");
            self.list.append(&empty);
        }
    }
}

fn activate(app: &gtk::Application) {
    if let Some(window) = app.windows().first() {
        window.close();
        return;
    }
    let items = history::read();
    let card = gtk::Box::new(Orientation::Vertical, 12);
    card.add_css_class("clip-card");
    let window = plume::popup(app, &card, c"plume-clip", plume::PopupAnchor::Center);

    let head = gtk::Box::new(Orientation::Horizontal, 8);
    let title = gtk::Label::new(Some("Буфер обмена"));
    title.add_css_class("clip-title");
    title.set_xalign(0.0);
    title.set_hexpand(true);
    let settings = plume::icon_button(c"preferences-system-symbolic", c"Настройки истории");
    settings.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| {
            if plume::start(c"plume-settings", Some(c"--page=privacy")) {
                window.close();
            }
        }
    ));
    let clear = gtk::Button::with_label("Очистить");
    head.append(&title);
    head.append(&settings);
    head.append(&clear);
    card.append(&head);

    let search = gtk::SearchEntry::new();
    search.add_css_class("clip-entry");
    search.set_placeholder_text(Some("Поиск по истории"));
    card.append(&search);

    let status = plume::label("", "plume-muted");
    card.append(&status);

    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    scroll.set_min_content_height(124);
    scroll.set_max_content_height(280);
    scroll.set_propagate_natural_height(true);
    let list = gtk::Box::new(Orientation::Vertical, 4);
    scroll.set_child(Some(&list));
    card.append(&scroll);

    let state = Rc::new(ClipState {
        window: window.downgrade(),
        card,
        search,
        list,
        clear,
        status,
        first: RefCell::default(),
        confirm: Cell::new(false),
        items: RefCell::new(items),
        thumbs: RefCell::new(HashMap::new()),
    });

    state.clear.connect_clicked(glib::clone!(
        #[weak]
        state,
        move |button| {
            if state.confirm.get() {
                state.remove_items(None);
            } else {
                state.confirm.set(true);
                button.set_label("Удалить всё");
                button.add_css_class("destructive");
                state.set_status(if state.items.borrow().iter().any(|it| it.pinned) {
                    "Незакреплённые записи будут удалены"
                } else {
                    "Все записи истории будут удалены"
                });
            }
        }
    ));
    state.search.connect_changed(glib::clone!(
        #[weak]
        state,
        move |_| state.rebuild()
    ));
    state.search.connect_activate(glib::clone!(
        #[weak]
        state,
        move |_| {
            if state.card.is_sensitive()
                && let Some(first) = state.first.borrow().clone()
            {
                first.emit_clicked();
            }
        }
    ));
    state.search.connect_stop_search(glib::clone!(
        #[weak]
        window,
        move |_| window.close()
    ));

    // Keep state alive for the lifetime of the popup window.
    let anchor = state.clone();
    window.connect_destroy(move |_| {
        let _ = &anchor;
    });

    state.rebuild();
    window.set_visible(true);
    state.search.grab_focus();
}

fn main() -> glib::ExitCode {
    let first = env::args_os().nth(1);
    if first.as_deref() == Some(OsStr::new("--store")) {
        return if history::store(false) {
            glib::ExitCode::SUCCESS
        } else {
            glib::ExitCode::FAILURE
        };
    }
    if first.as_deref() == Some(OsStr::new("--store-image")) {
        return if history::store(true) {
            glib::ExitCode::SUCCESS
        } else {
            glib::ExitCode::FAILURE
        };
    }
    let app = gtk::Application::new(Some("org.plume.Clipboard"), gio::ApplicationFlags::empty());
    app.connect_activate(activate);
    app.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_limits_long_text_without_breaking_utf8_or_search() {
        let data = "я".repeat(256);
        assert_eq!(single_line_preview(&data), data);
        let item = ClipItem { is_image: false, data: format!("{data} Конец"), pinned: false };
        assert_eq!(single_line_preview(&item.data), format!("{data}…"));
        assert!(matches_query(&item, Some("конец")));
    }

    #[test]
    fn preview_flattens_whitespace_controls() {
        assert_eq!(single_line_preview("раз\nдва\rтри\tчетыре"), "раз два три четыре");
        assert_eq!(single_line_preview("Привет"), "Привет");
    }

    #[test]
    fn search_matches_text_and_images_case_insensitively() {
        let text = ClipItem {
            is_image: false,
            data: "Привет Мир".into(),
            pinned: false,
        };
        let image = ClipItem {
            is_image: true,
            data: "/tmp/clip.png".into(),
            pinned: false,
        };
        assert!(matches_query(&text, None));
        assert!(matches_query(&text, Some("мир")));
        assert!(!matches_query(&text, Some("png")));
        assert!(matches_query(&image, Some("изображение")));
        assert!(matches_query(&image, Some("png")));
        assert!(!matches_query(&image, Some("clip")));
    }
}
