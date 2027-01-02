#![forbid(unsafe_code)]

use gtk::{Align, ContentFit, Orientation, gdk, gio, glib, pango, prelude::*};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
};

fn is_image_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        ".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".svg", ".tiff", ".tif", ".avif", ".heic",
        ".jxl", ".ico",
    ]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

fn clamp_zoom(zoom: f64, factor: f64) -> f64 {
    if factor == 0.0 {
        1.0
    } else {
        (zoom * factor).clamp(0.01, 32.0)
    }
}

fn rotate_rgba_cw(src: &[u8], width: usize, height: usize, stride: usize) -> Option<Vec<u8>> {
    if width == 0 || height == 0 {
        return None;
    }
    let row_bytes = width.checked_mul(4)?;
    if stride < row_bytes {
        return None;
    }
    let needed_src = (height - 1).checked_mul(stride)?.checked_add(row_bytes)?;
    if src.len() < needed_src {
        return None;
    }
    let new_stride = height.checked_mul(4)?;
    let total = width.checked_mul(new_stride)?;
    let mut dst = vec![0u8; total];
    for y in 0..height {
        for x in 0..width {
            let from = y * stride + x * 4;
            let to = x * new_stride + (height - 1 - y) * 4;
            dst[to..to + 4].copy_from_slice(&src[from..from + 4]);
        }
    }
    Some(dst)
}

fn rotate_texture_cw_async(
    texture: &gdk::Texture,
    on_done: impl FnOnce(Option<gdk::Texture>) + 'static,
) {
    let (Ok(width), Ok(height)) = (
        usize::try_from(texture.width()),
        usize::try_from(texture.height()),
    ) else {
        on_done(None);
        return;
    };
    if width == 0 || height == 0 {
        on_done(None);
        return;
    }
    let (Ok(new_width), Ok(new_height)) = (i32::try_from(height), i32::try_from(width)) else {
        on_done(None);
        return;
    };
    let Some(new_stride) = height.checked_mul(4) else {
        on_done(None);
        return;
    };
    let mut downloader = gdk::TextureDownloader::new(texture);
    downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (bytes, stride) = downloader.download_bytes();
    let raw = bytes.to_vec();
    glib::MainContext::default().spawn_local(async move {
        let rotated = gio::spawn_blocking(move || rotate_rgba_cw(&raw, width, height, stride))
            .await
            .ok()
            .flatten();
        let out = rotated.map(|pixels| {
            gdk::MemoryTexture::new(
                new_width,
                new_height,
                gdk::MemoryFormat::R8g8b8a8,
                &glib::Bytes::from_owned(pixels),
                new_stride,
            )
            .upcast()
        });
        on_done(out);
    });
}

fn view_center(adj: &gtk::Adjustment) -> f64 {
    let upper = adj.upper();
    if upper > 0.0 {
        (adj.value() + adj.page_size() * 0.5) / upper
    } else {
        0.5
    }
}

fn preserve_center(adj: &gtk::Adjustment, center: &Cell<f64>) {
    let target = center.get();
    if target <= 0.0 {
        return;
    }
    adj.set_value(target * adj.upper() - 0.5 * adj.page_size());
    center.set(0.0);
}

fn scan_siblings(path: &Path) -> Vec<PathBuf> {
    let Some(folder) = path.parent() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut keyed: Vec<(glib::FilenameCollationKey, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if name.starts_with('.') || !is_image_name(&name) {
                return None;
            }
            let full = entry.path();
            full.is_file()
                .then(|| (glib::FilenameCollationKey::from(name.as_str()), full))
        })
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    keyed.into_iter().map(|(_, path)| path).collect()
}

fn show_alert(window: &gtk::ApplicationWindow, title: &str, detail: &str) {
    gtk::AlertDialog::builder()
        .message(title)
        .detail(detail)
        .build()
        .show(Some(window));
}

struct ImageApp {
    window: gtk::ApplicationWindow,
    title_lbl: gtk::Label,
    info_lbl: gtk::Label,
    index_lbl: gtk::Label,
    pic: gtk::Picture,
    scroll: gtk::ScrolledWindow,
    empty: gtk::Box,
    prev: gtk::Button,
    next: gtk::Button,
    tools: gtk::Box,
    wall_button: gtk::Button,
    status_bar: gtk::Box,
    generation: Cell<u64>,
    path: RefCell<Option<PathBuf>>,
    center_x: Cell<f64>,
    center_y: Cell<f64>,
    folder_files: RefCell<Vec<PathBuf>>,
    cur_index: Cell<Option<usize>>,
    texture: RefCell<Option<gdk::Texture>>,
    zoom: Cell<f64>,
    fit_mode: Cell<bool>,
    rotating: Cell<bool>,
    pending_rotations: Cell<u8>,
}

