use super::{
    SettingsApp,
    model::{
        ACCENT_NAMES, ACCENT_PRESETS, BUILTIN_PROFILES, WALLPAPER_FILES, WALLPAPER_TITLES,
        clamp_byte, config_dir, load_theme_state, parse_panel_number, parse_profile_ini,
        themes_dir,
    },
    shape_editor,
    widgets::{
        format_units_scale, make_field_header, make_section_title, setting_row, settings_page,
        show_error, wall_preview,
    },
};
use gtk::{Align, Orientation, gdk, gdk_pixbuf, gio, glib, pango, prelude::*};
use plume::runtime::{
    PANEL_LOGO_IDS, PANEL_LOGO_LABELS, builtin_raster_logo_path, normalize_panel_logo,
    normalize_window_shape, render_logo_svg, valid_custom_logo_path, valid_shape_mask_path,
};
use std::{ffi::CString, fs, path::Path, rc::Rc, time::Duration};

fn current_panel_logo(app: &SettingsApp) -> &'static str {
    let idx = app
        .panel_logo
        .borrow()
        .as_ref()
        .map_or(0, |d| d.selected() as usize);
    PANEL_LOGO_IDS.get(idx).copied().unwrap_or(PANEL_LOGO_IDS[0])
}

pub fn update_logo_preview(app: &SettingsApp) {
    let style = current_panel_logo(app);
    if let Some(row) = app.panel_logo_custom_row.borrow().as_ref() {
        row.set_visible(style == "custom");
    }
    if let Some(lbl) = app.panel_logo_file_label.borrow().as_ref() {
        let name = app
            .panel_logo_file
            .borrow()
            .as_deref()
            .and_then(|p| Path::new(p).file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Файл не выбран".to_owned());
        lbl.set_text(&name);
    }
    let Some(preview) = app.panel_logo_preview.borrow().clone() else {
        return;
    };
    if style == "custom" {
        if let Some(path) = app.panel_logo_file.borrow().clone()
            && let Some(tex) = plume::thumbnail_texture(&path, 48)
        {
            preview.set_paintable(Some(&tex));
        } else {
            preview.set_icon_name(Some("image-x-generic-symbolic"));
        }
        return;
    }
    if let Some(path) = builtin_raster_logo_path(style)
        && let Some(tex) = plume::thumbnail_texture(&path.to_string_lossy(), 48)
    {
        preview.set_paintable(Some(&tex));
        return;
    }
    let mode = app.mode.borrow().clone();
    let logo_mode = if mode == "light"
        || (mode == "custom" && plume::palette::is_light_tint(&app.tint.borrow()))
    {
        "light"
    } else {
        mode.as_str()
    };
    if let Some(svg) = render_logo_svg(style, logo_mode)
        && let Some(tex) = plume::svg_texture(&svg, 48)
    {
        preview.set_paintable(Some(&tex));
    }
}

fn apply_panel_logo_pref(app: &SettingsApp, logo: &str, logo_file: Option<&str>) {
    let normalized = normalize_panel_logo(Some(logo));
    let valid_file = valid_custom_logo_path(logo_file);
    let effective = if normalized == "custom" && valid_file.is_none() {
        "mono"
    } else {
        normalized
    };
    let was_dirty = app
        .apply_panel
        .borrow()
        .as_ref()
        .is_some_and(|b| b.is_sensitive());
    let prev_status = app
        .panel_status_label
        .borrow()
        .as_ref()
        .map(|l| l.text().to_string());
    if let Some(ref path) = valid_file {
        app.panel_logo_file
            .replace(Some(path.to_string_lossy().into_owned()));
    }
    if let Some(dropdown) = app.panel_logo.borrow().as_ref()
        && let Some(idx) = PANEL_LOGO_IDS.iter().position(|id| *id == effective)
    {
        dropdown.set_selected(idx as u32);
    }
    update_logo_preview(app);
    if !was_dirty {
        if let Some(btn) = app.apply_panel.borrow().as_ref() {
            btn.set_sensitive(false);
        }
        if let (Some(lbl), Some(text)) = (app.panel_status_label.borrow().as_ref(), prev_status) {
            lbl.set_text(&text);
        }
    }
    if let Ok(val) = CString::new(effective)
        && plume::set_pref(c"panel.ini", c"logo", &val).is_err()
    {
        show_error(app, "Не удалось обновить логотип панели");
        return;
    }
    if let Some(path) = valid_file
        && let Ok(val) = CString::new(path.to_string_lossy().as_ref())
        && plume::set_pref(c"panel.ini", c"logo_file", &val).is_err()
    {
        show_error(app, "Не удалось сохранить файл логотипа панели");
    }
}

pub fn is_effective_light(app: &SettingsApp) -> bool {
    let mode = app.mode.borrow();
    mode.as_str() == "light"
        || (mode.as_str() == "custom" && plume::palette::is_light_tint(&app.tint.borrow()))
}

pub fn apply_window_css(app: &SettingsApp) {
    let mode = app.mode.borrow().clone();
    if let (Some(btn_dark), Some(btn_light), Some(btn_purple), Some(btn_custom)) = (
        app.btn_dark.borrow().as_ref(),
        app.btn_light.borrow().as_ref(),
        app.btn_purple.borrow().as_ref(),
        app.btn_custom.borrow().as_ref(),
    ) {
        match mode.as_str() {
            "light" => btn_light.set_active(true),
            "purple" => btn_purple.set_active(true),
            "custom" => btn_custom.set_active(true),
            _ => btn_dark.set_active(true),
        }
    }
    if let Some(row) = app.tint_row.borrow().as_ref() {
        row.set_visible(mode == "custom");
    }
    if let Some(provider) = app.tint_css.borrow().as_ref() {
        let tint = app.tint.borrow();
        provider.load_from_string(&format!("button.ps-tint-btn {{ background: {tint}; }}"));
    }
    if let Some(btn) = app.tint_btn.borrow().as_ref() {
        let tint = app.tint.borrow();
        btn.set_tooltip_text(Some(&format!("Основной цвет темы: {tint}")));
    }
    let accent = app.accent.borrow().clone();
    let mut custom = true;
    for (i, swatch_slot) in app.swatch_btns.borrow().iter().enumerate() {
        let Some(swatch) = swatch_slot.as_ref() else {
            continue;
        };
        let active = accent.eq_ignore_ascii_case(ACCENT_PRESETS[i]);
        if active {
            custom = false;
            swatch.add_css_class("ps-swatch-active");
        } else {
            swatch.remove_css_class("ps-swatch-active");
        }
        if let Some(child) = swatch.child() {
            child.set_opacity(if active { 1.0 } else { 0.0 });
        }
        swatch.update_state(&[gtk::accessible::State::Pressed(if active {
            gtk::AccessibleTristate::True
        } else {
            gtk::AccessibleTristate::False
        })]);
    }
    if let Some(custom_swatch) = app.custom_swatch.borrow().as_ref() {
        if custom {
            custom_swatch.add_css_class("ps-swatch-active");
        } else {
            custom_swatch.remove_css_class("ps-swatch-active");
        }
    }
    let cur_style = app.style.borrow().clone();
    app.style_loading.set(true);
    for (idx, btn) in app.style_cards.borrow().iter().enumerate() {
        if let Some(spec) = plume::style::STYLES.get(idx) {
            btn.set_active(spec.id == cur_style);
        }
    }
    if let Some(row) = app.dynamic_wall_row.borrow().as_ref() {
        row.set_visible(plume::style::style_spec(&cur_style).dynamic_from_wallpaper);
    }
    if let Some(sw) = app.dynamic_wall_switch.borrow().as_ref() {
        sw.set_active(app.dynamic_wallpaper.get());
    }
    app.style_loading.set(false);
    for area in app.style_previews.borrow().iter() {
        area.queue_draw();
    }
    update_logo_preview(app);
    refresh_window_mask_preview(app, None);
    super::system::refresh_about_logo(app);
}

fn current_window_shape(app: &SettingsApp) -> &'static str {
    if app
        .win_shape_sharp
        .borrow()
        .as_ref()
        .is_some_and(gtk::ToggleButton::is_active)
    {
        "sharp"
    } else if app
        .win_shape_custom
        .borrow()
        .as_ref()
        .is_some_and(gtk::ToggleButton::is_active)
    {
        "custom"
    } else {
        "rounded"
    }
}

fn update_window_shape_rows(app: &SettingsApp) {
    let shape = current_window_shape(app);
    if let Some(row) = app.win_radius_row.borrow().as_ref() {
        row.set_visible(shape == "rounded");
    }
    if let Some(row) = app.win_custom_row.borrow().as_ref() {
        row.set_visible(shape == "custom");
    }
}

fn refresh_window_mask_preview(app: &SettingsApp, override_mask: Option<&shape_editor::ShapeMask>) {
    let Some(pic) = app.win_mask_preview.borrow().clone() else {
        return;
    };
    let light = is_effective_light(app);
    let accent = app.accent.borrow().clone();
    let tex = match override_mask {
        Some(mask) => shape_editor::render_mask_preview(mask, 72, &accent, light),
        None => {
            let mask = shape_editor::load_or_default_mask();
            shape_editor::render_mask_preview(&mask, 72, &accent, light)
        }
    };
    pic.set_paintable(Some(&tex));
}

fn save_windows_ini(app: &SettingsApp) -> bool {
    let active_opacity = app
        .win_active_opacity
        .borrow()
        .as_ref()
        .map_or(100, |s| (s.value().round() as i64).clamp(20, 100));
    let inactive_opacity = app
        .win_inactive_opacity
        .borrow()
        .as_ref()
        .map_or(100, |s| (s.value().round() as i64).clamp(20, 100));
    let shape = current_window_shape(app);
    let corner_radius = app
        .win_radius_scale
        .borrow()
        .as_ref()
        .map_or(12, |s| (s.value().round() as i64).clamp(0, 48));
    let mask_path = shape_editor::default_mask_path();
    let valid_mask = valid_shape_mask_path(Some(mask_path.to_string_lossy().as_ref()));
    let mask_line = valid_mask
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let rev = app.win_mask_rev.get().clamp(0, 2_000_000_000);
    let body = format!(
        "active_opacity={active_opacity}\ninactive_opacity={inactive_opacity}\n\
         shape={shape}\ncorner_radius={corner_radius}\n\
         shape_mask={mask_line}\nshape_mask_rev={rev}\n"
    );
    super::model::write_private_file(&config_dir().join("windows.ini"), &body).is_ok()
}

pub fn flush_windows_settings(app: &SettingsApp) {
    if save_windows_ini(app) && std::env::var_os("PLUME_RUNTIME").is_some() {
        plume::start(c"plume-apply-theme", Some(c"--windows"));
    }
}

fn schedule_windows_apply(app: &Rc<SettingsApp>, immediate: bool) {
    if app.win_loading.get() {
        return;
    }
    let label = app.win_status_label.borrow().clone();
    if !save_windows_ini(app) {
        if let Some(lbl) = label.as_ref() {
            lbl.set_text("Не удалось сохранить настройки окон");
        }
        return;
    }
    if std::env::var_os("PLUME_RUNTIME").is_none() {
        if let Some(lbl) = label.as_ref() {
            lbl.set_text("Изменения вступят в силу при входе в Plume");
        }
        return;
    }
    if let Some(id) = app.win_timeout.take() {
        id.remove();
    }
    if immediate {
        if let Some(lbl) = label.as_ref() {
            let cb_lbl = lbl.downgrade();
            plume::query(lbl, &["plume-apply-theme", "--windows"], move |out| {
                if let Some(l) = cb_lbl.upgrade() {
                    l.set_text(if out.is_some() {
                        "Изменения применены"
                    } else {
                        "Сохранено, но не удалось обновить окна"
                    });
                }
            });
        } else {
            plume::start(c"plume-apply-theme", Some(c"--windows"));
        }
        return;
    }
    let app_weak = Rc::downgrade(app);
    let id = glib::timeout_add_local_once(Duration::from_millis(120), move || {
        let Some(app) = app_weak.upgrade() else {
            return;
        };
        app.win_timeout.set(None);
        if let Some(lbl) = app.win_status_label.borrow().as_ref() {
            let cb_lbl = lbl.downgrade();
            plume::query(lbl, &["plume-apply-theme", "--windows"], move |out| {
                if let Some(l) = cb_lbl.upgrade() {
                    l.set_text(if out.is_some() {
                        "Изменения применены"
                    } else {
                        "Сохранено, но не удалось обновить окна"
                    });
                }
            });
        }
    });
    app.win_timeout.set(Some(id));
}

