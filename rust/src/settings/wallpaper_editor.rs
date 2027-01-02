//! Interactive live wallpaper customization dialog (video, GIF/APNG, effects, framing, playlist).

use super::{
    SettingsApp,
    model::clamp_byte,
    widgets::{make_field_header, setting_row},
};
use gtk::{Orientation, PolicyType, gdk, gio, glib, pango, prelude::*};
use plume::wallpaper::{
    EFFECT_PRESETS, FIT_LABELS, FIT_MODES, FPS_LABELS, FPS_VALUES, HWACCEL_LABELS, HWACCEL_MODES,
    LOOP_LABELS, LOOP_MODES, MAX_RES_LABELS, MAX_RES_VALUES, ROTATION_LABELS, ROTATION_VALUES,
    WallpaperConfig, all_supported_globs,
};
use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
    time::Duration,
};

struct EditorState {
    cfg: RefCell<WallpaperConfig>,
    syncing: Cell<bool>,
    save_timer: RefCell<Option<glib::SourceId>>,
    status_lbl: gtk::Label,
    playlist_box: gtk::Box,
    refresh_ui: RefCell<Option<Rc<dyn Fn()>>>,
    on_changed: Box<dyn Fn(&WallpaperConfig)>,
}

impl EditorState {
    fn save_now(&self) {
        if let Some(id) = self.save_timer.borrow_mut().take() {
            id.remove();
        }
        let cfg = self.cfg.borrow().clone();
        match cfg.save() {
            Ok(()) => {
                self.status_lbl.set_text("Изменения применены");
                (self.on_changed)(&cfg);
            }
            Err(err) => {
                self.status_lbl.set_text(&format!("Ошибка сохранения: {err}"));
            }
        }
    }

    fn schedule_save(self: &Rc<Self>, immediate: bool) {
        if self.syncing.get() {
            return;
        }
        if immediate {
            self.save_now();
            return;
        }
        if let Some(id) = self.save_timer.borrow_mut().take() {
            id.remove();
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_millis(150), move || {
            if let Some(st) = weak.upgrade() {
                st.save_timer.borrow_mut().take();
                st.save_now();
            }
        });
        self.save_timer.replace(Some(id));
        self.status_lbl.set_text("Сохранение…");
    }
}

fn make_scale(min: f64, max: f64, step: f64, val: f64, unit: &'static str) -> gtk::Scale {
    let sc = gtk::Scale::with_range(Orientation::Horizontal, min, max, step);
    sc.set_size_request(210, -1);
    sc.set_draw_value(true);
    sc.set_value_pos(gtk::PositionType::Right);
    sc.set_value(val.clamp(min, max));
    sc.set_format_value_func(move |_, v| {
        if (step - 0.05).abs() < 0.001 {
            format!("{v:.2}{unit}")
        } else {
            format!("{v:.0}{unit}")
        }
    });
    sc
}

fn build_wallpaper_filter() -> gio::ListStore {
    let flt_all = gtk::FileFilter::new();
    flt_all.set_name(Some("Все обои (фото, GIF, APNG, видео)"));
    for pat in all_supported_globs() {
        flt_all.add_pattern(&pat);
    }
    let flt_vid = gtk::FileFilter::new();
    flt_vid.set_name(Some("Видео и анимация (MP4, MKV, WebM, MOV, AVI, GIF…)"));
    for ext in plume::wallpaper::VIDEO_EXTS
        .iter()
        .chain(plume::wallpaper::ANIMATED_IMAGE_EXTS.iter())
    {
        flt_vid.add_pattern(&format!("*.{ext}"));
        flt_vid.add_pattern(&format!("*.{}", ext.to_ascii_uppercase()));
    }
    let flt_img = gtk::FileFilter::new();
    flt_img.set_name(Some("Изображения (PNG, JPG, WebP, JXL, AVIF, HEIC…)"));
    for ext in plume::wallpaper::STATIC_IMAGE_EXTS {
        flt_img.add_pattern(&format!("*.{ext}"));
        flt_img.add_pattern(&format!("*.{}", ext.to_ascii_uppercase()));
    }
    let flt_any = gtk::FileFilter::new();
    flt_any.set_name(Some("Все файлы"));
    flt_any.add_pattern("*");
    let store = gio::ListStore::new::<gtk::FileFilter>();
    store.append(&flt_all);
    store.append(&flt_vid);
    store.append(&flt_img);
    store.append(&flt_any);
    store
}

pub fn wallpaper_file_filters() -> gio::ListStore {
    build_wallpaper_filter()
}