impl ImageApp {
    fn render(&self) {
        let texture = self.texture.borrow();
        let loaded = texture.is_some();
        let count = self.folder_files.borrow().len();
        self.empty.set_visible(!loaded);
        self.prev.set_sensitive(count > 1);
        self.next.set_sensitive(count > 1);
        self.tools.set_sensitive(loaded);
        self.wall_button.set_sensitive(loaded);
        self.status_bar
            .set_visible(loaded && !self.window.is_fullscreen());
        let Some(tex) = texture.as_ref() else {
            return;
        };

        let w = tex.width();
        let h = tex.height();
        let fit = self.fit_mode.get();
        let zoom = self.zoom.get();
        self.pic.set_paintable(Some(tex));
        if fit {
            self.pic.set_size_request(-1, -1);
            self.pic.set_halign(Align::Fill);
            self.pic.set_valign(Align::Fill);
        } else {
            self.pic.set_size_request(
                ((w as f64) * zoom).max(1.0) as i32,
                ((h as f64) * zoom).max(1.0) as i32,
            );
            self.pic.set_halign(Align::Center);
            self.pic.set_valign(Align::Center);
        }

        let scale = if fit {
            "По размеру окна".to_owned()
        } else {
            format!("{:.0} %", zoom * 100.0)
        };
        self.info_lbl
            .set_text(&format!("{w} × {h} пикс.  ·  {scale}"));
        let index_text = match self.cur_index.get() {
            Some(index) if count > 1 => format!("{} из {count}", index + 1),
            _ => String::new(),
        };
        self.index_lbl.set_text(&index_text);
    }

    fn load_path(self: &Rc<Self>, path: PathBuf, rescan: bool) {
        self.load_path_at(path, rescan, None);
    }