fn open_custom_shape_dialog(app: &Rc<SettingsApp>) {
    let Some(win) = app.window.borrow().clone() else {
        return;
    };
    let light = is_effective_light(app);
    let accent = app.accent.borrow().clone();
    let app_weak = Rc::downgrade(app);
    shape_editor::open_shape_editor(win.upcast_ref::<gtk::Window>(), &accent, light, move |_, mask| {
        let Some(app) = app_weak.upgrade() else {
            return;
        };
        let next_rev = app.win_mask_rev.get().saturating_add(1).min(2_000_000_000);
        app.win_mask_rev.set(next_rev);
        if let Some(custom) = app.win_shape_custom.borrow().as_ref() {
            app.win_loading.set(true);
            custom.set_active(true);
            app.win_loading.set(false);
        }
        update_window_shape_rows(&app);
        refresh_window_mask_preview(&app, Some(&mask));
        schedule_windows_apply(&app, true);
    });
}

fn save_and_apply_theme(app: &SettingsApp) -> bool {
    let ini = config_dir().join("theme.ini");
    let body = format!(
        "style={}\ndynamic_wallpaper={}\nmode={}\naccent={}\ntint={}\n",
        app.style.borrow(),
        if app.dynamic_wallpaper.get() { "true" } else { "false" },
        app.mode.borrow(),
        app.accent.borrow(),
        app.tint.borrow()
    );
    if let Err(err) = super::model::write_private_file(&ini, &body) {
        let (mode, accent, tint) = load_theme_state();
        app.style.replace(super::model::load_theme_style());
        app.dynamic_wallpaper.set(super::model::load_dynamic_wallpaper());
        app.mode.replace(mode);
        app.accent.replace(accent);
        app.tint.replace(tint);
        apply_window_css(app);
        show_error(app, &err.to_string());
        return false;
    }
    apply_window_css(app);
    if std::env::var_os("PLUME_RUNTIME").is_some()
        && !plume::start(c"plume-apply-theme", None)
    {
        show_error(app, "Не удалось обновить оформление сеанса");
    }
    true
}

fn draw_rounded_box(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let pi = std::f64::consts::PI;
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    if r <= 0.1 {
        cr.rectangle(x, y, w, h);
        return;
    }
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -pi * 0.5, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, pi * 0.5);
    cr.arc(x + r, y + h - r, r, pi * 0.5, pi);
    cr.arc(x + r, y + r, r, pi, pi * 1.5);
    cr.close_path();
}

fn set_hex_color(cr: &gtk::cairo::Context, hex: &str, alpha: f64) {
    let rgba = gdk::RGBA::parse(hex).unwrap_or(gdk::RGBA::BLACK);
    cr.set_source_rgba(
        f64::from(rgba.red()),
        f64::from(rgba.green()),
        f64::from(rgba.blue()),
        alpha,
    );
}

fn draw_style_preview(cr: &gtk::cairo::Context, w: i32, h: i32, spec: &plume::style::StyleSpec, light: bool) {
    let (wf, hf) = (w as f64, h as f64);
    let mode = if light { "light" } else { "dark" };
    let accent = if light { spec.accent_light } else { spec.accent_dark };
    let p = plume::style::build_style_palette(&plume::root_dir(), spec.id, mode, accent, "#6d28d9", Some(accent));
    let get = |k: &str, fb: &str| p.get(k).cloned().unwrap_or_else(|| fb.to_owned());

    // Backdrop canvas
    draw_rounded_box(cr, 0.0, 0.0, wf, hf, 8.0);
    cr.clip();
    if spec.id == "liquid-glass" {
        if light {
            set_hex_color(cr, "#dce4f4", 1.0);
        } else {
            set_hex_color(cr, "#182438", 1.0);
        }
        let _ = cr.paint();
        set_hex_color(cr, accent, 0.35);
        cr.arc(wf * 0.22, hf * 0.28, 30.0, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
        set_hex_color(cr, if light { "#c2d4f0" } else { "#3b5e8a" }, 0.40);
        cr.arc(wf * 0.84, hf * 0.72, 26.0, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
    } else {
        set_hex_color(cr, &get("base", "#16181c"), 1.0);
        let _ = cr.paint();
    }

    // Mini panel strip
    match spec.id {
        "liquid-glass" => {
            cr.rectangle(0.0, 0.0, wf, 6.0);
            set_hex_color(cr, if light { "#ffffff" } else { "#202226" }, if light { 0.42 } else { 0.36 });
            let _ = cr.fill();
            cr.rectangle(0.0, 5.5, wf, 0.5);
            set_hex_color(cr, "#ffffff", if light { 0.55 } else { 0.16 });
            let _ = cr.fill();
        }
        "apple-classic" => {
            cr.rectangle(0.0, 0.0, wf, 7.0);
            set_hex_color(cr, &get("base", "#ebebee"), 0.84);
            let _ = cr.fill();
            cr.rectangle(0.0, 6.5, wf, 0.5);
            set_hex_color(cr, if light { "#000000" } else { "#ffffff" }, 0.10);
            let _ = cr.fill();
        }
        "fluent" => {
            cr.rectangle(0.0, hf - 9.0, wf, 9.0);
            set_hex_color(cr, &get("base", "#202020"), 0.92);
            let _ = cr.fill();
            draw_rounded_box(cr, wf * 0.5 - 14.0, hf - 6.5, 28.0, 4.0, 1.5);
            set_hex_color(cr, accent, 0.80);
            let _ = cr.fill();
        }
        "nothing" => {
            draw_rounded_box(cr, 8.0, 5.0, 30.0, 7.0, 3.5);
            set_hex_color(cr, &get("card", "#111111"), 1.0);
            let _ = cr.fill_preserve();
            cr.set_line_width(0.8);
            set_hex_color(cr, &get("border", "#2c2c2e"), 1.0);
            let _ = cr.stroke();
            cr.arc(14.0, 8.5, 2.0, 0.0, std::f64::consts::TAU);
            set_hex_color(cr, "#d71921", 1.0);
            let _ = cr.fill();
            draw_rounded_box(cr, wf - 34.0, 5.0, 26.0, 7.0, 3.5);
            set_hex_color(cr, &get("card", "#111111"), 1.0);
            let _ = cr.fill_preserve();
            set_hex_color(cr, &get("border", "#2c2c2e"), 1.0);
            let _ = cr.stroke();
        }
        _ => {}
    }

    // Mini window frame
    let (wx, wy, ww, wh, wr) = match spec.id {
        "liquid-glass" => (14.0, 12.0, wf - 28.0, hf - 24.0, 10.0),
        "apple-classic" => (14.0, 12.0, wf - 28.0, hf - 24.0, 6.0),
        "one-ui" => (12.0, 11.0, wf - 24.0, hf - 22.0, 11.0),
        "material-you" => (12.0, 11.0, wf - 24.0, hf - 22.0, 10.0),
        "nothing" => (10.0, 16.0, wf - 20.0, hf - 24.0, 8.0),
        "fluent" => (14.0, 9.0, wf - 28.0, hf - 23.0, 4.0),
        _ => (14.0, 11.0, wf - 28.0, hf - 22.0, 6.0),
    };
    draw_rounded_box(cr, wx, wy, ww, wh, wr);
    set_hex_color(cr, &get("bg", "#1c1e22"), 1.0);
    let _ = cr.fill_preserve();
    if matches!(spec.id, "nothing" | "fluent" | "liquid-glass" | "apple-classic" | "plume") {
        cr.set_line_width(if spec.id == "nothing" { 1.0 } else { 0.8 });
        if spec.id == "liquid-glass" {
            set_hex_color(cr, "#ffffff", if light { 0.80 } else { 0.28 });
        } else {
            set_hex_color(cr, &get("border", "#383c43"), 1.0);
        }
        let _ = cr.stroke();
    } else {
        cr.new_path();
    }

    // Traffic lights vs right controls
    if spec.button_side == "left" {
        for (i, col) in ["#ff5f57", "#febc2e", "#28c840"].iter().enumerate() {
            cr.arc(wx + 8.0 + (i as f64) * 7.0, wy + 7.5, 2.3, 0.0, std::f64::consts::TAU);
            set_hex_color(cr, col, 1.0);
            let _ = cr.fill();
        }
    } else if spec.id == "fluent" {
        cr.rectangle(wx + ww - 14.0, wy, 14.0, 10.0);
        set_hex_color(cr, "#c42b1c", 0.85);
        let _ = cr.fill();
    } else {
        let muted = get("muted", "#adb3bd");
        for i in 0..3 {
            cr.arc(wx + ww - 8.0 - (i as f64) * 7.0, wy + 7.5, 2.0, 0.0, std::f64::consts::TAU);
            set_hex_color(cr, if i == 0 && spec.id == "nothing" { "#d71921" } else { &muted }, 0.85);
            let _ = cr.fill();
        }
    }

    // Header seam for Nothing (dashed)
    if spec.id == "nothing" {
        cr.set_dash(&[2.5, 2.5], 0.0);
        cr.set_line_width(0.8);
        set_hex_color(cr, &get("border", "#2c2c2e"), 1.0);
        cr.move_to(wx + 1.0, wy + 13.5);
        cr.line_to(wx + ww - 1.0, wy + 13.5);
        let _ = cr.stroke();
        cr.set_dash(&[], 0.0);
    }

    // Sidebar indicator / mini card inside window
    if spec.id == "fluent" {
        cr.rectangle(wx + 6.0, wy + 16.0, 2.0, 8.0);
        set_hex_color(cr, accent, 1.0);
        let _ = cr.fill();
    }
    if spec.id == "nothing" {
        // Minimal dot-matrix pip row in background header
        for i in 0..5 {
            cr.arc(wx + 12.0 + (i as f64) * 5.0, wy + 7.5, 1.0, 0.0, std::f64::consts::TAU);
            set_hex_color(cr, &get("muted", "#9a9a9e"), 0.55);
            let _ = cr.fill();
        }
    }
    let card_r = match spec.id {
        "one-ui" => 8.0,
        "material-you" => 7.0,
        "fluent" => 3.0,
        "nothing" => 5.0,
        _ => 5.0,
    };
    draw_rounded_box(cr, wx + 12.0, wy + 17.0, ww - 24.0, wh - 24.0, card_r);
    set_hex_color(cr, &get("card", "#26292e"), 1.0);
    let _ = cr.fill_preserve();
    if spec.id == "nothing" {
        cr.set_line_width(0.8);
        set_hex_color(cr, &get("border", "#2c2c2e"), 1.0);
        let _ = cr.stroke();
    } else {
        cr.new_path();
    }

    if spec.id == "material-you" {
        // Signature M3 Expressive 12-lobe scallop mini clock badge inside preview card
        plume::shapes::scallop_path(cr, wx + ww - 25.0, wy + wh * 0.55, 8.0, 12, 0.08);
        set_hex_color(cr, &get("container", "#4f378b"), 1.0);
        let _ = cr.fill();
        cr.arc(wx + ww - 25.0, wy + wh * 0.55, 1.6, 0.0, std::f64::consts::TAU);
        set_hex_color(cr, &get("accent", accent), 1.0);
        let _ = cr.fill();
        plume::shapes::pebble_path(cr, wx + 25.0, wy + 28.0, 9.0, 5.5, -0.25);
        set_hex_color(cr, &get("accent", accent), 1.0);
        let _ = cr.fill();
    } else {
        // Primary pill/button inside card
        let btn_r = match spec.id {
            "fluent" => 2.0,
            "apple-classic" | "plume" => 3.0,
            _ => 4.5,
        };
        draw_rounded_box(cr, wx + 18.0, wy + 24.0, 26.0, 8.5, btn_r);
        if spec.id == "nothing" {
            set_hex_color(cr, if light { "#000000" } else { "#ffffff" }, 1.0);
        } else {
            set_hex_color(cr, &get("accent", accent), 1.0);
        }
        let _ = cr.fill();
    }

    // Mini dock for Apple styles
    if matches!(spec.id, "liquid-glass" | "apple-classic") {
        draw_rounded_box(cr, wf * 0.5 - 22.0, hf - 9.0, 44.0, 6.0, 3.0);
        if spec.id == "apple-classic" {
            set_hex_color(cr, &get("card", "#ffffff"), 0.78);
            let _ = cr.fill_preserve();
            cr.set_line_width(0.6);
            set_hex_color(cr, if light { "#000000" } else { "#ffffff" }, 0.14);
            let _ = cr.stroke();
        } else {
            set_hex_color(cr, if light { "#ffffff" } else { "#28282c" }, 0.65);
            let _ = cr.fill();
        }
    }
}

fn apply_design_style(app: &Rc<SettingsApp>, style_id: &str) {
    let spec = plume::style::style_spec(style_id);
    let light = is_effective_light(app);
    let accent = if light {
        spec.accent_light
    } else {
        spec.accent_dark
    };
    app.style.replace(spec.id.to_owned());
    app.accent.replace(accent.to_owned());

    // Apply style's panel / dock / popup defaults while keeping user's custom logo & module layout.
    let mut cfg = plume::panel::PanelConfig::load();
    cfg.position = spec.panel_position.to_owned();
    cfg.style = spec.panel_style.to_owned();
    cfg.radius = spec.panel_radius;
    cfg.module_radius = spec.panel_module_radius;
    cfg.margin_x = spec.panel_margin_x;
    cfg.margin_y = spec.panel_margin_y;
    cfg.spacing = spec.panel_spacing;
    cfg.module_padding = spec.panel_module_padding;
    cfg.opacity = spec.panel_opacity;
    cfg.border_width = spec.panel_border_width;
    cfg.height_extra = spec.panel_height_extra;
    cfg.ws_style = spec.panel_ws_style.to_owned();
    cfg.ws_active = spec.panel_ws_active.to_owned();
    cfg.separator_style = spec.panel_separator_style.to_owned();
    cfg.dock_enabled = spec.dock_enabled;
    cfg.dock_position = spec.dock_position.to_owned();
    cfg.dock_shape = "auto".into();
    cfg.dock_radius = 16;
    cfg.dock_margin = 12;
    cfg.dock_opacity = spec.dock_opacity;
    cfg.dock_icon_size = spec.dock_icon_size;
    cfg.popup_opacity = spec.popup_opacity;
    cfg.launcher_opacity = spec.launcher_opacity;
    cfg.bg_color.clear();
    cfg.fg_color.clear();
    cfg.accent_color.clear();
    cfg.module_bg.clear();
    cfg.hover_color.clear();
    cfg.border_color.clear();
    cfg.memory_color.clear();
    cfg.font_family.clear();
    cfg.font_weight = 0;
    if cfg.save().is_ok() {
        sync_panel_widgets_from_cfg(app, &cfg);
    }

    // Apply style's window geometry & opacity defaults.
    apply_windows_profile(
        app,
        Some("rounded"),
        Some(spec.corner_radius),
        Some(spec.win_active_opacity),
        Some(spec.win_inactive_opacity),
        None,
        None,
    );

    if save_and_apply_theme(app) {
        let _ = plume::sync_wallpaper_for_mode(light);
        update_wall_preview(app);
    }
}

pub fn update_wall_preview(app: &SettingsApp) {
    let Some(wall_pic) = app.wall_pic.borrow().clone() else {
        return;
    };
    let pref = config_dir().join("wallpaper");
    let custom = fs::read_to_string(&pref)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && Path::new(s).is_file());
    let mode = app.mode.borrow().clone();
    let accent = app.accent.borrow().clone();
    let automatic = plume::default_wallpaper_for_mode(&mode, &accent);
    let auto_label = {
        let cur_style = app.style.borrow();
        let spec = plume::style::style_spec(cur_style.as_str());
        if spec.id == "plume" {
            "Перо · меняется вместе с темой".to_owned()
        } else {
            format!("{} · меняется вместе с темой", spec.name)
        }
    };
    let (path, mut title) = match custom {
        Some(ref custom_path) => {
            let base = Path::new(custom_path)
                .file_name()
                .map_or_else(|| custom_path.clone(), |n| n.to_string_lossy().into_owned());
            (custom_path.clone(), base)
        }
        None => (
            automatic.to_string_lossy().into_owned(),
            auto_label,
        ),
    };
    let kind_fast = plume::wallpaper::classify_by_extension(Path::new(&path));
    if custom.is_some() {
        let root = plume::root_dir();
        for (file, label) in WALLPAPER_FILES.iter().zip(WALLPAPER_TITLES) {
            let candidate = root.join("assets").join(file);
            if candidate.to_string_lossy() == path {
                title = (*label).to_owned();
            }
        }
    }
    let needs_bg_probe = custom.is_some()
        && (matches!(
            kind_fast,
            None | Some(plume::wallpaper::WallpaperKind::Video)
                | Some(plume::wallpaper::WallpaperKind::AnimatedImage)
        ) || plume::wallpaper::extension_lower(Path::new(&path)).as_deref() == Some("webp"));
    if !needs_bg_probe {
        if app.cur_wall.borrow().as_deref() != Some(path.as_str()) {
            app.cur_wall.replace(Some(path.clone()));
            wall_pic.set_filename(Some(&path));
        }
        if let Some(lbl) = app.wall_path_lbl.borrow().as_ref() {
            lbl.set_text(&title);
            lbl.set_tooltip_text(Some(&path));
        }
        return;
    }

    let initial_title = match kind_fast {
        Some(k) => format!("{title}  ·  {}", k.label_ru()),
        None => title.clone(),
    };
    let changed = app.cur_wall.borrow().as_deref() != Some(path.as_str());
    if changed {
        app.cur_wall.replace(Some(path.clone()));
    }
    let lbl_opt = app.wall_path_lbl.borrow().clone();
    if let Some(ref lbl) = lbl_opt {
        lbl.set_text(&initial_title);
        lbl.set_tooltip_text(Some(&path));
    }
    let pic_weak = wall_pic.downgrade();
    let lbl_weak = lbl_opt.as_ref().map(|l| l.downgrade());
    let path_bg = path.clone();
    let base_title = title;
    glib::MainContext::default().spawn_local(async move {
        let res = gio::spawn_blocking(move || {
            let p = Path::new(&path_bg);
            let kind = plume::wallpaper::classify_wallpaper(p);
            let full_title = if kind.is_animated() {
                if let Some(info) = plume::wallpaper::probe_media(p) {
                    format!("{base_title}  ·  {}", info.summary(p, kind))
                } else {
                    format!("{base_title}  ·  {}", kind.label_ru())
                }
            } else {
                base_title
            };
            let preview_path = if kind.is_animated() {
                let wcfg = plume::wallpaper::WallpaperConfig::load();
                plume::wallpaper::poster_for_source(p, &wcfg)
                    .map(|poster| poster.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path_bg.clone())
            } else {
                path_bg.clone()
            };
            (path_bg, preview_path, full_title)
        })
        .await;
        let Ok((orig_path, preview_path, full_title)) = res else {
            return;
        };
        if let Some(ref lw) = lbl_weak
            && let Some(lbl) = lw.upgrade()
        {
            if lbl.tooltip_text().as_deref() != Some(orig_path.as_str()) {
                return;
            }
            lbl.set_text(&full_title);
        }
        if let Some(pic) = pic_weak.upgrade() {
            pic.set_filename(Some(&preview_path));
        }
    });
}

fn apply_wallpaper(app: &SettingsApp, path: Option<&str>, save_custom: bool) {
    let target = if save_custom { path.unwrap_or("") } else { "" };
    if let Err(err) = plume::set_wallpaper(target) {
        show_error(app, err.message());
        return;
    }
    update_wall_preview(app);
}

fn current_dock_shape(app: &SettingsApp) -> &'static str {
    let idx = app
        .dock_shape
        .borrow()
        .as_ref()
        .map_or(0, |d| d.selected() as usize);
    plume::panel::DOCK_SHAPES.get(idx).copied().unwrap_or("auto")
}