fn rebuild_playlist_ui(state: &Rc<EditorState>, parent_win: &gtk::Window) {
    let bx = &state.playlist_box;
    while let Some(child) = bx.first_child() {
        bx.remove(&child);
    }
    let items = state.cfg.borrow().playlist.clone();
    if items.is_empty() {
        let empty = plume::label(
            "Список пуст. Добавь два или более файла (фото, GIF или видео), чтобы включить слайдшоу.",
            "ps-muted",
        );
        empty.set_wrap(true);
        bx.append(&empty);
        return;
    }
    let len = items.len();
    for (idx, item) in items.iter().enumerate() {
        let row = gtk::Box::new(Orientation::Horizontal, 6);
        let name = Path::new(item)
            .file_name()
            .map_or_else(|| item.clone(), |n| n.to_string_lossy().into_owned());
        let lbl = gtk::Label::new(Some(&format!("{}. {name}", idx + 1)));
        lbl.set_xalign(0.0);
        lbl.set_hexpand(true);
        lbl.set_ellipsize(pango::EllipsizeMode::Middle);
        lbl.set_tooltip_text(Some(item));
        row.append(&lbl);

        let use_btn = plume::icon_button(c"media-playback-start-symbolic", c"Поставить сейчас");
        let item_c = item.clone();
        let st_u = Rc::downgrade(state);
        use_btn.connect_clicked(move |_| {
            let Some(st_u) = st_u.upgrade() else { return };
            let st_done = Rc::downgrade(&st_u);
            let path_bg = item_c.clone();
            glib::spawn_future_local(async move {
                let res = gio::spawn_blocking(move || {
                    plume::set_wallpaper(&path_bg).map_err(|e| e.message().to_string())
                })
                .await;
                let Some(st_u) = st_done.upgrade() else { return };
                match res {
                    Ok(Ok(())) => st_u.status_lbl.set_text("Выбран файл из плейлиста"),
                    Ok(Err(err)) => st_u.status_lbl.set_text(&format!("Не удалось поставить: {err}")),
                    Err(_) => st_u.status_lbl.set_text("Не удалось поставить обои"),
                }
            });
        });
        row.append(&use_btn);

        if idx > 0 {
            let up = plume::icon_button(c"go-up-symbolic", c"Выше");
            let st_up = Rc::downgrade(state);
            let pw = parent_win.downgrade();
            up.connect_clicked(move |_| {
                let (Some(st_up), Some(pw)) = (st_up.upgrade(), pw.upgrade()) else { return };
                {
                    let mut cfg = st_up.cfg.borrow_mut();
                    if idx >= cfg.playlist.len() {
                        return;
                    }
                    cfg.playlist.swap(idx, idx - 1);
                }
                st_up.schedule_save(true);
                rebuild_playlist_ui(&st_up, &pw);
            });
            row.append(&up);
        }
        if idx + 1 < len {
            let down = plume::icon_button(c"go-down-symbolic", c"Ниже");
            let st_dn = Rc::downgrade(state);
            let pw = parent_win.downgrade();
            down.connect_clicked(move |_| {
                let (Some(st_dn), Some(pw)) = (st_dn.upgrade(), pw.upgrade()) else { return };
                {
                    let mut cfg = st_dn.cfg.borrow_mut();
                    if idx + 1 >= cfg.playlist.len() {
                        return;
                    }
                    cfg.playlist.swap(idx, idx + 1);
                }
                st_dn.schedule_save(true);
                rebuild_playlist_ui(&st_dn, &pw);
            });
            row.append(&down);
        }
        let del = plume::icon_button(c"user-trash-symbolic", c"Убрать");
        let st_del = Rc::downgrade(state);
        let pw = parent_win.downgrade();
        del.connect_clicked(move |_| {
            let (Some(st_del), Some(pw)) = (st_del.upgrade(), pw.upgrade()) else { return };
            {
                let mut cfg = st_del.cfg.borrow_mut();
                if idx >= cfg.playlist.len() {
                    return;
                }
                cfg.playlist.remove(idx);
            }
            st_del.schedule_save(true);
            rebuild_playlist_ui(&st_del, &pw);
        });
        row.append(&del);
        bx.append(&row);
    }
}

fn color_picker_button(
    dialog_win: &gtk::Window,
    title: &'static str,
    get_hex: Rc<dyn Fn() -> String>,
    set_hex: Rc<dyn Fn(String)>,
) -> gtk::Button {
    let btn = gtk::Button::with_label(&get_hex());
    btn.add_css_class("ps-btn");
    let win_w = dialog_win.downgrade();
    btn.connect_clicked(move |b| {
        let dlg = gtk::ColorDialog::builder()
            .title(title)
            .with_alpha(false)
            .build();
        let cur = gdk::RGBA::parse(get_hex().as_str())
            .unwrap_or_else(|_| gdk::RGBA::new(0.0, 0.0, 0.0, 1.0));
        let b_w = b.downgrade();
        let set_c = set_hex.clone();
        dlg.choose_rgba(
            win_w.upgrade().as_ref(),
            Some(&cur),
            gio::Cancellable::NONE,
            move |res| {
                if let Ok(rgba) = res {
                    let r = clamp_byte(rgba.red() as f64 * 255.0);
                    let g = clamp_byte(rgba.green() as f64 * 255.0);
                    let bl = clamp_byte(rgba.blue() as f64 * 255.0);
                    let hex = format!("#{r:02x}{g:02x}{bl:02x}");
                    if let Some(btn) = b_w.upgrade() {
                        btn.set_label(&hex);
                    }
                    set_c(hex);
                }
            },
        );
    });
    btn
}