    fn load_path_at(self: &Rc<Self>, path: PathBuf, rescan: bool, next_index: Option<usize>) {
        if path.as_os_str().is_empty() {
            return;
        }
        let request_id = self.generation.get().wrapping_add(1);
        self.generation.set(request_id);
        self.rotating.set(false);
        self.pending_rotations.set(0);
        self.info_lbl.set_text("Загрузка…");
        self.status_bar.set_visible(!self.window.is_fullscreen());

        let path_str = path.to_string_lossy().into_owned();
        let weak = Rc::downgrade(self);
        plume::load_texture_async(&path_str, move |result| {
            let Some(app) = weak.upgrade() else { return };
            if app.generation.get() != request_id {
                return;
            }
            match result {
                Ok(texture) => {
                    let target = rescan.then(|| path.clone());
                    let apply = move |siblings: Option<Vec<PathBuf>>| {
                        if app.generation.get() != request_id {
                            return;
                        }
                        if let Some(mut list) = siblings {
                            let idx = list.iter().position(|item| item == &path).unwrap_or_else(
                                || {
                                    list.insert(0, path.clone());
                                    0
                                },
                            );
                            app.folder_files.replace(list);
                            app.cur_index.set(Some(idx));
                        } else if let Some(idx) = next_index {
                            app.cur_index.set(Some(idx));
                        }
                        app.texture.replace(Some(texture));
                        app.path.replace(Some(path.clone()));
                        app.fit_mode.set(true);
                        app.zoom.set(1.0);
                        app.center_x.set(0.5);
                        app.center_y.set(0.5);
                        let base = path
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.to_string_lossy().into_owned());
                        app.title_lbl.set_text(&base);
                        app.window.set_title(Some(&base));
                        app.pic
                            .update_property(&[gtk::accessible::Property::Label(&base)]);
                        app.info_lbl.set_tooltip_text(None);
                        app.render();
                    };
                    if let Some(target) = target {
                        glib::spawn_future_local(async move {
                            let list = gio::spawn_blocking(move || scan_siblings(&target))
                                .await
                                .ok();
                            apply(list);
                        });
                    } else {
                        apply(None);
                    }
                }
                Err(error) => {
                    app.render();
                    app.status_bar.set_visible(true);
                    app.info_lbl.set_text("Не удалось открыть изображение");
                    app.info_lbl.set_tooltip_text(Some(error.message()));
                    show_alert(
                        &app.window,
                        "Не удалось открыть изображение",
                        error.message(),
                    );
                }
            }
        });
    }

    fn step(self: &Rc<Self>, delta: isize) {
        let (target, next) = {
            let files = self.folder_files.borrow();
            let Some(current) = self.cur_index.get() else {
                return;
            };
            if files.is_empty() {
                return;
            }
            let n = files.len() as isize;
            let next = (current as isize + delta).rem_euclid(n) as usize;
            (files[next].clone(), next)
        };
        self.load_path_at(target, false, Some(next));
    }

    fn change_zoom(&self, factor: f64) {
        let Some(tex) = self.texture.borrow().clone() else {
            return;
        };
        self.center_x.set(view_center(&self.scroll.hadjustment()));
        self.center_y.set(view_center(&self.scroll.vadjustment()));
        if self.fit_mode.get() {
            let w = tex.width() as f64;
            let h = tex.height() as f64;
            if w > 0.0 && h > 0.0 {
                let fit = (self.pic.width() as f64 / w).min(self.pic.height() as f64 / h);
                if fit > 0.0 && fit.is_finite() {
                    self.zoom.set(fit);
                }
            }
        }
        self.fit_mode.set(false);
        self.zoom.set(clamp_zoom(self.zoom.get(), factor));
        self.render();
    }

    fn zoom_fit(&self) {
        self.fit_mode.set(true);
        self.render();
    }

    fn rotate(self: &Rc<Self>) {
        if self.rotating.get() {
            self.pending_rotations
                .set((self.pending_rotations.get() + 1) % 4);
            return;
        }
        let Some(tex) = self.texture.borrow().clone() else {
            return;
        };
        self.rotating.set(true);
        let expected_gen = self.generation.get();
        let weak = Rc::downgrade(self);
        rotate_texture_cw_async(&tex, move |rotated| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            app.rotating.set(false);
            if app.generation.get() != expected_gen {
                app.pending_rotations.set(0);
                return;
            }
            if let Some(texture) = rotated {
                app.texture.replace(Some(texture));
                app.render();
            }
            let pending = app.pending_rotations.get();
            if pending > 0 {
                app.pending_rotations.set(pending - 1);
                app.rotate();
            }
        });
    }

    fn set_wallpaper(&self) {
        let path = self.path.borrow().clone();
        let Some(path) = path else { return };
        let path_str = path.to_string_lossy().into_owned();
        match plume::set_wallpaper(&path_str) {
            Ok(()) => self.info_lbl.set_text("Фон рабочего стола изменён"),
            Err(error) => show_alert(&self.window, "Не удалось изменить фон", error.message()),
        }
    }

    fn open_dialog(self: &Rc<Self>) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Изображения"));
        filter.add_mime_type("image/*");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder()
            .title("Открыть изображение")
            .filters(&filters)
            .build();
        let weak = Rc::downgrade(self);
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |result| {
            if let Ok(file) = result
                && let Some(path) = file.path()
                && let Some(app) = weak.upgrade()
            {
                app.load_path(path, true);
            }
        });
    }

    fn handle_key(self: &Rc<Self>, key: gdk::Key, mods: gdk::ModifierType) -> glib::Propagation {
        if mods.intersects(gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK) {
            return glib::Propagation::Proceed;
        }
        let key = key.to_lower();
        if mods.contains(gdk::ModifierType::CONTROL_MASK) {
            if matches!(key, gdk::Key::o | gdk::Key::Cyrillic_shcha) {
                self.open_dialog();
                return glib::Propagation::Stop;
            }
            return glib::Propagation::Proceed;
        }
        match key {
            gdk::Key::_1 => self.change_zoom(0.0),
            gdk::Key::F11 => {
                if self.window.is_fullscreen() {
                    self.window.unfullscreen();
                } else {
                    self.window.fullscreen();
                }
            }
            gdk::Key::Escape if self.window.is_fullscreen() => self.window.unfullscreen(),
            gdk::Key::Left => self.step(-1),
            gdk::Key::Right => self.step(1),
            gdk::Key::plus | gdk::Key::equal => self.change_zoom(1.25),
            gdk::Key::minus => self.change_zoom(0.8),
            gdk::Key::_0 | gdk::Key::f | gdk::Key::Cyrillic_a => self.zoom_fit(),
            gdk::Key::r | gdk::Key::Cyrillic_ka => self.rotate(),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }
}