fn update_dock_shape_rows(app: &SettingsApp) {
    let shape = current_dock_shape(app);
    if let Some(row) = app.dock_radius_row.borrow().as_ref() {
        row.set_visible(shape == "rounded");
    }
    if let Some(row) = app.dock_margin_row.borrow().as_ref() {
        row.set_visible(shape != "flat");
    }
}

fn on_panel_modified(app: &SettingsApp) {
    if let Some(label) = app.panel_status_label.borrow().as_ref() {
        label.set_text("Есть несохранённые изменения");
    }
    if let Some(btn) = app.apply_panel.borrow().as_ref() {
        btn.set_sensitive(true);
    }
}

fn on_panel_apply(app: &SettingsApp) {
    const POSITIONS: &[&str] = &["top", "bottom", "left", "right"];
    const POPUP_IDS: &[&str] = &["net", "audio", "control", "power"];
    let selected = app
        .panel_position
        .borrow()
        .as_ref()
        .map_or(0, |d| d.selected() as usize);
    let pos = POSITIONS.get(selected).copied().unwrap_or("top");
    let logo_idx = app
        .panel_logo
        .borrow()
        .as_ref()
        .map_or(0, |d| d.selected() as usize);
    let logo = PANEL_LOGO_IDS.get(logo_idx).copied().unwrap_or(PANEL_LOGO_IDS[0]);
    let custom_logo = app.panel_logo_file.borrow().clone();
    let valid_custom_logo = valid_custom_logo_path(custom_logo.as_deref());
    if logo == "custom" && valid_custom_logo.is_none() {
        if let Some(label) = app.panel_status_label.borrow().as_ref() {
            label.set_text("Выберите изображение (SVG, PNG, JPG или WebP) для логотипа");
        }
        return;
    }
    let scale = app
        .panel_scale
        .borrow()
        .as_ref()
        .map_or(100, |s| s.value().round() as i32);
    let opacity = app
        .panel_opacity
        .borrow()
        .as_ref()
        .map_or(100, |s| s.value().round() as i32);
    let dock_opacity = app
        .dock_opacity
        .borrow()
        .as_ref()
        .map_or(100, |s| s.value().round() as i32);
    let dock_enabled = app
        .dock_enabled
        .borrow()
        .as_ref()
        .is_none_or(gtk::Switch::is_active);
    let dock_pos_idx = app
        .dock_position
        .borrow()
        .as_ref()
        .map_or(0, |d| d.selected() as usize);
    let dock_position = plume::panel::DOCK_POSITIONS
        .get(dock_pos_idx)
        .copied()
        .unwrap_or("opposite");
    let dock_shape = current_dock_shape(app);
    let dock_radius = app
        .dock_radius
        .borrow()
        .as_ref()
        .map_or(16, |s| s.value().round() as i64);
    let dock_margin = app
        .dock_margin
        .borrow()
        .as_ref()
        .map_or(12, |s| s.value().round() as i64);
    let dock_autohide = app
        .dock_autohide
        .borrow()
        .as_ref()
        .is_some_and(gtk::Switch::is_active);
    let dock_icon_size = app
        .dock_icon_size
        .borrow()
        .as_ref()
        .map_or(32, |s| s.value().round() as i64);
    let tb_when_hidden = app
        .taskbar_when_dock_hidden
        .borrow()
        .as_ref()
        .is_some_and(gtk::Switch::is_active);
    let launcher_scale = app
        .launcher_scale
        .borrow()
        .as_ref()
        .map_or(100, |s| s.value().round() as i32);
    let launcher_opacity = app
        .launcher_opacity
        .borrow()
        .as_ref()
        .map_or(100, |s| s.value().round() as i32);
    let popup_scale = app
        .popup_scale
        .borrow()
        .as_ref()
        .map_or(100, |s| s.value().round() as i32);
    let popup_opacity = app
        .popup_opacity
        .borrow()
        .as_ref()
        .map_or(100, |s| s.value().round() as i32);
    let memory = app
        .panel_memory
        .borrow()
        .as_ref()
        .is_some_and(gtk::Switch::is_active);
    let individual_mode = app
        .popup_mode_switch
        .borrow()
        .as_ref()
        .is_some_and(gtk::Switch::is_active);
    let mut cfg = plume::panel::PanelConfig::load();
    cfg.position = pos.to_owned();
    cfg.logo = logo.to_owned();
    cfg.logo_file = valid_custom_logo;
    cfg.scale = scale as i64;
    cfg.opacity = opacity as i64;
    cfg.dock_enabled = dock_enabled;
    cfg.dock_position = dock_position.to_owned();
    cfg.dock_shape = dock_shape.to_owned();
    cfg.dock_radius = dock_radius.clamp(0, 48);
    cfg.dock_margin = dock_margin.clamp(0, 24);
    cfg.dock_autohide = dock_autohide;
    cfg.dock_icon_size = dock_icon_size.clamp(24, 64);
    cfg.dock_opacity = dock_opacity as i64;
    cfg.taskbar_only_when_dock_hidden = tb_when_hidden;
    cfg.set_module_present("memory", memory);
    cfg.launcher_scale = launcher_scale as i64;
    cfg.launcher_opacity = launcher_opacity as i64;
    cfg.popup_mode = if individual_mode { "individual" } else { "global" }.to_owned();
    cfg.popup_scale = popup_scale as i64;
    cfg.popup_opacity = popup_opacity as i64;
    let scales = app.popup_scales.borrow();
    let opacities = app.popup_opacities.borrow();
    for i in 0..POPUP_IDS.len() {
        if let Some(s) = scales[i].as_ref() {
            cfg.popup_scales[i] = s.value().round() as i64;
        }
        if let Some(s) = opacities[i].as_ref() {
            cfg.popup_opacities[i] = s.value().round() as i64;
        }
    }
    let saved = cfg.save().is_ok();
    if !saved {
        if let Some(label) = app.panel_status_label.borrow().as_ref() {
            label.set_text("Не удалось сохранить изменения");
        }
        return;
    }
    if std::env::var_os("PLUME_RUNTIME").is_none()
        || plume::start(c"plume-apply-theme", Some(c"--panel"))
    {
        if let Some(label) = app.panel_status_label.borrow().as_ref() {
            label.set_text("Изменения сохранены");
        }
        if let Some(btn) = app.apply_panel.borrow().as_ref() {
            btn.set_sensitive(false);
        }
    } else if let Some(label) = app.panel_status_label.borrow().as_ref() {
        label.set_text("Сохранено, но не удалось обновить панель");
    }
}