fn scrolled_tab() -> (gtk::ScrolledWindow, gtk::Box) {
    let sc = gtk::ScrolledWindow::new();
    sc.set_policy(PolicyType::Never, PolicyType::Automatic);
    sc.set_vexpand(true);
    let inner = gtk::Box::new(Orientation::Vertical, 12);
    inner.add_css_class("ps-page");
    sc.set_child(Some(&inner));
    (sc, inner)
}

pub fn open_wallpaper_editor(app: &Rc<SettingsApp>, on_changed: impl Fn(&WallpaperConfig) + 'static) {
    let Some(parent) = app.window.borrow().clone() else {
        return;
    };
    let dialog = plume::dialog_window(&parent, "Настройка живых обоев", 780, 620);
    dialog.add_css_class("plume-app");
    let win_ref: gtk::Window = dialog.clone().upcast();

    let root = gtk::Box::new(Orientation::Vertical, 0);
    dialog.set_child(Some(&root));

    let tabs_bar = gtk::Box::new(Orientation::Horizontal, 4);
    tabs_bar.add_css_class("ps-modes");
    tabs_bar.set_margin_top(12);
    tabs_bar.set_margin_start(16);
    tabs_bar.set_margin_end(16);
    tabs_bar.set_homogeneous(true);

    let stack = gtk::Stack::new();
    stack.set_vexpand(true);
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(120);

    let mut first_tab: Option<gtk::ToggleButton> = None;
    for (id, label) in [
        ("play", "Воспроизведение"),
        ("frame", "Кадр и позиция"),
        ("fx", "Эффекты и цвет"),
        ("playlist", "Плейлист"),
    ] {
        let tb = gtk::ToggleButton::with_label(label);
        if let Some(ref group) = first_tab {
            tb.set_group(Some(group));
        } else {
            tb.set_active(true);
            first_tab = Some(tb.clone());
        }
        let st_w = stack.downgrade();
        tb.connect_toggled(move |b| {
            if b.is_active()
                && let Some(s) = st_w.upgrade()
            {
                s.set_visible_child_name(id);
            }
        });
        tabs_bar.append(&tb);
    }
    root.append(&tabs_bar);
    root.append(&stack);

    let status_lbl = plume::label("Изменения применяются сразу", "ps-muted");
    status_lbl.set_hexpand(true);
    status_lbl.set_xalign(0.0);
    let playlist_box = gtk::Box::new(Orientation::Vertical, 6);

    let state = Rc::new(EditorState {
        cfg: RefCell::new(WallpaperConfig::load()),
        syncing: Cell::new(false),
        save_timer: RefCell::new(None),
        status_lbl: status_lbl.clone(),
        playlist_box: playlist_box.clone(),
        refresh_ui: RefCell::new(None),
        on_changed: Box::new(on_changed),
    });

    // --- Tab 1: Playback ---
    let (play_sc, play_box) = scrolled_tab();
    let pb_card = gtk::Box::new(Orientation::Vertical, 8);
    pb_card.add_css_class("ps-card");
    pb_card.append(&make_field_header(
        "Воспроизведение",
        Some("Работает для видео (MP4, MKV, WebM, MOV, AVI, WMV, FLV, OGV, TS и др.), GIF и APNG"),
    ));
    let sw_enabled = gtk::Switch::new();
    let sw_paused = gtk::Switch::new();
    let sc_speed = make_scale(0.1, 4.0, 0.05, 1.0, "×");
    let dd_loop = gtk::DropDown::from_strings(LOOP_LABELS);
    let dd_fps = gtk::DropDown::from_strings(FPS_LABELS);
    let dd_res = gtk::DropDown::from_strings(MAX_RES_LABELS);
    let dd_hw = gtk::DropDown::from_strings(HWACCEL_LABELS);
    let sp_start = gtk::SpinButton::with_range(0.0, 86_400.0, 0.5);
    sp_start.set_digits(1);
    let sp_end = gtk::SpinButton::with_range(0.0, 86_400.0, 0.5);
    sp_end.set_digits(1);
    setting_row(&pb_card, "Анимация включена", &sw_enabled);
    setting_row(&pb_card, "Пауза", &sw_paused);
    setting_row(&pb_card, "Скорость", &sc_speed);
    setting_row(&pb_card, "Режим повтора", &dd_loop);
    setting_row(&pb_card, "Ограничение FPS", &dd_fps);
    setting_row(&pb_card, "Макс. разрешение декодирования", &dd_res);
    setting_row(&pb_card, "Аппаратное ускорение", &dd_hw);
    setting_row(&pb_card, "Начало отрезка (с)", &sp_start);
    setting_row(&pb_card, "Конец отрезка (с, 0 — до конца)", &sp_end);
    play_box.append(&pb_card);

    let audio_card = gtk::Box::new(Orientation::Vertical, 8);
    audio_card.add_css_class("ps-card");
    audio_card.append(&make_field_header(
        "Звук видео",
        Some("По умолчанию выключен. Работает через PulseAudio/PipeWire"),
    ));
    let sw_muted = gtk::Switch::new();
    let sc_vol = make_scale(0.0, 100.0, 1.0, 0.0, "%");
    setting_row(&audio_card, "Без звука", &sw_muted);
    setting_row(&audio_card, "Громкость", &sc_vol);
    play_box.append(&audio_card);

    let eco_card = gtk::Box::new(Orientation::Vertical, 8);
    eco_card.add_css_class("ps-card");
    eco_card.append(&make_field_header(
        "Умная пауза",
        Some("Останавливает декодирование для экономии ЦП и батареи"),
    ));
    let sw_bat = gtk::Switch::new();
    let sw_fs = gtk::Switch::new();
    let sw_max = gtk::Switch::new();
    setting_row(&eco_card, "Ставить на паузу при работе от батареи", &sw_bat);
    setting_row(&eco_card, "Пауза при полноэкранном окне", &sw_fs);
    setting_row(&eco_card, "Пауза при развёрнутом окне", &sw_max);
    play_box.append(&eco_card);
    stack.add_named(&play_sc, Some("play"));

    // --- Tab 2: Framing ---
    let (frame_sc, frame_box) = scrolled_tab();
    let fr_card = gtk::Box::new(Orientation::Vertical, 8);
    fr_card.add_css_class("ps-card");
    fr_card.append(&make_field_header(
        "Кадрирование и трансформация",
        Some("Масштаб, смещение и цвет фона применяются мгновенно без перезапуска видео"),
    ));
    let dd_fit = gtk::DropDown::from_strings(FIT_LABELS);
    let sc_scale = make_scale(50.0, 200.0, 1.0, 100.0, "%");
    let sc_ox = make_scale(-50.0, 50.0, 1.0, 0.0, "%");
    let sc_oy = make_scale(-50.0, 50.0, 1.0, 0.0, "%");
    let dd_rot = gtk::DropDown::from_strings(ROTATION_LABELS);
    let sw_fh = gtk::Switch::new();
    let sw_fv = gtk::Switch::new();
    let bg_btn = color_picker_button(
        &win_ref,
        "Цвет фона и полей",
        {
            let st = state.clone();
            Rc::new(move || st.cfg.borrow().bg_color.clone())
        },
        {
            let st = state.clone();
            Rc::new(move |hex| {
                st.cfg.borrow_mut().bg_color = hex;
                st.schedule_save(true);
            })
        },
    );
    setting_row(&fr_card, "Заполнение экрана", &dd_fit);
    setting_row(&fr_card, "Масштаб", &sc_scale);
    setting_row(&fr_card, "Смещение по горизонтали", &sc_ox);
    setting_row(&fr_card, "Смещение по вертикали", &sc_oy);
    setting_row(&fr_card, "Поворот", &dd_rot);
    setting_row(&fr_card, "Отразить по горизонтали", &sw_fh);
    setting_row(&fr_card, "Отразить по вертикали", &sw_fv);
    setting_row(&fr_card, "Цвет фона / полей", &bg_btn);
    frame_box.append(&fr_card);
    stack.add_named(&frame_sc, Some("frame"));

    // --- Tab 3: Effects & Color ---
    let (fx_sc, fx_box) = scrolled_tab();
    let preset_card = gtk::Box::new(Orientation::Vertical, 8);
    preset_card.add_css_class("ps-card");
    preset_card.append(&make_field_header("Пресеты эффектов", None));
    let presets_flow = gtk::FlowBox::new();
    presets_flow.set_selection_mode(gtk::SelectionMode::None);
    presets_flow.set_row_spacing(6);
    presets_flow.set_column_spacing(6);
    for (pid, pname) in EFFECT_PRESETS {
        let btn = gtk::Button::with_label(pname);
        btn.add_css_class("ps-btn");
        let st_p = state.clone();
        btn.connect_clicked(move |_| {
            st_p.cfg.borrow_mut().apply_effect_preset(pid);
            if let Some(ref f) = *st_p.refresh_ui.borrow() {
                f();
            }
            st_p.schedule_save(true);
        });
        presets_flow.append(&btn);
    }
    preset_card.append(&presets_flow);
    fx_box.append(&preset_card);

    let fx_card = gtk::Box::new(Orientation::Vertical, 8);
    fx_card.add_css_class("ps-card");
    fx_card.append(&make_field_header(
        "Цветокоррекция и эффекты",
        Some("Затемнение и тонировка работают без нагрузки на ЦП"),
    ));
    let sc_bright = make_scale(-100.0, 100.0, 1.0, 0.0, "");
    let sc_contrast = make_scale(-100.0, 100.0, 1.0, 0.0, "");
    let sc_sat = make_scale(-100.0, 100.0, 1.0, 0.0, "");
    let sc_gamma = make_scale(50.0, 200.0, 1.0, 100.0, "%");
    let sc_hue = make_scale(-180.0, 180.0, 1.0, 0.0, "°");
    let sc_blur = make_scale(0.0, 40.0, 1.0, 0.0, " px");
    let sc_sharp = make_scale(0.0, 100.0, 1.0, 0.0, "%");
    let sc_vig = make_scale(0.0, 100.0, 1.0, 0.0, "%");
    let sc_dim = make_scale(0.0, 90.0, 1.0, 0.0, "%");
    let sc_tint_op = make_scale(0.0, 80.0, 1.0, 0.0, "%");
    let tint_box = gtk::Box::new(Orientation::Horizontal, 6);
    let tint_btn = color_picker_button(
        &win_ref,
        "Цвет тонировки",
        {
            let st = state.clone();
            Rc::new(move || st.cfg.borrow().tint_color.clone())
        },
        {
            let st = state.clone();
            Rc::new(move |hex| {
                st.cfg.borrow_mut().tint_color = hex;
                st.schedule_save(true);
            })
        },
    );
    let tint_accent_btn = gtk::Button::with_label("Акцент темы");
    tint_accent_btn.add_css_class("ps-btn");
    {
        let st = state.clone();
        let app_w = Rc::downgrade(app);
        let tb = tint_btn.clone();
        tint_accent_btn.connect_clicked(move |_| {
            if let Some(a) = app_w.upgrade() {
                let hex = a.accent.borrow().clone();
                st.cfg.borrow_mut().tint_color = hex.clone();
                tb.set_label(&hex);
                st.schedule_save(true);
            }
        });
    }
    tint_box.append(&tint_btn);
    tint_box.append(&tint_accent_btn);

    let sw_gray = gtk::Switch::new();
    let sw_sepia = gtk::Switch::new();
    let sw_invert = gtk::Switch::new();

    setting_row(&fx_card, "Яркость", &sc_bright);
    setting_row(&fx_card, "Контраст", &sc_contrast);
    setting_row(&fx_card, "Насыщенность", &sc_sat);
    setting_row(&fx_card, "Гамма", &sc_gamma);
    setting_row(&fx_card, "Сдвиг оттенка (Hue)", &sc_hue);
    setting_row(&fx_card, "Размытие (Blur)", &sc_blur);
    setting_row(&fx_card, "Резкость", &sc_sharp);
    setting_row(&fx_card, "Виньетка", &sc_vig);
    setting_row(&fx_card, "Затемнение", &sc_dim);
    setting_row(&fx_card, "Прозрачность тонировки", &sc_tint_op);
    setting_row(&fx_card, "Цвет тонировки", &tint_box);
    setting_row(&fx_card, "Чёрно-белое", &sw_gray);
    setting_row(&fx_card, "Сепия", &sw_sepia);
    setting_row(&fx_card, "Инверсия цветов", &sw_invert);
    fx_box.append(&fx_card);
    stack.add_named(&fx_sc, Some("fx"));

    // --- Tab 4: Playlist ---
    let (pl_sc, pl_outer) = scrolled_tab();
    let pl_card = gtk::Box::new(Orientation::Vertical, 8);
    pl_card.add_css_class("ps-card");
    pl_card.append(&make_field_header(
        "Плейлист / слайдшоу",
        Some("Чередует выбранные фото, GIF и видео по таймеру"),
    ));
    let sw_pl_en = gtk::Switch::new();
    let sp_pl_int = gtk::SpinButton::with_range(10.0, 3600.0, 10.0);
    let sw_pl_shuf = gtk::Switch::new();
    setting_row(&pl_card, "Включить плейлист", &sw_pl_en);
    setting_row(&pl_card, "Интервал смены (с)", &sp_pl_int);
    setting_row(&pl_card, "Случайный порядок", &sw_pl_shuf);
    let pl_btns = gtk::Box::new(Orientation::Horizontal, 8);
    let add_btn = gtk::Button::with_label("Добавить файлы…");
    add_btn.add_css_class("ps-btn-primary");
    {
        let st_a = state.clone();
        let pw = win_ref.clone();
        add_btn.connect_clicked(move |_| {
            let dlg = gtk::FileDialog::builder().title("Добавить обои в плейлист").build();
            dlg.set_filters(Some(&build_wallpaper_filter()));
            let st_cb = Rc::downgrade(&st_a);
            let pw_cb = pw.downgrade();
            dlg.open_multiple(Some(&pw), gio::Cancellable::NONE, move |res| {
                let (Some(st_cb), Some(pw_cb)) = (st_cb.upgrade(), pw_cb.upgrade()) else {
                    return;
                };
                if let Ok(list) = res {
                    let mut rejected = 0usize;
                    let mut cfg = st_cb.cfg.borrow_mut();
                    for i in 0..list.n_items() {
                        if let Some(file) = list.item(i).and_downcast::<gio::File>()
                            && let Some(path) = file.path()
                        {
                            let Some(s) = path.to_str() else {
                                rejected += 1;
                                continue;
                            };
                            if s.contains(['\n', '\r', '\0']) {
                                rejected += 1;
                                continue;
                            }
                            if !cfg.playlist.iter().any(|existing| existing == s) {
                                cfg.playlist.push(s.to_owned());
                            }
                        }
                    }
                    drop(cfg);
                    st_cb.schedule_save(true);
                    rebuild_playlist_ui(&st_cb, &pw_cb);
                    if rejected > 0 {
                        st_cb
                            .status_lbl
                            .set_text("Некоторые файлы пропущены из-за недопустимых символов в имени");
                    }
                }
            });
        });
    }
    let clear_pl = gtk::Button::with_label("Очистить список");
    clear_pl.add_css_class("ps-btn");
    {
        let st_c = state.clone();
        let pw = win_ref.clone();
        clear_pl.connect_clicked(move |_| {
            st_c.cfg.borrow_mut().playlist.clear();
            st_c.schedule_save(true);
            rebuild_playlist_ui(&st_c, &pw);
        });
    }
    pl_btns.append(&add_btn);
    pl_btns.append(&clear_pl);
    pl_card.append(&pl_btns);
    pl_card.append(&gtk::Separator::new(Orientation::Horizontal));
    pl_card.append(&playlist_box);
    pl_outer.append(&pl_card);
    stack.add_named(&pl_sc, Some("playlist"));

    // --- Footer ---
    let footer = gtk::Box::new(Orientation::Horizontal, 8);
    footer.set_margin_top(8);
    footer.set_margin_bottom(12);
    footer.set_margin_start(16);
    footer.set_margin_end(16);
    let reset_all = gtk::Button::with_label("Сбросить всё");
    reset_all.add_css_class("ps-btn");
    let close_btn = gtk::Button::with_label("Закрыть");
    close_btn.add_css_class("ps-btn-primary");
    footer.append(&status_lbl);
    footer.append(&reset_all);
    footer.append(&close_btn);
    root.append(&gtk::Separator::new(Orientation::Horizontal));
    root.append(&footer);

    // --- Sync controls from state ---
    let sync_fn: Rc<dyn Fn()> = {
        let st = Rc::downgrade(&state);
        let pw = win_ref.downgrade();
        let sw_enabled = sw_enabled.clone();
        let sw_paused = sw_paused.clone();
        let sc_speed = sc_speed.clone();
        let dd_loop = dd_loop.clone();
        let dd_fps = dd_fps.clone();
        let dd_res = dd_res.clone();
        let dd_hw = dd_hw.clone();
        let sp_start = sp_start.clone();
        let sp_end = sp_end.clone();
        let sw_muted = sw_muted.clone();
        let sc_vol = sc_vol.clone();
        let sw_bat = sw_bat.clone();
        let sw_fs = sw_fs.clone();
        let sw_max = sw_max.clone();
        let dd_fit = dd_fit.clone();
        let sc_scale = sc_scale.clone();
        let sc_ox = sc_ox.clone();
        let sc_oy = sc_oy.clone();
        let dd_rot = dd_rot.clone();
        let sw_fh = sw_fh.clone();
        let sw_fv = sw_fv.clone();
        let bg_btn = bg_btn.clone();
        let sc_bright = sc_bright.clone();
        let sc_contrast = sc_contrast.clone();
        let sc_sat = sc_sat.clone();
        let sc_gamma = sc_gamma.clone();
        let sc_hue = sc_hue.clone();
        let sc_blur = sc_blur.clone();
        let sc_sharp = sc_sharp.clone();
        let sc_vig = sc_vig.clone();
        let sc_dim = sc_dim.clone();
        let sc_tint_op = sc_tint_op.clone();
        let tint_btn = tint_btn.clone();
        let sw_gray = sw_gray.clone();
        let sw_sepia = sw_sepia.clone();
        let sw_invert = sw_invert.clone();
        let sw_pl_en = sw_pl_en.clone();
        let sp_pl_int = sp_pl_int.clone();
        let sw_pl_shuf = sw_pl_shuf.clone();
        Rc::new(move || {
            let (Some(st), Some(pw)) = (st.upgrade(), pw.upgrade()) else {
                return;
            };
            st.syncing.set(true);
            let c = st.cfg.borrow();
            sw_enabled.set_active(c.enabled);
            sw_paused.set_active(c.paused);
            sc_speed.set_value(c.speed);
            dd_loop.set_selected(LOOP_MODES.iter().position(|v| *v == c.loop_mode).unwrap_or(0) as u32);
            dd_fps.set_selected(FPS_VALUES.iter().position(|v| *v == c.fps_limit).unwrap_or(4) as u32);
            dd_res.set_selected(MAX_RES_VALUES.iter().position(|v| *v == c.max_resolution).unwrap_or(1) as u32);
            dd_hw.set_selected(HWACCEL_MODES.iter().position(|v| *v == c.hwaccel).unwrap_or(0) as u32);
            sp_start.set_value(c.start_offset_secs);
            sp_end.set_value(c.end_offset_secs);
            sw_muted.set_active(c.muted);
            sc_vol.set_value(c.volume as f64);
            sw_bat.set_active(c.pause_on_battery);
            sw_fs.set_active(c.pause_on_fullscreen);
            sw_max.set_active(c.pause_on_maximized);
            dd_fit.set_selected(FIT_MODES.iter().position(|v| *v == c.fit).unwrap_or(0) as u32);
            sc_scale.set_value(c.scale_pct as f64);
            sc_ox.set_value(c.offset_x as f64);
            sc_oy.set_value(c.offset_y as f64);
            dd_rot.set_selected(ROTATION_VALUES.iter().position(|v| *v == c.rotation).unwrap_or(0) as u32);
            sw_fh.set_active(c.flip_h);
            sw_fv.set_active(c.flip_v);
            bg_btn.set_label(&c.bg_color);
            sc_bright.set_value(c.brightness as f64);
            sc_contrast.set_value(c.contrast as f64);
            sc_sat.set_value(c.saturation as f64);
            sc_gamma.set_value(c.gamma as f64);
            sc_hue.set_value(c.hue as f64);
            sc_blur.set_value(c.blur as f64);
            sc_sharp.set_value(c.sharpen as f64);
            sc_vig.set_value(c.vignette as f64);
            sc_dim.set_value(c.dim_opacity as f64);
            sc_tint_op.set_value(c.tint_opacity as f64);
            tint_btn.set_label(&c.tint_color);
            sw_gray.set_active(c.grayscale);
            sw_sepia.set_active(c.sepia);
            sw_invert.set_active(c.invert);
            sw_pl_en.set_active(c.playlist_enabled);
            sp_pl_int.set_value(c.playlist_interval_secs as f64);
            sw_pl_shuf.set_active(c.playlist_shuffle);
            drop(c);
            rebuild_playlist_ui(&st, &pw);
            st.syncing.set(false);
        })
    };
    state.refresh_ui.replace(Some(sync_fn.clone()));
    sync_fn();

    // --- Wire signals ---
    macro_rules! bind_switch {
        ($sw:expr, $field:ident) => {{
            let st = state.clone();
            $sw.connect_active_notify(move |s| {
                if st.syncing.get() { return; }
                st.cfg.borrow_mut().$field = s.is_active();
                st.schedule_save(true);
            });
        }};
    }
    macro_rules! bind_scale_i64 {
        ($sc:expr, $field:ident) => {{
            let st = state.clone();
            $sc.connect_value_changed(move |s| {
                if st.syncing.get() { return; }
                st.cfg.borrow_mut().$field = s.value().round() as i64;
                st.schedule_save(false);
            });
        }};
    }

    bind_switch!(sw_enabled, enabled);
    bind_switch!(sw_paused, paused);
    bind_switch!(sw_muted, muted);
    bind_switch!(sw_bat, pause_on_battery);
    bind_switch!(sw_fs, pause_on_fullscreen);
    bind_switch!(sw_max, pause_on_maximized);
    bind_switch!(sw_fh, flip_h);
    bind_switch!(sw_fv, flip_v);
    bind_switch!(sw_gray, grayscale);
    bind_switch!(sw_sepia, sepia);
    bind_switch!(sw_invert, invert);
    bind_switch!(sw_pl_en, playlist_enabled);
    bind_switch!(sw_pl_shuf, playlist_shuffle);

    {
        let st = state.clone();
        sc_speed.connect_value_changed(move |s| {
            if st.syncing.get() { return; }
            st.cfg.borrow_mut().speed = (s.value() * 20.0).round() / 20.0;
            st.schedule_save(false);
        });
    }
    bind_scale_i64!(sc_vol, volume);
    bind_scale_i64!(sc_scale, scale_pct);
    bind_scale_i64!(sc_ox, offset_x);
    bind_scale_i64!(sc_oy, offset_y);
    bind_scale_i64!(sc_bright, brightness);
    bind_scale_i64!(sc_contrast, contrast);
    bind_scale_i64!(sc_sat, saturation);
    bind_scale_i64!(sc_gamma, gamma);
    bind_scale_i64!(sc_hue, hue);
    bind_scale_i64!(sc_blur, blur);
    bind_scale_i64!(sc_sharp, sharpen);
    bind_scale_i64!(sc_vig, vignette);
    bind_scale_i64!(sc_dim, dim_opacity);
    bind_scale_i64!(sc_tint_op, tint_opacity);

    {
        let st = state.clone();
        dd_loop.connect_selected_notify(move |d| {
            if st.syncing.get() { return; }
            if let Some(v) = LOOP_MODES.get(d.selected() as usize) {
                st.cfg.borrow_mut().loop_mode = (*v).to_owned();
                st.schedule_save(true);
            }
        });
    }
    {
        let st = state.clone();
        dd_fps.connect_selected_notify(move |d| {
            if st.syncing.get() { return; }
            if let Some(v) = FPS_VALUES.get(d.selected() as usize) {
                st.cfg.borrow_mut().fps_limit = *v;
                st.schedule_save(true);
            }
        });
    }
    {
        let st = state.clone();
        dd_res.connect_selected_notify(move |d| {
            if st.syncing.get() { return; }
            if let Some(v) = MAX_RES_VALUES.get(d.selected() as usize) {
                st.cfg.borrow_mut().max_resolution = *v;
                st.schedule_save(true);
            }
        });
    }
    {
        let st = state.clone();
        dd_hw.connect_selected_notify(move |d| {
            if st.syncing.get() { return; }
            if let Some(v) = HWACCEL_MODES.get(d.selected() as usize) {
                st.cfg.borrow_mut().hwaccel = (*v).to_owned();
                st.schedule_save(true);
            }
        });
    }
    {
        let st = state.clone();
        dd_fit.connect_selected_notify(move |d| {
            if st.syncing.get() { return; }
            if let Some(v) = FIT_MODES.get(d.selected() as usize) {
                st.cfg.borrow_mut().fit = (*v).to_owned();
                st.schedule_save(true);
            }
        });
    }
    {
        let st = state.clone();
        dd_rot.connect_selected_notify(move |d| {
            if st.syncing.get() { return; }
            if let Some(v) = ROTATION_VALUES.get(d.selected() as usize) {
                st.cfg.borrow_mut().rotation = *v;
                st.schedule_save(true);
            }
        });
    }
    {
        let st = state.clone();
        let sp_end_w = sp_end.downgrade();
        sp_start.connect_value_changed(move |s| {
            if st.syncing.get() { return; }
            let start = s.value().clamp(0.0, 86_400.0);
            let mut end = st.cfg.borrow().end_offset_secs;
            if end > 0.0 && end <= start {
                end = 0.0;
                if let Some(se) = sp_end_w.upgrade() {
                    st.syncing.set(true);
                    se.set_value(0.0);
                    st.syncing.set(false);
                }
            }
            let mut cfg = st.cfg.borrow_mut();
            cfg.start_offset_secs = start;
            cfg.end_offset_secs = end;
            drop(cfg);
            st.schedule_save(false);
        });
    }
    {
        let st = state.clone();
        sp_end.connect_value_changed(move |s| {
            if st.syncing.get() { return; }
            let start = st.cfg.borrow().start_offset_secs;
            let prev = st.cfg.borrow().end_offset_secs;
            let raw = s.value().clamp(0.0, 86_400.0);
            let end = if raw > 0.0 && raw <= start {
                if prev <= 0.0 {
                    (start + 1.0).min(86_400.0)
                } else {
                    0.0
                }
            } else {
                raw
            };
            if (end - raw).abs() > f64::EPSILON {
                st.syncing.set(true);
                s.set_value(end);
                st.syncing.set(false);
            }
            st.cfg.borrow_mut().end_offset_secs = end;
            st.schedule_save(false);
        });
    }
    {
        let st = state.clone();
        sp_pl_int.connect_value_changed(move |s| {
            if st.syncing.get() { return; }
            st.cfg.borrow_mut().playlist_interval_secs = s.value().round() as i64;
            st.schedule_save(false);
        });
    }

    reset_all.connect_clicked({
        let st = state.clone();
        move |_| {
            let playlist = st.cfg.borrow().playlist.clone();
            let fresh = WallpaperConfig {
                playlist,
                ..Default::default()
            };
            st.cfg.replace(fresh);
            if let Some(ref f) = *st.refresh_ui.borrow() {
                f();
            }
            st.schedule_save(true);
        }
    });
    close_btn.connect_clicked({
        let d = dialog.downgrade();
        move |_| {
            if let Some(dlg) = d.upgrade() {
                dlg.close();
            }
        }
    });
    dialog.connect_close_request({
        let st = state.clone();
        move |_| {
            if st.save_timer.borrow().is_some() {
                st.save_now();
            }
            glib::Propagation::Proceed
        }
    });
    dialog.connect_destroy(move |_| {
        state.refresh_ui.borrow_mut().take();
        if state.save_timer.borrow().is_some() {
            state.save_now();
        }
        while let Some(child) = state.playlist_box.first_child() {
            state.playlist_box.remove(&child);
        }
    });

    dialog.present();
}