fn ensure_window(gtk_app: &gtk::Application, slot: &Rc<RefCell<Option<Rc<ImageApp>>>>) -> Rc<ImageApp> {
    if let Some(existing) = slot.borrow().as_ref() {
        return existing.clone();
    }
    let window = plume::app_window(gtk_app);
    window.add_css_class("pi-win");
    window.set_title(Some("Просмотр изображений — Plume"));
    window.set_default_size(920, 620);

    let header = plume::header_bar();
    let title_lbl = plume::label("Изображения Plume", "title");
    title_lbl.set_ellipsize(pango::EllipsizeMode::Middle);
    header.set_title_widget(Some(&title_lbl));

    let b_open = plume::icon_button(
        c"document-open-symbolic",
        c"Открыть изображение (Ctrl+O)",
    );
    let prev = plume::icon_button(c"go-previous-symbolic", c"Предыдущее (←)");
    let next = plume::icon_button(c"go-next-symbolic", c"Следующее (→)");
    header.pack_start(&b_open);
    header.pack_start(&prev);
    header.pack_start(&next);

    let tools = gtk::Box::new(Orientation::Horizontal, 3);
    let b_zout = plume::icon_button(c"zoom-out-symbolic", c"Уменьшить (−)");
    let b_zfit = plume::icon_button(c"zoom-fit-best-symbolic", c"По размеру окна (0)");
    let b_zin = plume::icon_button(c"zoom-in-symbolic", c"Увеличить (+)");
    let b_rot = plume::icon_button(c"object-rotate-right-symbolic", c"Повернуть для просмотра (R)");
    tools.append(&b_zout);
    tools.append(&b_zfit);
    tools.append(&b_zin);
    tools.append(&b_rot);
    header.pack_end(&tools);
    window.set_titlebar(Some(&header));

    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_hexpand(true);
    let pic = gtk::Picture::new();
    pic.set_can_shrink(true);
    pic.set_content_fit(ContentFit::Contain);
    pic.set_accessible_role(gtk::AccessibleRole::Img);
    scroll.set_child(Some(&pic));

    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&scroll));
    let empty = gtk::Box::new(Orientation::Vertical, 8);
    empty.set_valign(Align::Center);
    empty.set_halign(Align::Center);
    let illustration = gtk::Image::from_icon_name("image-x-generic-symbolic");
    illustration.set_pixel_size(56);
    illustration.add_css_class("plume-muted");
    let choose = gtk::Button::with_label("Выбрать файл…");
    choose.set_halign(Align::Center);
    choose.add_css_class("pt-primary");
    empty.append(&illustration);
    empty.append(&plume::label("Перетащите изображение в окно", "plume-heading"));
    empty.append(&choose);
    overlay.add_overlay(&empty);

    let status_bar = gtk::Box::new(Orientation::Horizontal, 10);
    status_bar.add_css_class("pi-status");
    let info_lbl = gtk::Label::new(None);
    info_lbl.set_hexpand(true);
    info_lbl.set_ellipsize(pango::EllipsizeMode::End);
    info_lbl.add_css_class("pi-muted");
    info_lbl.set_xalign(0.0);
    let index_lbl = plume::label("", "pi-muted");
    let wall_button = gtk::Button::with_label("Сделать фоном");
    wall_button.set_tooltip_text(Some("Установить исходный файл как фон рабочего стола"));
    wall_button.add_css_class("pi-btn");
    status_bar.append(&info_lbl);
    status_bar.append(&index_lbl);
    status_bar.append(&wall_button);

    let root = gtk::Box::new(Orientation::Vertical, 0);
    root.append(&overlay);
    root.append(&status_bar);
    window.set_child(Some(&root));

    let app = Rc::new(ImageApp {
        window: window.clone(),
        title_lbl,
        info_lbl,
        index_lbl,
        pic,
        scroll,
        empty,
        prev,
        next,
        tools,
        wall_button,
        status_bar,
        generation: Cell::new(0),
        path: RefCell::default(),
        center_x: Cell::new(0.0),
        center_y: Cell::new(0.0),
        folder_files: RefCell::default(),
        cur_index: Cell::new(None),
        texture: RefCell::default(),
        zoom: Cell::new(1.0),
        fit_mode: Cell::new(true),
        rotating: Cell::new(false),
        pending_rotations: Cell::new(0),
    });

    app.scroll.hadjustment().connect_changed(glib::clone!(
        #[weak]
        app,
        move |adj| preserve_center(adj, &app.center_x)
    ));
    app.scroll.vadjustment().connect_changed(glib::clone!(
        #[weak]
        app,
        move |adj| preserve_center(adj, &app.center_y)
    ));

    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
    wheel.connect_scroll(glib::clone!(
        #[weak]
        app,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |controller, _, dy| {
            let mods = controller.current_event_state();
            if !mods.contains(gdk::ModifierType::CONTROL_MASK) || dy == 0.0 {
                return glib::Propagation::Proceed;
            }
            app.change_zoom(if dy < 0.0 { 1.25 } else { 0.8 });
            glib::Propagation::Stop
        }
    ));
    app.scroll.add_controller(wheel);

    let drop = gtk::DropTarget::new(gio::File::static_type(), gdk::DragAction::COPY);
    drop.connect_drop(glib::clone!(
        #[weak]
        app,
        #[upgrade_or]
        false,
        move |_, value, _, _| {
            let Ok(file) = value.get::<gio::File>() else {
                return false;
            };
            let Some(path) = file.path() else {
                return false;
            };
            app.load_path(path, true);
            true
        }
    ));
    overlay.add_controller(drop);

    b_open.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.open_dialog()
    ));
    choose.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.open_dialog()
    ));
    app.prev.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.step(-1)
    ));
    app.next.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.step(1)
    ));
    b_zout.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.change_zoom(0.8)
    ));
    b_zfit.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.zoom_fit()
    ));
    b_zin.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.change_zoom(1.25)
    ));
    b_rot.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.rotate()
    ));
    app.wall_button.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| app.set_wallpaper()
    ));
    window.connect_fullscreened_notify(glib::clone!(
        #[weak]
        app,
        move |_| app.render()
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

    app.render();
    slot.replace(Some(app.clone()));
    app
}

fn main() -> glib::ExitCode {
    let gtk_app = gtk::Application::new(
        Some("org.ouvert.plume.image"),
        gio::ApplicationFlags::HANDLES_OPEN,
    );
    let state: Rc<RefCell<Option<Rc<ImageApp>>>> = Rc::default();
    gtk_app.connect_activate(glib::clone!(
        #[strong]
        state,
        move |gtk_app| {
            let app = ensure_window(gtk_app, &state);
            app.window.present();
        }
    ));
    gtk_app.connect_open(glib::clone!(
        #[strong]
        state,
        move |gtk_app, files, _| {
            let app = ensure_window(gtk_app, &state);
            if files.len() > 1 {
                let paths: Vec<PathBuf> = files.iter().filter_map(FileExt::path).collect();
                if let Some(first) = paths.first().cloned() {
                    app.folder_files.replace(paths);
                    app.cur_index.set(Some(0));
                    app.load_path(first, false);
                }
            } else if let Some(path) = files.first().and_then(FileExt::path) {
                app.load_path(path, true);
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
    fn recognizes_supported_image_extensions() {
        for name in ["a.png", "PHOTO.JPG", "x.jpeg", "w.webp", "g.gif", "b.bmp", "v.svg"] {
            assert!(is_image_name(name), "{name}");
        }
        for name in ["notes.txt", "archive.tar.gz", "png"] {
            assert!(!is_image_name(name), "{name}");
        }
    }

    #[test]
    fn rotates_rgba_buffer_clockwise() {
        // 2x3 image (width=2, height=3) with unique first bytes 1..=6.
        let src = [
            1, 0, 0, 255, 2, 0, 0, 255, // row 0
            3, 0, 0, 255, 4, 0, 0, 255, // row 1
            5, 0, 0, 255, 6, 0, 0, 255, // row 2
        ];
        // After 90° CW: 3x2 image:
        // row 0: 5, 3, 1
        // row 1: 6, 4, 2
        let rotated = rotate_rgba_cw(&src, 2, 3, 8).expect("valid buffer");
        let ids: Vec<u8> = rotated.as_chunks::<4>().0.iter().map(|px| px[0]).collect();
        assert_eq!(ids, [5, 3, 1, 6, 4, 2]);
        assert!(rotate_rgba_cw(&src, 2, 3, 16).is_none());
        assert!(rotate_rgba_cw(&src, 0, 3, 8).is_none());
    }

    #[test]
    fn zoom_resets_and_clamps_to_bounds() {
        assert_eq!(clamp_zoom(3.5, 0.0), 1.0);
        assert_eq!(clamp_zoom(0.01, 0.5), 0.01);
        assert_eq!(clamp_zoom(30.0, 2.0), 32.0);
    }
}