fn panel_slider(app: &Rc<SettingsApp>, box_: &gtk::Box, name: &str, key: &str, min: f64, max: f64) -> gtk::Scale {
    let key_c = CString::new(key).unwrap();
    let value = plume::pref(c"panel.ini", &key_c, c"100");
    let initial = parse_panel_number(&value);
    let scale = gtk::Scale::with_range(Orientation::Horizontal, min, max, 5.0);
    scale.set_size_request(208, -1);
    scale.set_value(initial);
    format_units_scale(&scale, "%");
    scale.connect_value_changed(glib::clone!(
        #[weak]
        app,
        move |_| on_panel_modified(&app)
    ));
    setting_row(box_, name, &scale);
    scale
}

fn percent_scale(min: f64, max: f64, initial: f64) -> gtk::Scale {
    let scale = gtk::Scale::with_range(Orientation::Horizontal, min, max, 5.0);
    scale.set_size_request(208, -1);
    scale.set_value(initial.clamp(min, max));
    format_units_scale(&scale, "%");
    scale
}

fn sync_panel_widgets_from_cfg(app: &SettingsApp, cfg: &plume::panel::PanelConfig) {
    const POS: &[&str] = &["top", "bottom", "left", "right"];
    if let (Some(dd), Some(idx)) = (
        app.panel_position.borrow().as_ref(),
        POS.iter().position(|p| *p == cfg.position),
    ) {
        dd.set_selected(idx as u32);
    }
    app.panel_logo_file.replace(
        cfg.logo_file
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned()),
    );
    let norm_logo = normalize_panel_logo(Some(&cfg.logo));
    if let (Some(dd), Some(idx)) = (
        app.panel_logo.borrow().as_ref(),
        PANEL_LOGO_IDS.iter().position(|id| *id == norm_logo),
    ) {
        dd.set_selected(idx as u32);
    }
    update_logo_preview(app);
    if let Some(sc) = app.panel_scale.borrow().as_ref() {
        sc.set_value(cfg.scale as f64);
    }
    if let Some(sc) = app.panel_opacity.borrow().as_ref() {
        sc.set_value(cfg.opacity as f64);
    }
    if let Some(sw) = app.panel_memory.borrow().as_ref() {
        sw.set_active(cfg.contains_module("memory"));
    }
    if let Some(sw) = app.dock_enabled.borrow().as_ref() {
        sw.set_active(cfg.dock_enabled);
    }
    if let (Some(dd), Some(idx)) = (
        app.dock_position.borrow().as_ref(),
        plume::panel::DOCK_POSITIONS.iter().position(|p| *p == cfg.dock_position),
    ) {
        dd.set_selected(idx as u32);
    }
    if let (Some(dd), Some(idx)) = (
        app.dock_shape.borrow().as_ref(),
        plume::panel::DOCK_SHAPES.iter().position(|s| *s == cfg.dock_shape),
    ) {
        dd.set_selected(idx as u32);
    }
    if let Some(sc) = app.dock_radius.borrow().as_ref() {
        sc.set_value(cfg.dock_radius as f64);
    }
    if let Some(sc) = app.dock_margin.borrow().as_ref() {
        sc.set_value(cfg.dock_margin as f64);
    }
    update_dock_shape_rows(app);
    if let Some(sw) = app.dock_autohide.borrow().as_ref() {
        sw.set_active(cfg.dock_autohide);
    }
    if let Some(sc) = app.dock_icon_size.borrow().as_ref() {
        sc.set_value(cfg.dock_icon_size as f64);
    }
    if let Some(sc) = app.dock_opacity.borrow().as_ref() {
        sc.set_value(cfg.dock_opacity as f64);
    }
    if let Some(sw) = app.taskbar_when_dock_hidden.borrow().as_ref() {
        sw.set_active(cfg.taskbar_only_when_dock_hidden);
    }
    if let Some(sc) = app.launcher_scale.borrow().as_ref() {
        sc.set_value(cfg.launcher_scale as f64);
    }
    if let Some(sc) = app.launcher_opacity.borrow().as_ref() {
        sc.set_value(cfg.launcher_opacity as f64);
    }
    if let Some(sw) = app.popup_mode_switch.borrow().as_ref() {
        sw.set_active(cfg.popup_mode == "individual");
    }
    if let Some(sc) = app.popup_scale.borrow().as_ref() {
        sc.set_value(cfg.popup_scale as f64);
    }
    if let Some(sc) = app.popup_opacity.borrow().as_ref() {
        sc.set_value(cfg.popup_opacity as f64);
    }
    let scales = app.popup_scales.borrow();
    let opacities = app.popup_opacities.borrow();
    for i in 0..4 {
        if let Some(sc) = scales[i].as_ref() {
            sc.set_value(cfg.popup_scales[i] as f64);
        }
        if let Some(sc) = opacities[i].as_ref() {
            sc.set_value(cfg.popup_opacities[i] as f64);
        }
    }
    if let Some(btn) = app.apply_panel.borrow().as_ref() {
        btn.set_sensitive(false);
    }
    if let Some(lbl) = app.panel_status_label.borrow().as_ref() {
        lbl.set_text("Профиль применён");
    }
}

fn apply_windows_profile(
    app: &Rc<SettingsApp>,
    shape: Option<&str>,
    radius: Option<i64>,
    act: Option<i64>,
    inact: Option<i64>,
    shape_mask: Option<&str>,
    shape_mask_rev: Option<i64>,
) {
    app.win_loading.set(true);
    if let Some(mask_str) = shape_mask
        && let Some(src_mask) = valid_shape_mask_path(Some(mask_str))
        && shape.is_none_or(|s| normalize_window_shape(Some(s)) == "custom")
    {
        let dest_mask = shape_editor::default_mask_path();
        let copied_ok = if src_mask != dest_mask {
            fs::read(&src_mask)
                .and_then(|bytes| plume::runtime::write_bytes_changed(&dest_mask, &bytes))
                .is_ok()
        } else {
            true
        };
        if copied_ok {
            let next_rev = shape_mask_rev
                .unwrap_or_else(|| app.win_mask_rev.get().saturating_add(1))
                .clamp(0, 2_000_000_000);
            app.win_mask_rev.set(next_rev);
        }
    } else if let Some(rev) = shape_mask_rev {
        app.win_mask_rev.set(rev.clamp(0, 2_000_000_000));
    }
    if let Some(v) = act
        && let Some(sc) = app.win_active_opacity.borrow().as_ref()
    {
        sc.set_value((v.clamp(20, 100)) as f64);
    }
    if let Some(v) = inact
        && let Some(sc) = app.win_inactive_opacity.borrow().as_ref()
    {
        sc.set_value((v.clamp(20, 100)) as f64);
    }
    if let Some(v) = radius
        && let Some(sc) = app.win_radius_scale.borrow().as_ref()
    {
        sc.set_value((v.clamp(2, 48)) as f64);
    }
    if let Some(sh) = shape {
        match normalize_window_shape(Some(sh)) {
            "sharp" => {
                if let Some(b) = app.win_shape_sharp.borrow().as_ref() {
                    b.set_active(true);
                }
            }
            "custom" => {
                if let Some(b) = app.win_shape_custom.borrow().as_ref() {
                    b.set_active(true);
                }
            }
            _ => {
                if let Some(b) = app.win_shape_rounded.borrow().as_ref() {
                    b.set_active(true);
                }
            }
        }
    }
    app.win_loading.set(false);
    update_window_shape_rows(app);
    refresh_window_mask_preview(app, None);
    schedule_windows_apply(app, true);
}

fn refresh_profiles_ui(app: &Rc<SettingsApp>) {
    let Some(flow) = app.profiles_flow.borrow().clone() else {
        return;
    };
    while let Some(child) = flow.first_child() {
        flow.remove(&child);
    }
    for (idx, profile) in BUILTIN_PROFILES.iter().enumerate() {
        let btn = gtk::Button::with_label(profile.name);
        btn.add_css_class("ps-btn");
        btn.connect_clicked(glib::clone!(
            #[weak]
            app,
            move |_| {
                let profile = &BUILTIN_PROFILES[idx];
                app.style.replace("plume".to_owned());
                app.dynamic_wallpaper.set(false);
                app.mode.replace(profile.mode.to_owned());
                app.accent.replace(profile.accent.to_owned());
                if let Some(logo) = profile.logo {
                    apply_panel_logo_pref(&app, logo, None);
                } else if current_panel_logo(&app) == "ouvert" {
                    apply_panel_logo_pref(&app, "mono", None);
                }
                if let Some(preset) = profile.panel_preset {
                    let mut cfg = plume::panel::PanelConfig::load();
                    plume::panel::apply_preset(&mut cfg, preset);
                    if cfg.save().is_ok() {
                        sync_panel_widgets_from_cfg(&app, &cfg);
                        if std::env::var_os("PLUME_RUNTIME").is_some() {
                            plume::start(c"plume-apply-theme", Some(c"--panel"));
                        }
                    }
                }
                if profile.win_shape.is_some()
                    || profile.win_radius.is_some()
                    || profile.win_active_opacity.is_some()
                    || profile.win_inactive_opacity.is_some()
                {
                    apply_windows_profile(
                        &app,
                        profile.win_shape,
                        profile.win_radius,
                        profile.win_active_opacity,
                        profile.win_inactive_opacity,
                        None,
                        None,
                    );
                }
                if save_and_apply_theme(&app) {
                    if let Some(wall_file) = profile.wallpaper {
                        let path = plume::root_dir().join("assets").join(wall_file);
                        if path.is_file() {
                            apply_wallpaper(&app, Some(&path.to_string_lossy()), true);
                        } else {
                            apply_wallpaper(&app, None, false);
                        }
                    } else {
                        apply_wallpaper(&app, None, false);
                    }
                }
            }
        ));
        flow.append(&btn);
    }
    let tdir = themes_dir();
    let Ok(entries) = fs::read_dir(&tdir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("ini") {
            continue;
        }
        let pname = fs::read_to_string(&path)
            .ok()
            .and_then(|content| parse_profile_ini(&content).name)
            .unwrap_or_else(|| {
                path.file_name()
                    .map_or_else(|| "theme.ini".to_owned(), |n| n.to_string_lossy().into_owned())
            });
        let pill = gtk::Box::new(Orientation::Horizontal, 4);
        let apply_btn = gtk::Button::with_label(&pname);
        apply_btn.add_css_class("ps-btn");
        let apply_path = path.clone();
        apply_btn.connect_clicked(glib::clone!(
            #[weak]
            app,
            move |_| {
                let Ok(content) = fs::read_to_string(&apply_path) else {
                    return;
                };
                let data = parse_profile_ini(&content);
                let prev_style = app.style.borrow().clone();
                let prev_dyn = app.dynamic_wallpaper.get();
                let prev_mode = app.mode.borrow().clone();
                let prev_accent = app.accent.borrow().clone();
                let prev_tint = app.tint.borrow().clone();
                if let Some(style) = data.style {
                    app.style.replace(style);
                }
                if let Some(dyn_w) = data.dynamic_wallpaper {
                    app.dynamic_wallpaper.set(dyn_w);
                }
                if let Some(mode) = data.mode {
                    app.mode.replace(mode);
                }
                if let Some(accent) = data.accent {
                    app.accent.replace(accent);
                }
                if let Some(tint) = data.tint {
                    app.tint.replace(tint);
                }
                if !save_and_apply_theme(&app) {
                    app.style.replace(prev_style);
                    app.dynamic_wallpaper.set(prev_dyn);
                    app.mode.replace(prev_mode);
                    app.accent.replace(prev_accent);
                    app.tint.replace(prev_tint);
                    return;
                }
                if !data.panel_kv.is_empty() {
                    let map: std::collections::HashMap<String, String> =
                        data.panel_kv.into_iter().collect();
                    let mut cfg = plume::panel::PanelConfig::from_map(&map);
                    if cfg.logo == "custom" && cfg.logo_file.is_none() {
                        cfg.logo = "mono".into();
                    }
                    if cfg.save().is_ok() {
                        sync_panel_widgets_from_cfg(&app, &cfg);
                        if std::env::var_os("PLUME_RUNTIME").is_some() {
                            plume::start(c"plume-apply-theme", Some(c"--panel"));
                        }
                    }
                } else if let Some(logo) = data.logo {
                    apply_panel_logo_pref(&app, &logo, data.logo_file.as_deref());
                }
                if !data.windows_kv.is_empty() {
                    let get = |key: &str| {
                        data.windows_kv
                            .iter()
                            .rev()
                            .find(|(k, _)| k == key)
                            .map(|(_, v)| v.as_str())
                    };
                    let num = |key: &str| get(key).and_then(|v| v.parse::<i64>().ok());
                    apply_windows_profile(
                        &app,
                        get("shape"),
                        num("corner_radius"),
                        num("active_opacity"),
                        num("inactive_opacity"),
                        get("shape_mask"),
                        num("shape_mask_rev"),
                    );
                }
                if let Some(wall) = data.wallpaper
                    && !wall.is_empty()
                    && Path::new(&wall).is_file()
                {
                    let is_custom = !plume::is_builtin_flight_wallpaper(&wall);
                    apply_wallpaper(&app, Some(&wall), is_custom);
                } else {
                    apply_wallpaper(&app, None, false);
                }
            }
        ));

        let del_btn = gtk::Button::with_label("×");
        del_btn.add_css_class("ps-btn");
        del_btn.add_css_class("ps-btn-sm");
        let del_path = path;
        del_btn.connect_clicked(glib::clone!(
            #[weak]
            app,
            move |_| {
                let _ = fs::remove_file(&del_path);
                refresh_profiles_ui(&app);
            }
        ));
        pill.append(&apply_btn);
        pill.append(&del_btn);
        flow.append(&pill);
    }
}

fn populate_wallpapers(button: &gtk::MenuButton, app: &Rc<SettingsApp>) {
    let popover = gtk::Popover::new();
    let grid = gtk::Grid::new();
    grid.set_column_homogeneous(true);
    grid.set_column_spacing(8);
    grid.set_row_spacing(8);
    let root = plume::root_dir();
    for (i, (file, title)) in WALLPAPER_FILES.iter().zip(WALLPAPER_TITLES).enumerate() {
        let path = root.join("assets").join(file);
        let path_str = path.to_string_lossy().into_owned();
        let item = gtk::Button::new();
        item.add_css_class("ps-wall-item");
        let column = gtk::Box::new(Orientation::Vertical, 4);
        let picture = match plume::thumbnail_texture(&path_str, 300) {
            Some(tex) => gtk::Picture::for_paintable(&tex),
            None => gtk::Picture::for_filename(&path),
        };
        column.append(&wall_preview(&picture, 148, 84));
        column.append(&gtk::Label::new(Some(title)));
        item.set_child(Some(&column));
        let pop_weak = popover.downgrade();
        item.connect_clicked(glib::clone!(
            #[weak]
            app,
            move |_| {
                apply_wallpaper(&app, Some(&path_str), true);
                if let Some(pop) = pop_weak.upgrade() {
                    pop.popdown();
                }
            }
        ));
        grid.attach(&item, (i % 2) as i32, (i / 2) as i32, 1, 1);
    }
    let reset = gtk::Button::with_label("Менять вместе с темой");
    reset.add_css_class("ps-btn");
    let pop_weak = popover.downgrade();
    reset.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| {
            apply_wallpaper(&app, None, false);
            if let Some(pop) = pop_weak.upgrade() {
                pop.popdown();
            }
        }
    ));
    let reset_row = (WALLPAPER_FILES.len() as i32 + 1) / 2;
    grid.attach(&reset, 0, reset_row, 2, 1);
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_propagate_natural_width(true);
    scroll.set_propagate_natural_height(true);
    scroll.set_max_content_height(460);
    scroll.set_child(Some(&grid));
    popover.set_child(Some(&scroll));
    button.set_popover(Some(&popover));
}

fn font_chooser(app: &Rc<SettingsApp>) -> gtk::Widget {
    let names = plume::ui_fonts();
    let current = plume::ui_font();
    if names.is_empty() {
        return plume::label(&current, "ps-muted").upcast();
    }
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let dropdown = gtk::DropDown::from_strings(&refs);
    if let Some(idx) = names.iter().position(|n| n == &current) {
        dropdown.set_selected(idx as u32);
    }
    let handler_slot = Rc::new(std::cell::RefCell::new(None::<glib::SignalHandlerId>));
    let slot_copy = handler_slot.clone();
    let id = dropdown.connect_selected_notify(glib::clone!(
        #[weak]
        app,
        move |dd| {
            let Some(item) = dd.selected_item().and_downcast::<gtk::StringObject>() else {
                return;
            };
            let family = item.string();
            let Ok(c_family) = CString::new(family.as_str()) else {
                return;
            };
            if let Err(err) = plume::set_pref(c"typography.ini", c"family", &c_family) {
                let current = plume::ui_font();
                if let Some(model) = dd.model().and_downcast::<gtk::StringList>() {
                    for i in 0..model.n_items() {
                        if model.string(i).is_some_and(|s| s == current) {
                            if let Some(id) = slot_copy.borrow().as_ref() {
                                dd.block_signal(id);
                            }
                            dd.set_selected(i);
                            if let Some(id) = slot_copy.borrow().as_ref() {
                                dd.unblock_signal(id);
                            }
                            break;
                        }
                    }
                }
                show_error(&app, err.message());
            } else if std::env::var_os("PLUME_RUNTIME").is_some()
                && !plume::start(c"plume-apply-theme", None)
            {
                show_error(&app, "Не удалось обновить шрифт сеанса");
            }
        }
    ));
    handler_slot.replace(Some(id));
    dropdown.upcast()
}

fn mode_button(icon: &str, label: &str) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::new();
    let row = gtk::Box::new(Orientation::Horizontal, 8);
    row.set_halign(Align::Center);
    row.append(&gtk::Image::from_icon_name(icon));
    row.append(&gtk::Label::new(Some(label)));
    button.set_child(Some(&row));
    button
}

pub fn build_appearance_page(app: &Rc<SettingsApp>) -> gtk::ScrolledWindow {
    let (scroll, container) = settings_page();
    container.append(&make_section_title("Внешний вид"));

    let wall = gtk::Box::new(Orientation::Horizontal, 20);
    wall.add_css_class("ps-card");
    let wall_pic = gtk::Picture::new();
    wall.append(&wall_preview(&wall_pic, 200, 112));
    let options = gtk::Box::new(Orientation::Vertical, 8);
    options.set_valign(Align::Center);
    options.set_hexpand(true);
    options.append(&plume::label("Обои рабочего стола", "ps-card-title"));
    let wall_path_lbl = plume::label("", "ps-muted");
    wall_path_lbl.set_ellipsize(pango::EllipsizeMode::Middle);
    wall_path_lbl.set_max_width_chars(32);
    options.append(&wall_path_lbl);
    let buttons = gtk::Box::new(Orientation::Horizontal, 8);
    let gallery = gtk::MenuButton::new();
    gallery.set_label("Коллекция");
    gallery.set_create_popup_func(glib::clone!(
        #[weak]
        app,
        move |btn| populate_wallpapers(btn, &app)
    ));
    buttons.append(&gallery);
    let choose = gtk::Button::with_label("Из файла…");
    choose.add_css_class("ps-btn");
    choose.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| {
            let dlg = gtk::FileDialog::builder().title("Выбор обоев").build();
            dlg.set_filters(Some(&super::wallpaper_editor::wallpaper_file_filters()));
            let win = app.window.borrow().clone();
            dlg.open(win.as_ref(), gio::Cancellable::NONE, glib::clone!(
                #[weak]
                app,
                move |res| {
                    if let Ok(file) = res
                        && let Some(path) = file.path()
                    {
                        apply_wallpaper(&app, Some(&path.to_string_lossy()), true);
                    }
                }
            ));
        }
    ));
    buttons.append(&choose);
    let customize_wall = gtk::Button::with_label("Настроить…");
    customize_wall.add_css_class("ps-btn");
    customize_wall.set_tooltip_text(Some("Видео, GIF, эффекты, позиция, звук, плейлист"));
    customize_wall.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| {
            let app_cb = Rc::downgrade(&app);
            super::wallpaper_editor::open_wallpaper_editor(&app, move |_| {
                if let Some(app_cb) = app_cb.upgrade() {
                    app_cb.cur_wall.replace(None);
                    update_wall_preview(&app_cb);
                }
            });
        }
    ));
    buttons.append(&customize_wall);
    let pause_wall = gtk::Button::new();
    pause_wall.add_css_class("ps-btn");
    let sync_pause_btn = |btn: &gtk::Button| {
        let paused = plume::wallpaper::WallpaperConfig::load().paused;
        btn.set_icon_name(if paused {
            "media-playback-start-symbolic"
        } else {
            "media-playback-pause-symbolic"
        });
        btn.set_tooltip_text(Some(if paused {
            "Воспроизвести анимацию обоев"
        } else {
            "Поставить обои на паузу"
        }));
    };
    sync_pause_btn(&pause_wall);
    let app_pause = Rc::downgrade(app);
    pause_wall.connect_clicked(move |btn| {
        let mut cfg = plume::wallpaper::WallpaperConfig::load();
        cfg.paused = !cfg.paused;
        if let Err(err) = cfg.save() {
            if let Some(app) = app_pause.upgrade() {
                show_error(&app, &format!("Не удалось сохранить паузу обоев: {err}"));
            }
            return;
        }
        sync_pause_btn(btn);
    });
    buttons.append(&pause_wall);
    options.append(&buttons);
    wall.append(&options);
    container.append(&wall);
    app.wall_pic.replace(Some(wall_pic));
    app.wall_path_lbl.replace(Some(wall_path_lbl));
    update_wall_preview(app);
    if let Some(win) = app.window.borrow().as_ref() {
        let app_weak = Rc::downgrade(app);
        plume::watch(win, "wallpaper", move || {
            if let Some(app) = app_weak.upgrade() {
                update_wall_preview(&app);
            }
        });
        let pause_weak = pause_wall.downgrade();
        plume::watch(win, "wallpaper.ini", move || {
            if let Some(btn) = pause_weak.upgrade() {
                sync_pause_btn(&btn);
            }
        });
    }

    let style_picker_card = gtk::Box::new(Orientation::Vertical, 12);
    style_picker_card.add_css_class("ps-card");
    style_picker_card.append(&make_field_header(
        "Стиль системы",
        Some("Меняет форму окон, кнопки, панель, док, отступы, тени, размытие и типографику"),
    ));
    let style_flow = gtk::FlowBox::new();
    style_flow.set_selection_mode(gtk::SelectionMode::None);
    style_flow.set_homogeneous(true);
    style_flow.set_row_spacing(8);
    style_flow.set_column_spacing(8);
    style_flow.set_max_children_per_line(4);
    style_flow.set_min_children_per_line(2);

    let mut style_cards = Vec::with_capacity(plume::style::STYLES.len());
    let mut style_previews = Vec::with_capacity(plume::style::STYLES.len());
    let mut first_style_btn: Option<gtk::ToggleButton> = None;
    let current_style_id = app.style.borrow().clone();

    for spec in plume::style::STYLES {
        let btn = gtk::ToggleButton::new();
        btn.add_css_class("ps-style-card");
        if let Some(ref first) = first_style_btn {
            btn.set_group(Some(first));
        } else {
            first_style_btn = Some(btn.clone());
        }
        btn.set_active(spec.id == current_style_id);

        let inner = gtk::Box::new(Orientation::Vertical, 4);
        let preview = gtk::DrawingArea::new();
        preview.set_content_width(114);
        preview.set_content_height(56);
        let app_draw = Rc::downgrade(app);
        let spec_ref = spec;
        preview.set_draw_func(move |_, cr, w, h| {
            let light = app_draw
                .upgrade()
                .is_some_and(|a| is_effective_light(&a));
            draw_style_preview(cr, w, h, spec_ref, light);
        });
        inner.append(&preview);

        let title = plume::label(spec.name, "ps-style-name");
        title.set_xalign(0.0);
        let sub = plume::label(spec.subtitle, "ps-style-sub");
        sub.set_xalign(0.0);
        inner.append(&title);
        inner.append(&sub);
        btn.set_child(Some(&inner));

        let style_id = spec.id;
        btn.connect_toggled(glib::clone!(
            #[weak]
            app,
            move |b| {
                if b.is_active()
                    && !app.style_loading.get()
                    && app.style.borrow().as_str() != style_id
                {
                    apply_design_style(&app, style_id);
                }
            }
        ));
        style_flow.append(&btn);
        style_cards.push(btn);
        style_previews.push(preview);
    }
    style_picker_card.append(&style_flow);

    let dyn_switch = gtk::Switch::new();
    dyn_switch.set_active(app.dynamic_wallpaper.get());
    dyn_switch.connect_active_notify(glib::clone!(
        #[weak]
        app,
        move |sw| {
            if app.style_loading.get() {
                return;
            }
            let enabled = sw.is_active();
            if app.dynamic_wallpaper.get() != enabled {
                app.dynamic_wallpaper.set(enabled);
                let _ = save_and_apply_theme(&app);
            }
        }
    ));
    let dyn_row = setting_row(&style_picker_card, "Подбирать палитру из обоев", &dyn_switch);
    dyn_row.set_visible(plume::style::style_spec(&current_style_id).dynamic_from_wallpaper);
    container.append(&style_picker_card);

    app.style_cards.replace(style_cards);
    app.style_previews.replace(style_previews);
    app.dynamic_wall_row.replace(Some(dyn_row));
    app.dynamic_wall_switch.replace(Some(dyn_switch));

    let style = gtk::Box::new(Orientation::Vertical, 8);
    style.add_css_class("ps-card");
    let modes = gtk::Box::new(Orientation::Horizontal, 2);
    modes.add_css_class("ps-modes");
    modes.set_homogeneous(true);
    let btn_dark = mode_button("weather-clear-night-symbolic", "Тёмная");
    let btn_light = mode_button("weather-clear-symbolic", "Светлая");
    let btn_purple = mode_button("color-select-symbolic", "Фиолетовая");
    let btn_custom = mode_button("applications-graphics-symbolic", "Своя");
    btn_dark.set_group(Some(&btn_light));
    btn_purple.set_group(Some(&btn_light));
    btn_custom.set_group(Some(&btn_light));
    btn_dark.connect_toggled(glib::clone!(
        #[weak]
        app,
        move |btn| {
            if btn.is_active() && app.mode.borrow().as_str() != "dark" {
                app.mode.replace("dark".to_owned());
                if save_and_apply_theme(&app)
                    && let Err(err) = plume::sync_wallpaper_for_mode(false)
                {
                    show_error(&app, err.message());
                }
                update_wall_preview(&app);
            }
        }
    ));
    btn_light.connect_toggled(glib::clone!(
        #[weak]
        app,
        move |btn| {
            if btn.is_active() && app.mode.borrow().as_str() != "light" {
                app.mode.replace("light".to_owned());
                if save_and_apply_theme(&app)
                    && let Err(err) = plume::sync_wallpaper_for_mode(true)
                {
                    show_error(&app, err.message());
                }
                update_wall_preview(&app);
            }
        }
    ));
    btn_purple.connect_toggled(glib::clone!(
        #[weak]
        app,
        move |btn| {
            if btn.is_active() && app.mode.borrow().as_str() != "purple" {
                app.mode.replace("purple".to_owned());
                if save_and_apply_theme(&app)
                    && let Err(err) = plume::sync_wallpaper_for_mode(false)
                {
                    show_error(&app, err.message());
                }
                update_wall_preview(&app);
            }
        }
    ));
    btn_custom.connect_toggled(glib::clone!(
        #[weak]
        app,
        move |btn| {
            if btn.is_active() && app.mode.borrow().as_str() != "custom" {
                app.mode.replace("custom".to_owned());
                let is_light = plume::palette::is_light_tint(&app.tint.borrow());
                if save_and_apply_theme(&app)
                    && let Err(err) = plume::sync_wallpaper_for_mode(is_light)
                {
                    show_error(&app, err.message());
                }
                update_wall_preview(&app);
            }
        }
    ));
    modes.append(&btn_light);
    modes.append(&btn_dark);
    modes.append(&btn_purple);
    modes.append(&btn_custom);
    setting_row(&style, "Тема", &modes);

    let tint_controls = gtk::Box::new(Orientation::Horizontal, 8);
    tint_controls.set_valign(Align::Center);
    let tint_btn = gtk::Button::new();
    tint_btn.add_css_class("ps-swatch");
    tint_btn.add_css_class("ps-tint-btn");
    tint_btn.set_valign(Align::Center);
    if let Some(display) = gdk::Display::default() {
        let provider = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_USER + 5,
        );
        app.tint_css.replace(Some(provider));
    }
    let tint_pick = gtk::Button::with_label("Выбрать оттенок…");
    tint_pick.add_css_class("ps-btn");
    let open_tint_picker = glib::clone!(
        #[weak]
        app,
        move |_: &gtk::Button| {
            let dlg = gtk::ColorDialog::builder()
                .title("Основной цвет темы")
                .with_alpha(false)
                .build();
            let cur = gdk::RGBA::parse(app.tint.borrow().as_str())
                .unwrap_or_else(|_| gdk::RGBA::new(0.43, 0.16, 0.85, 1.0));
            let win = app.window.borrow().clone();
            dlg.choose_rgba(win.as_ref(), Some(&cur), gio::Cancellable::NONE, glib::clone!(
                #[weak]
                app,
                move |res| {
                    if let Ok(rgba) = res {
                        let r = clamp_byte(rgba.red() as f64 * 255.0);
                        let g = clamp_byte(rgba.green() as f64 * 255.0);
                        let b = clamp_byte(rgba.blue() as f64 * 255.0);
                        app.tint.replace(format!("#{r:02x}{g:02x}{b:02x}"));
                        app.mode.replace("custom".to_owned());
                        let is_light = plume::palette::is_light_tint(&app.tint.borrow());
                        if save_and_apply_theme(&app)
                            && let Err(err) = plume::sync_wallpaper_for_mode(is_light)
                        {
                            show_error(&app, err.message());
                        }
                        update_wall_preview(&app);
                    }
                }
            ));
        }
    );
    tint_btn.connect_clicked(open_tint_picker.clone());
    tint_pick.connect_clicked(open_tint_picker);
    tint_controls.append(&tint_btn);
    tint_controls.append(&tint_pick);
    let tint_row = setting_row(&style, "Свой цвет темы", &tint_controls);
    tint_row.set_visible(app.mode.borrow().as_str() == "custom");

    style.append(&gtk::Separator::new(Orientation::Horizontal));
    app.btn_dark.replace(Some(btn_dark));
    app.btn_light.replace(Some(btn_light));
    app.btn_purple.replace(Some(btn_purple));
    app.btn_custom.replace(Some(btn_custom));
    app.tint_btn.replace(Some(tint_btn));
    app.tint_row.replace(Some(tint_row));

    let colors = gtk::Box::new(Orientation::Horizontal, 8);
    let mut swatches = [const { None }; 6];
    for (i, (hex, name)) in ACCENT_PRESETS.iter().zip(ACCENT_NAMES).enumerate() {
        let sw = gtk::Button::from_icon_name("object-select-symbolic");
        sw.set_valign(Align::Center);
        sw.add_css_class("ps-swatch");
        sw.add_css_class(&format!("ps-swatch-{i}"));
        sw.set_tooltip_text(Some(name));
        sw.update_property(&[gtk::accessible::Property::Label(name)]);
        sw.connect_clicked(glib::clone!(
            #[weak]
            app,
            move |_| {
                if !app.accent.borrow().eq_ignore_ascii_case(hex) {
                    app.accent.replace((*hex).to_owned());
                    save_and_apply_theme(&app);
                }
            }
        ));
        colors.append(&sw);
        swatches[i] = Some(sw);
    }
    app.swatch_btns.replace(swatches);
    let custom = plume::icon_button(c"color-select-symbolic", c"Другой цвет");
    custom.add_css_class("ps-swatch");
    custom.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| {
            let dlg = gtk::ColorDialog::builder()
                .title("Выбор акцентного цвета")
                .with_alpha(false)
                .build();
            let cur = gdk::RGBA::parse(app.accent.borrow().as_str())
                .unwrap_or_else(|_| gdk::RGBA::new(0.18, 0.50, 0.90, 1.0));
            let win = app.window.borrow().clone();
            dlg.choose_rgba(win.as_ref(), Some(&cur), gio::Cancellable::NONE, glib::clone!(
                #[weak]
                app,
                move |res| {
                    if let Ok(rgba) = res {
                        let r = clamp_byte(rgba.red() as f64 * 255.0);
                        let g = clamp_byte(rgba.green() as f64 * 255.0);
                        let b = clamp_byte(rgba.blue() as f64 * 255.0);
                        app.accent.replace(format!("#{r:02x}{g:02x}{b:02x}"));
                        save_and_apply_theme(&app);
                    }
                }
            ));
        }
    ));
    colors.append(&custom);
    app.custom_swatch.replace(Some(custom));
    setting_row(&style, "Акцентный цвет", &colors);
    style.append(&gtk::Separator::new(Orientation::Horizontal));
    setting_row(&style, "Шрифт интерфейса", &font_chooser(app));
    style.append(&gtk::Separator::new(Orientation::Horizontal));

    let icons = gtk::Switch::new();
    let visible = plume::pref(c"desktop.ini", c"show_icons", c"false");
    icons.set_active(visible == "true");
    let icon_sig = Rc::new(std::cell::RefCell::new(None::<glib::SignalHandlerId>));
    let icon_sig_copy = icon_sig.clone();
    let id = icons.connect_active_notify(glib::clone!(
        #[weak]
        app,
        move |sw| {
            let show = sw.is_active();
            if plume::set_pref(
                c"desktop.ini",
                c"show_icons",
                if show { c"true" } else { c"false" },
            )
            .is_err()
            {
                if let Some(id) = icon_sig_copy.borrow().as_ref() {
                    sw.block_signal(id);
                }
                sw.set_active(!show);
                if let Some(id) = icon_sig_copy.borrow().as_ref() {
                    sw.unblock_signal(id);
                }
                show_error(&app, "Не удалось сохранить настройки рабочего стола");
            }
        }
    ));
    icon_sig.replace(Some(id));
    setting_row(&style, "Значки на рабочем столе", &icons);
    container.append(&style);

    let win_card = gtk::Box::new(Orientation::Vertical, 8);
    win_card.add_css_class("ps-card");
    win_card.append(&make_field_header("Окна", None));
    let win_ini = fs::read_to_string(config_dir().join("windows.ini")).unwrap_or_default();
    let win_get = |key: &str| -> Option<String> {
        win_ini
            .lines()
            .filter_map(|l| l.split_once('='))
            .rev()
            .find(|(k, _)| k.trim() == key)
            .map(|(_, v)| v.trim().to_owned())
    };
    let win_num = |key: &str, fallback: f64, low: f64, high: f64| -> f64 {
        win_get(key)
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(fallback)
            .clamp(low, high)
    };
    let initial_shape = normalize_window_shape(win_get("shape").as_deref());
    let initial_rev = win_num("shape_mask_rev", 0.0, 0.0, 2_000_000_000.0).round() as i64;
    app.win_mask_rev.set(initial_rev);

    let win_active_opacity = gtk::Scale::with_range(Orientation::Horizontal, 20.0, 100.0, 1.0);
    win_active_opacity.set_size_request(208, -1);
    win_active_opacity.set_value(win_num("active_opacity", 100.0, 20.0, 100.0));
    format_units_scale(&win_active_opacity, "%");
    setting_row(&win_card, "Непрозрачность активного окна", &win_active_opacity);

    let win_inactive_opacity = gtk::Scale::with_range(Orientation::Horizontal, 20.0, 100.0, 1.0);
    win_inactive_opacity.set_size_request(208, -1);
    win_inactive_opacity.set_value(win_num("inactive_opacity", 100.0, 20.0, 100.0));
    format_units_scale(&win_inactive_opacity, "%");
    setting_row(&win_card, "Непрозрачность фоновых окон", &win_inactive_opacity);

    win_card.append(&gtk::Separator::new(Orientation::Horizontal));

    let shape_modes = gtk::Box::new(Orientation::Horizontal, 2);
    shape_modes.add_css_class("ps-modes");
    let win_shape_sharp = gtk::ToggleButton::with_label("Прямые углы");
    let win_shape_rounded = gtk::ToggleButton::with_label("Скругление");
    let win_shape_custom = gtk::ToggleButton::with_label("Своя форма");
    win_shape_rounded.set_group(Some(&win_shape_sharp));
    win_shape_custom.set_group(Some(&win_shape_sharp));
    match initial_shape {
        "sharp" => win_shape_sharp.set_active(true),
        "custom" => win_shape_custom.set_active(true),
        _ => win_shape_rounded.set_active(true),
    }
    shape_modes.append(&win_shape_sharp);
    shape_modes.append(&win_shape_rounded);
    shape_modes.append(&win_shape_custom);
    setting_row(&win_card, "Форма окон", &shape_modes);

    let win_radius_scale = gtk::Scale::with_range(Orientation::Horizontal, 2.0, 48.0, 1.0);
    win_radius_scale.set_size_request(208, -1);
    win_radius_scale.set_value(win_num("corner_radius", 12.0, 2.0, 48.0));
    format_units_scale(&win_radius_scale, " px");
    let win_radius_row = setting_row(&win_card, "Радиус скругления", &win_radius_scale);

    let win_mask_preview = gtk::Picture::new();
    win_mask_preview.set_size_request(56, 56);
    win_mask_preview.set_content_fit(gtk::ContentFit::Contain);
    let edit_shape_btn = gtk::Button::with_label("Редактировать форму…");
    edit_shape_btn.add_css_class("ps-btn");
    let custom_controls = gtk::Box::new(Orientation::Horizontal, 8);
    custom_controls.set_valign(Align::Center);
    custom_controls.append(&win_mask_preview);
    custom_controls.append(&edit_shape_btn);
    let win_custom_row = setting_row(&win_card, "Контур окна", &custom_controls);

    let win_footer = gtk::Box::new(Orientation::Horizontal, 8);
    let win_status_label = plume::label("Изменения применяются сразу", "ps-muted");
    win_status_label.set_xalign(0.0);
    win_status_label.set_wrap(true);
    win_status_label.set_hexpand(true);
    let win_reset_btn = gtk::Button::with_label("Сбросить настройки окон");
    win_reset_btn.add_css_class("ps-btn");
    win_reset_btn.set_valign(Align::Center);
    win_footer.append(&win_status_label);
    win_footer.append(&win_reset_btn);
    win_card.append(&win_footer);
    container.append(&win_card);

    app.win_active_opacity.replace(Some(win_active_opacity.clone()));
    app.win_inactive_opacity.replace(Some(win_inactive_opacity.clone()));
    app.win_shape_sharp.replace(Some(win_shape_sharp.clone()));
    app.win_shape_rounded.replace(Some(win_shape_rounded.clone()));
    app.win_shape_custom.replace(Some(win_shape_custom.clone()));
    app.win_radius_row.replace(Some(win_radius_row));
    app.win_radius_scale.replace(Some(win_radius_scale.clone()));
    app.win_custom_row.replace(Some(win_custom_row));
    app.win_mask_preview.replace(Some(win_mask_preview));
    app.win_status_label.replace(Some(win_status_label));
    update_window_shape_rows(app);
    refresh_window_mask_preview(app, None);

    win_active_opacity.connect_value_changed(glib::clone!(
        #[weak]
        app,
        move |_| schedule_windows_apply(&app, false)
    ));
    win_inactive_opacity.connect_value_changed(glib::clone!(
        #[weak]
        app,
        move |_| schedule_windows_apply(&app, false)
    ));
    win_radius_scale.connect_value_changed(glib::clone!(
        #[weak]
        app,
        move |_| schedule_windows_apply(&app, false)
    ));
    for btn in [&win_shape_sharp, &win_shape_rounded] {
        btn.connect_toggled(glib::clone!(
            #[weak]
            app,
            move |b| {
                if b.is_active() {
                    update_window_shape_rows(&app);
                    schedule_windows_apply(&app, true);
                }
            }
        ));
    }
    win_shape_custom.connect_toggled(glib::clone!(
        #[weak]
        app,
        move |b| {
            if !b.is_active() || app.win_loading.get() {
                return;
            }
            update_window_shape_rows(&app);
            let has_mask = valid_shape_mask_path(Some(
                shape_editor::default_mask_path().to_string_lossy().as_ref(),
            ))
            .is_some();
            if has_mask {
                schedule_windows_apply(&app, true);
            } else {
                app.win_loading.set(true);
                if let Some(rounded) = app.win_shape_rounded.borrow().as_ref() {
                    rounded.set_active(true);
                }
                app.win_loading.set(false);
                update_window_shape_rows(&app);
                if let Some(lbl) = app.win_status_label.borrow().as_ref() {
                    lbl.set_text("Нарисуйте и сохраните форму окна");
                }
                open_custom_shape_dialog(&app);
            }
        }
    ));
    edit_shape_btn.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| open_custom_shape_dialog(&app)
    ));
    win_reset_btn.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| {
            app.win_loading.set(true);
            if let Some(s) = app.win_active_opacity.borrow().as_ref() {
                s.set_value(100.0);
            }
            if let Some(s) = app.win_inactive_opacity.borrow().as_ref() {
                s.set_value(100.0);
            }
            if let Some(s) = app.win_radius_scale.borrow().as_ref() {
                s.set_value(12.0);
            }
            if let Some(b) = app.win_shape_rounded.borrow().as_ref() {
                b.set_active(true);
            }
            app.win_loading.set(false);
            update_window_shape_rows(&app);
            schedule_windows_apply(&app, true);
        }
    ));

    apply_window_css(app);

    let panel = gtk::Box::new(Orientation::Vertical, 8);
    panel.add_css_class("ps-card");
    let panel_head = gtk::Box::new(Orientation::Horizontal, 8);
    let panel_head_text = make_field_header("Панель и док", None);
    panel_head_text.set_hexpand(true);
    panel_head.append(&panel_head_text);
    let open_customizer = gtk::Button::with_label("Конструктор панели…");
    open_customizer.add_css_class("ps-btn");
    open_customizer.set_valign(Align::Center);
    open_customizer.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| {
            let app_cb = Rc::downgrade(&app);
            super::panel_editor::open_panel_editor(&app, move |saved| {
                let Some(app_cb) = app_cb.upgrade() else {
                    return;
                };
                sync_panel_widgets_from_cfg(&app_cb, saved);
                if let Some(lbl) = app_cb.panel_status_label.borrow().as_ref() {
                    lbl.set_text("Настройки панели сохранены");
                }
                if let Some(btn) = app_cb.apply_panel.borrow().as_ref() {
                    btn.set_sensitive(false);
                }
            });
        }
    ));
    panel_head.append(&open_customizer);
    panel.append(&panel_head);
    let panel_position = gtk::DropDown::from_strings(&["Сверху", "Снизу", "Слева", "Справа"]);
    panel_position.set_selected(plume::panel_edge() as u32);
    panel_position.connect_selected_notify(glib::clone!(
        #[weak]
        app,
        move |_| on_panel_modified(&app)
    ));
    setting_row(&panel, "Положение панели", &panel_position);
    let panel_logo_preview = gtk::Image::new();
    panel_logo_preview.set_pixel_size(24);
    let panel_logo = gtk::DropDown::from_strings(PANEL_LOGO_LABELS);
    let saved_logo = plume::pref(c"panel.ini", c"logo", c"mono");
    let logo_idx = PANEL_LOGO_IDS
        .iter()
        .position(|id| *id == saved_logo)
        .unwrap_or(0);
    panel_logo.set_selected(logo_idx as u32);
    panel_logo.connect_selected_notify(glib::clone!(
        #[weak]
        app,
        move |_| {
            update_logo_preview(&app);
            on_panel_modified(&app);
        }
    ));
    let logo_row = gtk::Box::new(Orientation::Horizontal, 10);
    logo_row.set_valign(Align::Center);
    logo_row.append(&panel_logo_preview);
    logo_row.append(&panel_logo);
    setting_row(&panel, "Логотип панели", &logo_row);

    let saved_logo_file = plume::pref(c"panel.ini", c"logo_file", c"");
    if let Some(valid) = valid_custom_logo_path(Some(&saved_logo_file)) {
        app.panel_logo_file
            .replace(Some(valid.to_string_lossy().into_owned()));
    }
    let logo_file_label = plume::label("Файл не выбран", "ps-muted");
    logo_file_label.set_ellipsize(pango::EllipsizeMode::Middle);
    logo_file_label.set_max_width_chars(22);
    let logo_choose = gtk::Button::with_label("Из файла…");
    logo_choose.add_css_class("ps-btn");
    logo_choose.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| {
            let dlg = gtk::FileDialog::builder()
                .title("Выбор логотипа панели")
                .build();
            let flt = gtk::FileFilter::new();
            flt.set_name(Some("Изображения (SVG, PNG, JPG, WebP)"));
            flt.add_mime_type("image/svg+xml");
            flt.add_mime_type("image/png");
            flt.add_mime_type("image/jpeg");
            flt.add_mime_type("image/webp");
            let filters = gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&flt);
            dlg.set_filters(Some(&filters));
            let win = app.window.borrow().clone();
            dlg.open(
                win.as_ref(),
                gio::Cancellable::NONE,
                glib::clone!(
                    #[weak]
                    app,
                    move |res| {
                        if let Ok(file) = res
                            && let Some(path) = file.path()
                        {
                            let path_str = path.to_string_lossy().into_owned();
                            if valid_custom_logo_path(Some(&path_str)).is_some()
                                && gdk_pixbuf::Pixbuf::file_info(&path).is_some()
                            {
                                app.panel_logo_file.replace(Some(path_str));
                                update_logo_preview(&app);
                                on_panel_modified(&app);
                            } else {
                                show_error(
                                    &app,
                                    "Не удалось прочитать изображение для логотипа (поддерживаются SVG, PNG, JPG, WebP до 16 МиБ)",
                                );
                            }
                        }
                    }
                ),
            );
        }
    ));
    let logo_custom_controls = gtk::Box::new(Orientation::Horizontal, 8);
    logo_custom_controls.set_valign(Align::Center);
    logo_custom_controls.append(&logo_file_label);
    logo_custom_controls.append(&logo_choose);
    let panel_logo_custom_row = setting_row(&panel, "Файл логотипа", &logo_custom_controls);

    let panel_cfg = plume::panel::PanelConfig::load();
    let panel_memory = gtk::Switch::new();
    panel_memory.set_active(panel_cfg.contains_module("memory"));
    panel_memory.connect_active_notify(glib::clone!(
        #[weak]
        app,
        move |_| on_panel_modified(&app)
    ));
    setting_row(&panel, "Показывать загрузку ОЗУ", &panel_memory);
    let panel_scale = panel_slider(app, &panel, "Масштаб панели", "scale", 75.0, 150.0);
    let panel_opacity = panel_slider(app, &panel, "Непрозрачность панели", "opacity", 20.0, 100.0);

    panel.append(&gtk::Separator::new(Orientation::Horizontal));
    panel.append(&plume::label("Док", "ps-card-title"));

    let dock_enabled = gtk::Switch::new();
    dock_enabled.set_active(panel_cfg.dock_enabled);
    dock_enabled.connect_active_notify(glib::clone!(
        #[weak]
        app,
        move |_| on_panel_modified(&app)
    ));
    setting_row(&panel, "Показывать док", &dock_enabled);

    let dock_position = gtk::DropDown::from_strings(plume::panel::DOCK_POSITION_LABELS);
    let dp_idx = plume::panel::DOCK_POSITIONS
        .iter()
        .position(|p| *p == panel_cfg.dock_position)
        .unwrap_or(0) as u32;
    dock_position.set_selected(dp_idx);
    dock_position.connect_selected_notify(glib::clone!(
        #[weak]
        app,
        move |_| on_panel_modified(&app)
    ));
    setting_row(&panel, "Положение дока", &dock_position);

    let dock_shape = gtk::DropDown::from_strings(plume::panel::DOCK_SHAPE_LABELS);
    let ds_idx = plume::panel::DOCK_SHAPES
        .iter()
        .position(|s| *s == panel_cfg.dock_shape)
        .unwrap_or(0) as u32;
    dock_shape.set_selected(ds_idx);
    dock_shape.connect_selected_notify(glib::clone!(
        #[weak]
        app,
        move |_| {
            update_dock_shape_rows(&app);
            on_panel_modified(&app);
        }
    ));
    setting_row(&panel, "Форма дока", &dock_shape);

    let dock_radius = gtk::Scale::with_range(Orientation::Horizontal, 0.0, 48.0, 1.0);
    dock_radius.set_size_request(208, -1);
    dock_radius.set_value(panel_cfg.dock_radius as f64);
    format_units_scale(&dock_radius, " px");
    dock_radius.connect_value_changed(glib::clone!(
        #[weak]
        app,
        move |_| on_panel_modified(&app)
    ));
    let dock_radius_row = setting_row(&panel, "Радиус скругления дока", &dock_radius);

    let dock_margin = gtk::Scale::with_range(Orientation::Horizontal, 0.0, 24.0, 1.0);
    dock_margin.set_size_request(208, -1);
    dock_margin.set_value(panel_cfg.dock_margin as f64);
    format_units_scale(&dock_margin, " px");
    dock_margin.connect_value_changed(glib::clone!(
        #[weak]
        app,
        move |_| on_panel_modified(&app)
    ));
    let dock_margin_row = setting_row(&panel, "Отступ дока от края", &dock_margin);

    let dock_autohide = gtk::Switch::new();
    dock_autohide.set_active(panel_cfg.dock_autohide);
    dock_autohide.connect_active_notify(glib::clone!(
        #[weak]
        app,
        move |_| on_panel_modified(&app)
    ));
    setting_row(&panel, "Автоматически скрывать док", &dock_autohide);

    let dock_icon_size = gtk::Scale::with_range(Orientation::Horizontal, 24.0, 64.0, 2.0);
    dock_icon_size.set_value(panel_cfg.dock_icon_size as f64);
    dock_icon_size.set_draw_value(true);
    dock_icon_size.set_value_pos(gtk::PositionType::Right);
    dock_icon_size.set_hexpand(true);
    dock_icon_size.set_width_request(180);
    dock_icon_size.set_format_value_func(|_, v| format!("{:.0} px", v));
    dock_icon_size.connect_value_changed(glib::clone!(
        #[weak]
        app,
        move |_| on_panel_modified(&app)
    ));
    setting_row(&panel, "Размер иконок дока", &dock_icon_size);

    let dock_opacity = panel_slider(app, &panel, "Непрозрачность дока", "dock_opacity", 20.0, 100.0);

    let taskbar_when_dock_hidden = gtk::Switch::new();
    taskbar_when_dock_hidden.set_active(panel_cfg.taskbar_only_when_dock_hidden);
    taskbar_when_dock_hidden.connect_active_notify(glib::clone!(
        #[weak]
        app,
        move |_| on_panel_modified(&app)
    ));
    setting_row(
        &panel,
        "Открытые окна в панели только когда док скрыт",
        &taskbar_when_dock_hidden,
    );

    panel.append(&gtk::Separator::new(Orientation::Horizontal));
    panel.append(&plume::label("Меню приложений", "ps-card-title"));
    let launcher_scale = panel_slider(app, &panel, "Масштаб", "launcher_scale", 75.0, 150.0);
    let launcher_opacity = panel_slider(app, &panel, "Непрозрачность", "launcher_opacity", 20.0, 100.0);

    panel.append(&gtk::Separator::new(Orientation::Horizontal));
    panel.append(&plume::label("Быстрые настройки", "ps-card-title"));
    let ini_text = fs::read_to_string(config_dir().join("panel.ini")).unwrap_or_default();
    let individual_initial = plume::parse_popup_individual_mode(&ini_text);
    let global_scale_val = panel_cfg.popup_scale as f64;
    let global_opacity_val = panel_cfg.popup_opacity as f64;

    let mode_box = gtk::Box::new(Orientation::Horizontal, 8);
    mode_box.set_valign(Align::Center);
    let mode_global_lbl = plume::label("Общий", if individual_initial { "ps-muted" } else { "" });
    let popup_mode_switch = gtk::Switch::new();
    popup_mode_switch.set_active(individual_initial);
    popup_mode_switch.set_tooltip_text(Some("Влево — общие настройки, вправо — отдельно для каждого окна"));
    popup_mode_switch.update_property(&[gtk::accessible::Property::Label("Режим быстрых настроек")]);
    let mode_individual_lbl = plume::label(
        "По отдельности",
        if individual_initial { "" } else { "ps-muted" },
    );
    mode_box.append(&mode_global_lbl);
    mode_box.append(&popup_mode_switch);
    mode_box.append(&mode_individual_lbl);
    setting_row(&panel, "Режим настройки", &mode_box);

    let global_box = gtk::Box::new(Orientation::Vertical, 8);
    let popup_scale = percent_scale(75.0, 150.0, global_scale_val);
    let popup_opacity = percent_scale(20.0, 100.0, global_opacity_val);
    setting_row(&global_box, "Общий масштаб", &popup_scale);
    setting_row(&global_box, "Общая непрозрачность", &popup_opacity);
    global_box.set_visible(!individual_initial);
    panel.append(&global_box);

    let individual_box = gtk::Box::new(Orientation::Vertical, 8);
    const POPUPS: &[(&str, &str)] = &[
        ("net", "Сеть и Bluetooth"),
        ("audio", "Звук"),
        ("control", "Быстрые настройки"),
        ("power", "Меню питания"),
    ];
    let mut scales_arr = [const { None }; 4];
    let mut opacities_arr = [const { None }; 4];
    for (i, (_id, title)) in POPUPS.iter().enumerate() {
        if i > 0 {
            individual_box.append(&gtk::Separator::new(Orientation::Horizontal));
        }
        individual_box.append(&plume::label(title, "ps-muted"));
        let sc = percent_scale(75.0, 150.0, panel_cfg.popup_scales[i] as f64);
        let op = percent_scale(20.0, 100.0, panel_cfg.popup_opacities[i] as f64);
        setting_row(&individual_box, "Масштаб", &sc);
        setting_row(&individual_box, "Непрозрачность", &op);
        sc.connect_value_changed(glib::clone!(
            #[weak]
            app,
            move |_| on_panel_modified(&app)
        ));
        op.connect_value_changed(glib::clone!(
            #[weak]
            app,
            move |_| on_panel_modified(&app)
        ));
        scales_arr[i] = Some(sc);
        opacities_arr[i] = Some(op);
    }
    individual_box.set_visible(individual_initial);
    panel.append(&individual_box);

    popup_scale.connect_value_changed(glib::clone!(
        #[weak]
        app,
        move |_| on_panel_modified(&app)
    ));
    popup_opacity.connect_value_changed(glib::clone!(
        #[weak]
        app,
        move |_| on_panel_modified(&app)
    ));
    popup_mode_switch.connect_active_notify(glib::clone!(
        #[weak]
        app,
        #[weak]
        global_box,
        #[weak]
        individual_box,
        #[weak]
        mode_global_lbl,
        #[weak]
        mode_individual_lbl,
        move |sw| {
            let individual = sw.is_active();
            global_box.set_visible(!individual);
            individual_box.set_visible(individual);
            if individual {
                mode_global_lbl.add_css_class("ps-muted");
                mode_individual_lbl.remove_css_class("ps-muted");
            } else {
                mode_global_lbl.remove_css_class("ps-muted");
                mode_individual_lbl.add_css_class("ps-muted");
            }
            on_panel_modified(&app);
        }
    ));

    let actions = gtk::Box::new(Orientation::Horizontal, 8);
    let panel_status_label = plume::label("Док расположен у противоположного края", "ps-muted");
    panel_status_label.set_wrap(true);
    panel_status_label.set_hexpand(true);
    actions.append(&panel_status_label);
    let apply_panel = gtk::Button::with_label("Применить");
    apply_panel.add_css_class("ps-btn-primary");
    apply_panel.set_sensitive(false);
    apply_panel.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| on_panel_apply(&app)
    ));
    actions.append(&apply_panel);
    panel.append(&actions);
    container.append(&panel);

    app.panel_position.replace(Some(panel_position));
    app.panel_logo.replace(Some(panel_logo));
    app.panel_logo_preview.replace(Some(panel_logo_preview));
    app.panel_logo_file_label.replace(Some(logo_file_label));
    app.panel_logo_custom_row.replace(Some(panel_logo_custom_row));
    update_logo_preview(app);
    app.panel_memory.replace(Some(panel_memory));
    app.panel_scale.replace(Some(panel_scale));
    app.panel_opacity.replace(Some(panel_opacity));
    app.dock_enabled.replace(Some(dock_enabled));
    app.dock_position.replace(Some(dock_position));
    app.dock_shape.replace(Some(dock_shape));
    app.dock_radius_row.replace(Some(dock_radius_row));
    app.dock_radius.replace(Some(dock_radius));
    app.dock_margin_row.replace(Some(dock_margin_row));
    app.dock_margin.replace(Some(dock_margin));
    update_dock_shape_rows(app);
    app.dock_autohide.replace(Some(dock_autohide));
    app.dock_icon_size.replace(Some(dock_icon_size));
    app.dock_opacity.replace(Some(dock_opacity));
    app.taskbar_when_dock_hidden.replace(Some(taskbar_when_dock_hidden));
    app.launcher_scale.replace(Some(launcher_scale));
    app.launcher_opacity.replace(Some(launcher_opacity));
    app.popup_mode_switch.replace(Some(popup_mode_switch));
    app.popup_scale.replace(Some(popup_scale));
    app.popup_opacity.replace(Some(popup_opacity));
    app.popup_scales.replace(scales_arr);
    app.popup_opacities.replace(opacities_arr);
    app.panel_status_label.replace(Some(panel_status_label));
    app.apply_panel.replace(Some(apply_panel));

    let prof_card = gtk::Box::new(Orientation::Vertical, 12);
    prof_card.add_css_class("ps-card");
    prof_card.append(&make_field_header("Сохранённые темы", None));
    let profiles_flow = gtk::FlowBox::new();
    profiles_flow.set_selection_mode(gtk::SelectionMode::None);
    profiles_flow.set_row_spacing(8);
    profiles_flow.set_column_spacing(8);
    profiles_flow.set_max_children_per_line(6);
    prof_card.append(&profiles_flow);

    let save_row = gtk::Box::new(Orientation::Horizontal, 8);
    let profile_entry = gtk::Entry::new();
    profile_entry.add_css_class("ps-entry");
    profile_entry.set_placeholder_text(Some("Название темы"));
    profile_entry.set_hexpand(true);
    let save_btn = gtk::Button::with_label("Сохранить тему");
    save_btn.add_css_class("ps-btn");
    save_btn.connect_clicked(glib::clone!(
        #[weak]
        app,
        move |_| {
            let Some(entry) = app.profile_entry.borrow().clone() else {
                return;
            };
            let name = entry.text().replace(['\r', '\n'], " ").trim().to_owned();
            if name.is_empty() {
                return;
            }
            let stamp = glib::real_time();
            let fpath = themes_dir().join(format!("theme-{stamp}.ini"));
            let wall_raw = fs::read_to_string(config_dir().join("wallpaper"))
                .ok()
                .map(|s| s.trim().to_owned())
                .unwrap_or_default();
            let wall = if wall_raw.contains(['\r', '\n', '\0']) {
                String::new()
            } else {
                wall_raw
            };
            let logo = current_panel_logo(&app);
            let mut body = format!(
                "name={name}\nstyle={}\ndynamic_wallpaper={}\nmode={}\naccent={}\ntint={}\nwallpaper={wall}\nlogo={logo}\n",
                app.style.borrow(),
                if app.dynamic_wallpaper.get() { "true" } else { "false" },
                app.mode.borrow(),
                app.accent.borrow(),
                app.tint.borrow(),
            );
            if logo == "custom"
                && let Some(path) = valid_custom_logo_path(app.panel_logo_file.borrow().as_deref())
            {
                body.push_str(&format!("logo_file={}\n", path.to_string_lossy()));
            }
            let panel_ini = plume::panel::PanelConfig::load().to_ini();
            body.push_str("\n[panel]\n");
            body.push_str(&panel_ini);
            if let Ok(win_ini) = fs::read_to_string(config_dir().join("windows.ini"))
                && !win_ini.trim().is_empty()
            {
                body.push_str("\n[windows]\n");
                body.push_str(&win_ini);
                if !win_ini.ends_with('\n') {
                    body.push('\n');
                }
            }
            if let Err(err) = super::model::write_private_file(&fpath, &body) {
                show_error(&app, &err.to_string());
                return;
            }
            entry.set_text("");
            refresh_profiles_ui(&app);
        }
    ));
    save_row.append(&profile_entry);
    save_row.append(&save_btn);
    prof_card.append(&save_row);
    container.append(&prof_card);

    app.profiles_flow.replace(Some(profiles_flow));
    app.profile_entry.replace(Some(profile_entry));
    refresh_profiles_ui(app);
    scroll
}
