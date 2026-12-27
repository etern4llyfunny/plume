//! Full interactive Waybar panel customizer dialog for Plume Settings.

use super::{SettingsApp, widgets::setting_row};
use gtk::{Orientation, cairo, gdk, gio, glib, pango, prelude::*};
use plume::panel::{
    ALL_MODULES, CLOCK_STYLE_LABELS, CLOCK_STYLES, CPU_STYLE_LABELS, CPU_STYLES,
    FONT_WEIGHT_LABELS, FONT_WEIGHTS, MEMORY_STYLE_LABELS, MEMORY_STYLES, PANEL_POSITION_LABELS,
    PANEL_POSITIONS, PANEL_PRESETS, PANEL_STYLE_LABELS, PANEL_STYLES, PanelConfig,
    SEPARATOR_STYLE_LABELS, SEPARATOR_STYLES, TASKBAR_MODE_LABELS, TASKBAR_MODES,
    WS_ACTIVE_LABELS, WS_ACTIVES, WS_STYLE_LABELS, WS_STYLES, apply_preset, load_custom_css,
    module_meta, save_custom_css, separator_glyph,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

struct EditorState {
    cfg: RefCell<PanelConfig>,
    css_buf: gtk::TextBuffer,
    preview: gtk::DrawingArea,
    modules_box: gtk::Box,
    status_lbl: gtk::Label,
    syncing: Cell<bool>,
    on_saved: Box<dyn Fn(&PanelConfig)>,
    // Theme fallback colors for preview rendering.
    theme_base: String,
    theme_fg: String,
    theme_accent: String,
    theme_border: String,
    // Control handles for refreshing after preset/reset.
    refresh_controls: RefCell<Option<Rc<dyn Fn()>>>,
}

fn parse_rgb(hex: &str, fallback: (f64, f64, f64)) -> (f64, f64, f64) {
    let b = hex.as_bytes();
    if b.len() != 7 || b[0] != b'#' {
        return fallback;
    }
    let ch = |i: usize| {
        u8::from_str_radix(&hex[i..i + 2], 16)
            .map(|v| v as f64 / 255.0)
            .unwrap_or(0.0)
    };
    (ch(1), ch(3), ch(5))
}

fn rounded_rect_path(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.clamp(0.0, (w * 0.5).min(h * 0.5));
    if r <= 0.5 {
        cr.rectangle(x, y, w, h);
        return;
    }
    let pi = std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -pi * 0.5, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, pi * 0.5);
    cr.arc(x + r, y + h - r, r, pi * 0.5, pi);
    cr.arc(x + r, y + r, r, pi, pi * 1.5);
    cr.close_path();
}

enum PreviewContent {
    Icon(&'static str),
    Text(String),
    IconText(&'static str, String),
}

fn preview_icon(id: &str, cfg: &PanelConfig) -> Option<&'static str> {
    match id {
        "network" if cfg.network_style != "full" => Some("network-wireless-signal-excellent-symbolic"),
        "audio" if cfg.audio_style == "icon" => Some("audio-volume-high-symbolic"),
        "battery" if cfg.battery_style == "icon" => Some("battery-level-90-symbolic"),
        "tray" => Some("view-more-horizontal-symbolic"),
        "settings" => Some("preferences-system-symbolic"),
        "power" => Some("system-shutdown-symbolic"),
        _ => None,
    }
}

fn preview_module_content(id: &str, cfg: &PanelConfig) -> PreviewContent {
    if id == "taskbar" {
        return match cfg.taskbar_mode() {
            "icons" => PreviewContent::Icon("utilities-terminal-symbolic"),
            "both" => PreviewContent::IconText("utilities-terminal-symbolic", "Терминал".to_owned()),
            _ => PreviewContent::Text("Терминал".to_owned()),
        };
    }
    if let Some(icon) = preview_icon(id, cfg) {
        return PreviewContent::Icon(icon);
    }
    PreviewContent::Text(preview_module_text(id, cfg))
}

fn preview_module_text(id: &str, cfg: &PanelConfig) -> String {
    match id {
        "launcher" => {
            if cfg.launcher_only_text && !cfg.launcher_text.is_empty() {
                cfg.launcher_text.clone()
            } else if !cfg.launcher_text.is_empty() {
                format!("Plume · {}", cfg.launcher_text)
            } else {
                "Plume".to_owned()
            }
        }
        "workspaces" => match cfg.ws_style.as_str() {
            "dots" => "● ○ ○".to_owned(),
            "bars" => "— - -".to_owned(),
            "diamonds" => "◆ ◇ ◇".to_owned(),
            "roman" => "I II III".to_owned(),
            _ => "1  2  3".to_owned(),
        },
        "clock" => match cfg.clock_style.as_str() {
            "time" => "14:32".to_owned(),
            "seconds" => "14:32:07".to_owned(),
            "date_time" => "26.12 14:32".to_owned(),
            "full" => "Сб, 26 дек 14:32:07".to_owned(),
            "custom" if !cfg.clock_format.is_empty() => "14:32".to_owned(),
            _ => "Сб, 26 дек 14:32".to_owned(),
        },
        "memory" => match cfg.memory_style.as_str() {
            "icon" => "RAM 42%".to_owned(),
            "percent" => "42%".to_owned(),
            "gib" => "6,7/16 ГиБ".to_owned(),
            "custom" if !cfg.memory_format.is_empty() => "42%".to_owned(),
            _ => "ОЗУ 42%".to_owned(),
        },
        "cpu" => match cfg.cpu_style.as_str() {
            "icon" => "CPU 14%".to_owned(),
            "percent" => "14%".to_owned(),
            _ => "ЦП 14%".to_owned(),
        },
        "temperature" => "48°C".to_owned(),
        "disk" => "31%".to_owned(),
        "network" => "Wi-Fi Home".to_owned(),
        "audio" => "65%".to_owned(),
        "backlight" => "80%".to_owned(),
        "battery" => "92%".to_owned(),
        "kbd" => "RU".to_owned(),
        "privacy" => "●".to_owned(),
        "sep1" | "sep2" => {
            let g = separator_glyph(&cfg.separator_style);
            if g.is_empty() { "|" } else { g }.to_owned()
        }
        _ => module_meta(id).map(|m| m.short).unwrap_or(id).to_owned(),
    }
}

// Centre the middle group when possible. If all three groups cannot fit,
// shrink the whole row uniformly so the icons keep their proportions.
fn preview_layout(available: f64, widths: [f64; 3], gap: f64) -> (f64, f64, f64) {
    let [left, middle, right] = widths;
    let span = available.max(left + middle + right + 2.0 * gap);
    let center_x = ((span - middle) * 0.5)
        .max(left + gap)
        .min(span - right - gap - middle);
    (available / span, center_x, span - right)
}

fn draw_panel_preview(state: &EditorState, cr: &cairo::Context, width: i32, height: i32) {
    let w = width.max(100) as f64;
    let h = height.max(48) as f64;
    let cfg = state.cfg.borrow();

    let bg_rgb = parse_rgb(
        if cfg.bg_color.is_empty() { &state.theme_base } else { &cfg.bg_color },
        (0.09, 0.10, 0.11),
    );
    let mod_rgb = parse_rgb(
        if cfg.module_bg.is_empty() {
            if cfg.bg_color.is_empty() { &state.theme_base } else { &cfg.bg_color }
        } else {
            &cfg.module_bg
        },
        bg_rgb,
    );
    let fg_rgb = parse_rgb(
        if cfg.fg_color.is_empty() { &state.theme_fg } else { &cfg.fg_color },
        (0.94, 0.95, 0.96),
    );
    let accent_rgb = parse_rgb(
        if cfg.accent_color.is_empty() { &state.theme_accent } else { &cfg.accent_color },
        (0.18, 0.50, 0.90),
    );
    let border_rgb = parse_rgb(
        if cfg.border_color.is_empty() { &state.theme_border } else { &cfg.border_color },
        (0.24, 0.26, 0.30),
    );
    let mem_rgb = if cfg.memory_color.is_empty() {
        fg_rgb
    } else {
        parse_rgb(&cfg.memory_color, fg_rgb)
    };
    let alpha = (cfg.opacity.clamp(20, 100) as f64) / 100.0;

    let scale_f = (cfg.scale.clamp(75, 150) as f64) / 100.0;
    let bar_h = ((34.0 + cfg.height_extra as f64 * 0.5) * scale_f).clamp(24.0, h - 12.0);
    let mx = (cfg.margin_x as f64 * 0.7).clamp(0.0, 48.0);
    let my = (cfg.margin_y as f64 * 0.7).clamp(0.0, 18.0_f64.min(h - bar_h));
    let bar_x = mx;
    let bar_w = (w - mx * 2.0).max(80.0);
    let bar_y = if cfg.position == "bottom" {
        h - bar_h - my
    } else if cfg.position == "top" {
        my
    } else {
        (h - bar_h) * 0.5
    };
    let bar_rad = if cfg.style == "capsule" && cfg.radius == 0 {
        bar_h * 0.5
    } else {
        (cfg.radius as f64 * 0.85).clamp(0.0, bar_h * 0.5)
    };
    let is_islands = cfg.style == "islands";
    let bw = cfg.border_width.clamp(0, 4) as f64;

    if !is_islands {
        rounded_rect_path(cr, bar_x, bar_y, bar_w, bar_h, bar_rad);
        cr.set_source_rgba(bg_rgb.0, bg_rgb.1, bg_rgb.2, alpha);
        let _ = cr.fill_preserve();
        if bw > 0.0 {
            cr.set_source_rgba(border_rgb.0, border_rgb.1, border_rgb.2, 0.9);
            cr.set_line_width(bw.min(2.5));
            let _ = cr.stroke();
        } else {
            cr.new_path();
        }
    }

    let font_fam = if cfg.font_family.is_empty() {
        "Adwaita Sans"
    } else {
        &cfg.font_family
    };
    let fsize = if cfg.font_size > 0 {
        (cfg.font_size as f64 * 0.8).clamp(11.0, 16.0)
    } else {
        (12.0 * scale_f).clamp(11.0, 16.0)
    };
    let weight = if cfg.font_weight >= 600 {
        cairo::FontWeight::Bold
    } else {
        cairo::FontWeight::Normal
    };
    cr.select_font_face(font_fam, cairo::FontSlant::Normal, weight);
    cr.set_font_size(fsize);

    let pad = (cfg.module_padding as f64 * 0.58).clamp(3.0, 10.0);
    let gap = (cfg.spacing as f64 * 0.65).clamp(1.0, 10.0);
    let mod_h = (bar_h - 6.0).max(16.0);
    let mod_y = bar_y + (bar_h - mod_h) * 0.5;
    let mod_rad = (cfg.module_radius as f64 * 0.8).clamp(0.0, mod_h * 0.5);

    let icons = gtk::IconTheme::for_display(&state.preview.display());
    let icon_size = 16.0;
    let measure_group = |ids: &[String]| -> Vec<(String, PreviewContent, f64)> {
        let icon_gap = 4.0;
        ids.iter()
            .map(|id| {
                let content = preview_module_content(id, &cfg);
                let mw = match &content {
                    PreviewContent::Icon(_) => icon_size + pad * 2.0,
                    PreviewContent::Text(txt) => {
                        let tw = cr.text_extents(txt).map(|e| e.width()).unwrap_or(24.0);
                        if matches!(id.as_str(), "sep1" | "sep2") {
                            (tw + 4.0).max(8.0)
                        } else {
                            (tw + pad * 2.0).max(18.0)
                        }
                    }
                    PreviewContent::IconText(_, txt) => {
                        let tw = cr.text_extents(txt).map(|e| e.width()).unwrap_or(24.0);
                        (icon_size + icon_gap + tw + pad * 2.0).max(18.0)
                    }
                };
                (id.clone(), content, mw)
            })
            .collect()
    };

    let draw_group = |items: &[(String, PreviewContent, f64)], mut x: f64| {
        for (id, content, mw) in items {
            let is_sep = matches!(id.as_str(), "sep1" | "sep2");
            let is_ws = id == "workspaces";
            if !is_sep && is_islands {
                rounded_rect_path(cr, x, mod_y, *mw, mod_h, mod_rad);
                cr.set_source_rgba(mod_rgb.0, mod_rgb.1, mod_rgb.2, alpha);
                let _ = cr.fill_preserve();
                if bw > 0.0 {
                    cr.set_source_rgba(border_rgb.0, border_rgb.1, border_rgb.2, 0.9);
                    cr.set_line_width(bw.min(2.0));
                    let _ = cr.stroke();
                } else {
                    cr.new_path();
                }
            }
            if is_ws {
                let aw = (mw / 3.0).max(12.0);
                match cfg.ws_active.as_str() {
                    "pill" => {
                        rounded_rect_path(cr, x + 2.0, mod_y + 2.0, aw, mod_h - 4.0, (mod_rad - 1.0).max(2.0));
                        cr.set_source_rgba(accent_rgb.0, accent_rgb.1, accent_rgb.2, 0.95);
                        let _ = cr.fill();
                    }
                    "outline" => {
                        rounded_rect_path(cr, x + 2.0, mod_y + 2.0, aw, mod_h - 4.0, (mod_rad - 1.0).max(2.0));
                        cr.set_source_rgba(accent_rgb.0, accent_rgb.1, accent_rgb.2, 0.2);
                        let _ = cr.fill_preserve();
                        cr.set_source_rgba(accent_rgb.0, accent_rgb.1, accent_rgb.2, 1.0);
                        cr.set_line_width(1.0);
                        let _ = cr.stroke();
                    }
                    _ => {
                        cr.set_source_rgba(accent_rgb.0, accent_rgb.1, accent_rgb.2, 1.0);
                        cr.rectangle(x + 4.0, mod_y + mod_h - 2.5, (aw - 4.0).max(8.0), 2.5);
                        let _ = cr.fill();
                    }
                }
            }
            let (tr, tg, tb, ta) = if is_sep {
                (fg_rgb.0, fg_rgb.1, fg_rgb.2, 0.45)
            } else if id == "memory" {
                (mem_rgb.0, mem_rgb.1, mem_rgb.2, 1.0)
            } else if id == "launcher" && !cfg.accent_color.is_empty() {
                (accent_rgb.0, accent_rgb.1, accent_rgb.2, 1.0)
            } else {
                (fg_rgb.0, fg_rgb.1, fg_rgb.2, 1.0)
            };
            cr.set_source_rgba(tr, tg, tb, ta);
            let draw_symbolic = |name: &str, ix: f64| {
                let icon = icons.lookup_icon(
                    name, &[], icon_size as i32, state.preview.scale_factor(),
                    gtk::TextDirection::None, gtk::IconLookupFlags::FORCE_SYMBOLIC,
                );
                let snapshot = gtk::Snapshot::new();
                let ink = gdk::RGBA::new(tr as f32, tg as f32, tb as f32, ta as f32);
                icon.snapshot_symbolic(&snapshot, icon_size, icon_size, &[ink]);
                if let Some(node) = snapshot.to_node() {
                    let _ = cr.save();
                    cr.translate(ix.round(), (mod_y + (mod_h - icon_size) * 0.5).round());
                    node.draw(cr);
                    let _ = cr.restore();
                }
            };
            match content {
                PreviewContent::Icon(name) => draw_symbolic(name, x + pad),
                PreviewContent::Text(txt) => {
                    if let Ok(ext) = cr.text_extents(txt) {
                        let tx = x + (mw - ext.width()) * 0.5 - ext.x_bearing();
                        let ty = mod_y + (mod_h - ext.height()) * 0.5 - ext.y_bearing();
                        cr.move_to(tx, ty);
                        let _ = cr.show_text(txt);
                    }
                }
                PreviewContent::IconText(name, txt) => {
                    draw_symbolic(name, x + pad);
                    if let Ok(ext) = cr.text_extents(txt) {
                        let tx = x + pad + icon_size + 4.0 - ext.x_bearing();
                        let ty = mod_y + (mod_h - ext.height()) * 0.5 - ext.y_bearing();
                        cr.move_to(tx, ty);
                        let _ = cr.show_text(txt);
                    }
                }
            }
            x += mw + gap;
        }
    };

    let left_items = measure_group(&cfg.modules_left);
    let center_items = measure_group(&cfg.modules_center);
    let right_items = measure_group(&cfg.modules_right);
    let group_w = |items: &[(String, PreviewContent, f64)]| -> f64 {
        if items.is_empty() {
            return 0.0;
        }
        items.iter().map(|(_, _, mw)| *mw).sum::<f64>() + gap * (items.len() - 1) as f64
    };

    let pad_edge = if is_islands { 0.0 } else { 6.0 };
    let widths = [group_w(&left_items), group_w(&center_items), group_w(&right_items)];
    let (fit, center_x, right_x) = preview_layout(bar_w - 2.0 * pad_edge, widths, gap);
    let _ = cr.save();
    cr.translate(bar_x + pad_edge, (bar_y + bar_h * 0.5) * (1.0 - fit));
    cr.scale(fit, fit);
    draw_group(&left_items, 0.0);
    draw_group(&center_items, center_x);
    draw_group(&right_items, right_x);
    let _ = cr.restore();
}

fn zone_list<'a>(cfg: &'a mut PanelConfig, zone: usize) -> &'a mut Vec<String> {
    match zone {
        0 => &mut cfg.modules_left,
        1 => &mut cfg.modules_center,
        _ => &mut cfg.modules_right,
    }
}

fn rebuild_modules_ui(state: &Rc<EditorState>) {
    let container = &state.modules_box;
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }

    let columns = gtk::Box::new(Orientation::Horizontal, 12);
    columns.set_homogeneous(true);
    let titles = ["Слева", "По центру", "Справа"];

    for zone in 0..3 {
        let col = gtk::Box::new(Orientation::Vertical, 8);
        col.add_css_class("ps-card");
        col.append(&plume::label(titles[zone], "ps-card-title"));

        let items: Vec<String> = {
            let mut cfg = state.cfg.borrow_mut();
            zone_list(&mut cfg, zone).clone()
        };
        if items.is_empty() {
            let empty = plume::label("Пусто", "ps-muted");
            empty.set_margin_top(8);
            empty.set_margin_bottom(8);
            col.append(&empty);
        }
        for (idx, id) in items.iter().enumerate() {
            let row = gtk::Box::new(Orientation::Vertical, 4);
            let title = module_meta(id).map(|m| m.label).unwrap_or(id);
            let lbl = gtk::Label::new(Some(title));
            lbl.set_xalign(0.0);
            lbl.set_ellipsize(pango::EllipsizeMode::End);
            row.append(&lbl);
            let btns = gtk::Box::new(Orientation::Horizontal, 4);

            if zone > 0 {
                let b = plume::icon_button(c"go-previous-symbolic", c"Переместить влево");
                let id_c = id.clone();
                b.connect_clicked(glib::clone!(
                    #[strong]
                    state,
                    move |_| {
                        {
                            let mut cfg = state.cfg.borrow_mut();
                            cfg.custom_layout = true;
                            zone_list(&mut cfg, zone).retain(|m| m != &id_c);
                            zone_list(&mut cfg, zone - 1).push(id_c.clone());
                        }
                        state.preview.queue_draw();
                        rebuild_modules_ui(&state);
                    }
                ));
                btns.append(&b);
            }
            if idx > 0 {
                let b = plume::icon_button(c"go-up-symbolic", c"Переместить выше");
                b.connect_clicked(glib::clone!(
                    #[strong]
                    state,
                    move |_| {
                        {
                            let mut cfg = state.cfg.borrow_mut();
                            cfg.custom_layout = true;
                            let list = zone_list(&mut cfg, zone);
                            if idx < list.len() {
                                list.swap(idx, idx - 1);
                            }
                        }
                        state.preview.queue_draw();
                        rebuild_modules_ui(&state);
                    }
                ));
                btns.append(&b);
            }
            if idx + 1 < items.len() {
                let b = plume::icon_button(c"go-down-symbolic", c"Переместить ниже");
                b.connect_clicked(glib::clone!(
                    #[strong]
                    state,
                    move |_| {
                        {
                            let mut cfg = state.cfg.borrow_mut();
                            cfg.custom_layout = true;
                            let list = zone_list(&mut cfg, zone);
                            if idx + 1 < list.len() {
                                list.swap(idx, idx + 1);
                            }
                        }
                        state.preview.queue_draw();
                        rebuild_modules_ui(&state);
                    }
                ));
                btns.append(&b);
            }
            if zone < 2 {
                let b = plume::icon_button(c"go-next-symbolic", c"Переместить вправо");
                let id_c = id.clone();
                b.connect_clicked(glib::clone!(
                    #[strong]
                    state,
                    move |_| {
                        {
                            let mut cfg = state.cfg.borrow_mut();
                            cfg.custom_layout = true;
                            zone_list(&mut cfg, zone).retain(|m| m != &id_c);
                            zone_list(&mut cfg, zone + 1).push(id_c.clone());
                        }
                        state.preview.queue_draw();
                        rebuild_modules_ui(&state);
                    }
                ));
                btns.append(&b);
            }
            let del = plume::icon_button(c"window-close-symbolic", c"Убрать модуль");
            del.set_hexpand(true);
            del.set_halign(gtk::Align::End);
            let id_c = id.clone();
            del.connect_clicked(glib::clone!(
                #[strong]
                state,
                move |_| {
                    {
                        let mut cfg = state.cfg.borrow_mut();
                        cfg.custom_layout = true;
                        cfg.set_module_present(&id_c, false);
                    }
                    if id_c == "taskbar"
                        && let Some(ref f) = *state.refresh_controls.borrow()
                    {
                        f();
                    }
                    state.preview.queue_draw();
                    rebuild_modules_ui(&state);
                }
            ));
            btns.append(&del);
            row.append(&btns);
            if idx > 0 {
                col.append(&gtk::Separator::new(Orientation::Horizontal));
            }
            col.append(&row);
        }
        columns.append(&col);
    }
    container.append(&columns);

    let pool_card = gtk::Box::new(Orientation::Vertical, 8);
    pool_card.add_css_class("ps-card");
    pool_card.append(&plume::label("Добавить модуль", "ps-card-title"));
    let flow = gtk::FlowBox::new();
    flow.set_selection_mode(gtk::SelectionMode::None);
    flow.set_row_spacing(8);
    flow.set_column_spacing(8);
    flow.set_max_children_per_line(6);

    let mut any_avail = false;
    for meta in ALL_MODULES {
        if state.cfg.borrow().contains_module(meta.id) {
            continue;
        }
        any_avail = true;
        let btn = gtk::Button::with_label(meta.label);
        btn.add_css_class("ps-btn");
        let id = meta.id;
        btn.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |_| {
                {
                    let mut cfg = state.cfg.borrow_mut();
                    cfg.custom_layout = true;
                    cfg.set_module_present(id, true);
                }
                if id == "taskbar"
                    && let Some(ref f) = *state.refresh_controls.borrow()
                {
                    f();
                }
                state.preview.queue_draw();
                rebuild_modules_ui(&state);
            }
        ));
        flow.append(&btn);
    }
    if any_avail {
        pool_card.append(&flow);
    } else {
        pool_card.append(&plume::label("Все доступные модули уже добавлены на панель", "ps-muted"));
    }
    container.append(&pool_card);
}

fn choice_dropdown(labels: &[&str], values: &[&str], current: &str) -> gtk::DropDown {
    let dd = gtk::DropDown::from_strings(labels);
    let idx = values.iter().position(|v| *v == current).unwrap_or(0);
    dd.set_selected(idx as u32);
    dd
}

fn int_scale(min: f64, max: f64, step: f64, value: i64, suffix: &'static str) -> gtk::Scale {
    let s = gtk::Scale::with_range(Orientation::Horizontal, min, max, step);
    s.set_size_request(256, -1);
    s.set_value((value as f64).clamp(min, max));
    super::widgets::format_units_scale(&s, suffix);
    s
}

fn keep_editor_alive(dialog: &gtk::Window, state: &Rc<EditorState>) {
    let holder = state.clone();
    dialog.connect_close_request(move |_| {
        let _ = &holder;
        glib::Propagation::Proceed
    });
}

pub fn open_panel_editor(
    app: &Rc<SettingsApp>,
    on_saved: impl Fn(&PanelConfig) + 'static,
) {
    let parent = app.window.borrow().clone();
    let cfg = PanelConfig::load();
    let is_light = app.mode.borrow().as_str() == "light";
    let theme_base = if is_light { "#f3f4f7" } else { "#16181c" }.to_owned();
    let theme_fg = if is_light { "#1c212b" } else { "#f1f2f4" }.to_owned();
    let theme_border = if is_light { "#cfd4dc" } else { "#383c43" }.to_owned();
    let theme_accent = app.accent.borrow().clone();

    let dialog = gtk::Window::builder()
        .title("Конструктор панели")
        .modal(true)
        .default_width(920)
        .default_height(700)
        .build();
    dialog.add_css_class("plume-app");
    if let Some(win) = parent.as_ref() {
        dialog.set_transient_for(Some(win));
    }

    let root = gtk::Box::new(Orientation::Vertical, 12);
    root.add_css_class("ps-page");
    root.add_css_class("narrow");
    dialog.set_child(Some(&root));

    let preview = gtk::DrawingArea::new();
    let wallpaper = gtk::Picture::new();
    if let Some(source) = app.wall_pic.borrow().as_ref() {
        wallpaper.set_paintable(source.paintable().as_ref());
    }
    let frame = super::widgets::wall_preview(&wallpaper, -1, 80);
    frame.add_overlay(&preview);
    root.append(&frame);

    let tabs = gtk::Box::new(Orientation::Horizontal, 2);
    tabs.add_css_class("ps-modes");
    tabs.set_homogeneous(true);
    let stack = gtk::Stack::new();
    stack.set_vexpand(true);
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(120);
    let tab_titles = ["Стиль и форма", "Модули", "Меню и индикаторы", "Цвета и CSS"];
    let mut first_tab: Option<gtk::ToggleButton> = None;
    for (i, title) in tab_titles.iter().enumerate() {
        let btn = gtk::ToggleButton::with_label(title);
        if let Some(ref g) = first_tab {
            btn.set_group(Some(g));
        } else {
            btn.set_active(true);
            first_tab = Some(btn.clone());
        }
        let page_name = format!("tab-{i}");
        btn.connect_toggled(glib::clone!(
            #[weak]
            stack,
            move |b| {
                if b.is_active() {
                    stack.set_visible_child_name(&page_name);
                }
            }
        ));
        tabs.append(&btn);
    }
    root.append(&tabs);
    root.append(&stack);

    let modules_box = gtk::Box::new(Orientation::Vertical, 12);
    let status_lbl = plume::label("Изменения видны в предпросмотре", "ps-muted");
    status_lbl.set_hexpand(true);
    status_lbl.set_wrap(true);
    status_lbl.set_wrap_mode(pango::WrapMode::WordChar);
    let css_buf = gtk::TextBuffer::new(None);
    css_buf.set_text(&load_custom_css());

    let state = Rc::new(EditorState {
        cfg: RefCell::new(cfg.clone()),
        css_buf,
        preview: preview.clone(),
        modules_box: modules_box.clone(),
        status_lbl: status_lbl.clone(),
        syncing: Cell::new(false),
        on_saved: Box::new(on_saved),
        theme_base,
        theme_fg,
        theme_accent,
        theme_border,
        refresh_controls: RefCell::new(None),
    });
    keep_editor_alive(&dialog, &state);

    preview.set_draw_func(glib::clone!(
        #[weak]
        state,
        move |_, cr, w, h| draw_panel_preview(&state, cr, w, h)
    ));

    // --- Tab 0: Стиль и форма ---
    let tab0_scroll = gtk::ScrolledWindow::new();
    let tab0 = gtk::Box::new(Orientation::Vertical, 12);
    tab0.set_margin_top(4);
    tab0.set_margin_end(4);
    tab0_scroll.set_child(Some(&tab0));

    let preset_card = gtk::Box::new(Orientation::Vertical, 8);
    preset_card.add_css_class("ps-card");
    preset_card.append(&plume::label("Готовые стили", "ps-card-title"));
    let preset_flow = gtk::FlowBox::new();
    preset_flow.set_selection_mode(gtk::SelectionMode::None);
    preset_flow.set_row_spacing(8);
    preset_flow.set_column_spacing(8);
    preset_flow.set_max_children_per_line(6);
    for preset in PANEL_PRESETS {
        let btn = gtk::Button::with_label(preset.name);
        btn.add_css_class("ps-btn");
        let pid = preset.id;
        btn.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |_| {
                apply_preset(&mut state.cfg.borrow_mut(), pid);
                if let Some(ref f) = *state.refresh_controls.borrow() {
                    f();
                }
                rebuild_modules_ui(&state);
                state.preview.queue_draw();
                state.status_lbl.set_text(&format!("Выбран стиль «{}»", preset.name));
            }
        ));
        preset_flow.append(&btn);
    }
    preset_card.append(&preset_flow);
    tab0.append(&preset_card);

    let geom_card = gtk::Box::new(Orientation::Vertical, 8);
    geom_card.add_css_class("ps-card");
    geom_card.append(&plume::label("Размер и положение", "ps-card-title"));

    let dd_style = choice_dropdown(PANEL_STYLE_LABELS, PANEL_STYLES, &cfg.style);
    setting_row(&geom_card, "Стиль панели", &dd_style);
    let dd_pos = choice_dropdown(PANEL_POSITION_LABELS, PANEL_POSITIONS, &cfg.position);
    setting_row(&geom_card, "Положение на экране", &dd_pos);
    let sc_scale = int_scale(75.0, 150.0, 5.0, cfg.scale, "%");
    setting_row(&geom_card, "Масштаб", &sc_scale);
    let sc_height = int_scale(-12.0, 32.0, 2.0, cfg.height_extra, " px");
    setting_row(&geom_card, "Изменение толщины", &sc_height);
    let sc_opacity = int_scale(20.0, 100.0, 5.0, cfg.opacity, "%");
    setting_row(&geom_card, "Непрозрачность", &sc_opacity);
    let sc_radius = int_scale(0.0, 28.0, 1.0, cfg.radius, " px");
    setting_row(&geom_card, "Скругление панели", &sc_radius);
    let sc_mod_rad = int_scale(0.0, 20.0, 1.0, cfg.module_radius, " px");
    setting_row(&geom_card, "Скругление модулей", &sc_mod_rad);
    let sc_mx = int_scale(0.0, 64.0, 2.0, cfg.margin_x, " px");
    setting_row(&geom_card, "Отступ по бокам", &sc_mx);
    let sc_my = int_scale(0.0, 32.0, 1.0, cfg.margin_y, " px");
    setting_row(&geom_card, "Отступ от края", &sc_my);
    let sc_spacing = int_scale(0.0, 24.0, 1.0, cfg.spacing, " px");
    setting_row(&geom_card, "Расстояние между модулями", &sc_spacing);
    let sc_pad = int_scale(2.0, 24.0, 1.0, cfg.module_padding, " px");
    setting_row(&geom_card, "Отступ внутри модулей", &sc_pad);
    let sc_border = int_scale(0.0, 4.0, 1.0, cfg.border_width, " px");
    setting_row(&geom_card, "Толщина рамки", &sc_border);
    let dd_sep = choice_dropdown(SEPARATOR_STYLE_LABELS, SEPARATOR_STYLES, &cfg.separator_style);
    setting_row(&geom_card, "Символ разделителя", &dd_sep);
    tab0.append(&geom_card);

    let typo_card = gtk::Box::new(Orientation::Vertical, 8);
    typo_card.add_css_class("ps-card");
    typo_card.append(&plume::label("Шрифт панели", "ps-card-title"));
    let mut font_items = vec!["Из темы".to_owned()];
    font_items.extend(plume::ui_fonts());
    if !font_items.iter().any(|f| f == "monospace") {
        font_items.push("monospace".to_owned());
    }
    let font_refs: Vec<&str> = font_items.iter().map(String::as_str).collect();
    let dd_font = gtk::DropDown::from_strings(&font_refs);
    let font_idx = if cfg.font_family.is_empty() {
        0
    } else {
        font_items.iter().position(|f| f == &cfg.font_family).unwrap_or(0)
    };
    dd_font.set_selected(font_idx as u32);
    setting_row(&typo_card, "Семейство шрифта", &dd_font);
    let sc_fsize = int_scale(0.0, 22.0, 1.0, cfg.font_size, " px");
    sc_fsize.set_format_value_func(|_, value| {
        if value == 0.0 { "Из темы".into() } else { format!("{value:.0} px") }
    });
    setting_row(&typo_card, "Размер шрифта", &sc_fsize);
    let weight_idx = FONT_WEIGHTS.iter().position(|w| *w == cfg.font_weight).unwrap_or(0);
    let dd_weight = gtk::DropDown::from_strings(FONT_WEIGHT_LABELS);
    dd_weight.set_selected(weight_idx as u32);
    setting_row(&typo_card, "Насыщенность", &dd_weight);
    tab0.append(&typo_card);
    stack.add_named(&tab0_scroll, Some("tab-0"));

    // --- Tab 1: Модули ---
    let tab1_scroll = gtk::ScrolledWindow::new();
    modules_box.set_margin_top(4);
    modules_box.set_margin_end(4);
    tab1_scroll.set_child(Some(&modules_box));
    rebuild_modules_ui(&state);
    stack.add_named(&tab1_scroll, Some("tab-1"));

    // --- Tab 2: Меню и индикаторы ---
    let tab2_scroll = gtk::ScrolledWindow::new();
    let tab2 = gtk::Box::new(Orientation::Vertical, 12);
    tab2.set_margin_top(4);
    tab2.set_margin_end(4);
    tab2_scroll.set_child(Some(&tab2));

    let launch_card = gtk::Box::new(Orientation::Vertical, 8);
    launch_card.add_css_class("ps-card");
    launch_card.append(&plume::label("Кнопка меню приложений", "ps-card-title"));
    let ent_launcher = gtk::Entry::new();
    ent_launcher.add_css_class("ps-entry");
    ent_launcher.set_placeholder_text(Some("Меню"));
    ent_launcher.set_text(&cfg.launcher_text);
    ent_launcher.set_width_chars(22);
    setting_row(&launch_card, "Подпись рядом с логотипом", &ent_launcher);
    let sw_launcher_only = gtk::Switch::new();
    sw_launcher_only.set_active(cfg.launcher_only_text);
    setting_row(&launch_card, "Только текст (без логотипа)", &sw_launcher_only);
    tab2.append(&launch_card);

    let ws_card = gtk::Box::new(Orientation::Vertical, 8);
    ws_card.add_css_class("ps-card");
    ws_card.append(&plume::label("Рабочие столы", "ps-card-title"));
    let dd_ws_style = choice_dropdown(WS_STYLE_LABELS, WS_STYLES, &cfg.ws_style);
    setting_row(&ws_card, "Вид кнопок", &dd_ws_style);
    let dd_ws_active = choice_dropdown(WS_ACTIVE_LABELS, WS_ACTIVES, &cfg.ws_active);
    setting_row(&ws_card, "Выделение активного стола", &dd_ws_active);
    tab2.append(&ws_card);

    let mem_card = gtk::Box::new(Orientation::Vertical, 8);
    mem_card.add_css_class("ps-card");
    mem_card.append(&plume::label("Память, процессор и диск", "ps-card-title"));
    let dd_mem_style = choice_dropdown(MEMORY_STYLE_LABELS, MEMORY_STYLES, &cfg.memory_style);
    setting_row(&mem_card, "Формат ОЗУ", &dd_mem_style);
    let ent_mem_fmt = gtk::Entry::new();
    ent_mem_fmt.add_css_class("ps-entry");
    ent_mem_fmt.set_placeholder_text(Some("{percentage}% ({used:.1f}/{total:.1f} ГиБ)"));
    ent_mem_fmt.set_text(&cfg.memory_format);
    ent_mem_fmt.set_width_chars(26);
    let row_mem_fmt = setting_row(&mem_card, "Свой шаблон ОЗУ", &ent_mem_fmt);
    row_mem_fmt.set_visible(cfg.memory_style == "custom");
    let sc_mem_int = int_scale(1.0, 30.0, 1.0, cfg.memory_interval, " с");
    setting_row(&mem_card, "Интервал обновления ОЗУ", &sc_mem_int);
    let sc_mem_warn = int_scale(30.0, 95.0, 5.0, cfg.memory_warn, "%");
    setting_row(&mem_card, "Порог предупреждения ОЗУ", &sc_mem_warn);
    let sc_mem_crit = int_scale(50.0, 100.0, 5.0, cfg.memory_crit, "%");
    setting_row(&mem_card, "Критический порог ОЗУ", &sc_mem_crit);
    mem_card.append(&gtk::Separator::new(Orientation::Horizontal));
    let dd_cpu_style = choice_dropdown(CPU_STYLE_LABELS, CPU_STYLES, &cfg.cpu_style);
    setting_row(&mem_card, "Формат ЦП", &dd_cpu_style);
    let sc_cpu_int = int_scale(1.0, 30.0, 1.0, cfg.cpu_interval, " с");
    setting_row(&mem_card, "Интервал обновления ЦП", &sc_cpu_int);
    let ent_disk = gtk::Entry::new();
    ent_disk.add_css_class("ps-entry");
    ent_disk.set_text(&cfg.disk_path);
    ent_disk.set_width_chars(16);
    setting_row(&mem_card, "Путь для модуля диска", &ent_disk);
    tab2.append(&mem_card);

    let misc_card = gtk::Box::new(Orientation::Vertical, 8);
    misc_card.add_css_class("ps-card");
    misc_card.append(&plume::label("Часы и остальные модули", "ps-card-title"));
    let dd_clock = choice_dropdown(CLOCK_STYLE_LABELS, CLOCK_STYLES, &cfg.clock_style);
    setting_row(&misc_card, "Формат часов", &dd_clock);
    let ent_clock_fmt = gtk::Entry::new();
    ent_clock_fmt.add_css_class("ps-entry");
    ent_clock_fmt.set_placeholder_text(Some("{:%H:%M  %d.%m}"));
    ent_clock_fmt.set_text(&cfg.clock_format);
    ent_clock_fmt.set_width_chars(22);
    let row_clock_fmt = setting_row(&misc_card, "Шаблон времени (strftime)", &ent_clock_fmt);
    row_clock_fmt.set_visible(cfg.clock_style == "custom");
    let sw_net_full = gtk::Switch::new();
    sw_net_full.set_active(cfg.network_style == "full");
    setting_row(&misc_card, "Сеть: показывать имя Wi-Fi", &sw_net_full);
    let sw_audio_icon = gtk::Switch::new();
    sw_audio_icon.set_active(cfg.audio_style == "icon");
    setting_row(&misc_card, "Звук: только иконка", &sw_audio_icon);
    let sw_bat_icon = gtk::Switch::new();
    sw_bat_icon.set_active(cfg.battery_style == "icon");
    setting_row(&misc_card, "Батарея: только иконка", &sw_bat_icon);
    let dd_taskbar = choice_dropdown(TASKBAR_MODE_LABELS, TASKBAR_MODES, cfg.taskbar_mode());
    setting_row(&misc_card, "Открытые окна", &dd_taskbar);
    let sc_tb_len = int_scale(8.0, 40.0, 2.0, cfg.taskbar_max_len, " зн.");
    let row_tb_len = setting_row(&misc_card, "Длина заголовка окна", &sc_tb_len);
    row_tb_len.set_visible(matches!(cfg.taskbar_mode(), "titles" | "both"));
    tab2.append(&misc_card);
    stack.add_named(&tab2_scroll, Some("tab-2"));

    // --- Tab 3: Цвета и CSS ---
    let tab3_scroll = gtk::ScrolledWindow::new();
    let tab3 = gtk::Box::new(Orientation::Vertical, 12);
    tab3.set_margin_top(4);
    tab3.set_margin_end(4);
    tab3_scroll.set_child(Some(&tab3));

    let color_card = gtk::Box::new(Orientation::Vertical, 8);
    color_card.add_css_class("ps-card");
    color_card.append(&plume::label("Цвета панели", "ps-card-title"));

    #[derive(Clone, Copy)]
    enum ColorField { Bg, Fg, Accent, ModBg, Hover, Border, Mem }
    let color_specs: &[(ColorField, &str)] = &[
        (ColorField::Bg, "Фон панели"),
        (ColorField::Fg, "Цвет текста"),
        (ColorField::Accent, "Акцент рабочих столов"),
        (ColorField::ModBg, "Фон модулей"),
        (ColorField::Hover, "Фон при наведении"),
        (ColorField::Border, "Цвет рамки"),
        (ColorField::Mem, "Цвет текста ОЗУ"),
    ];
    let get_color = |c: &PanelConfig, f: ColorField| -> String {
        match f {
            ColorField::Bg => c.bg_color.clone(),
            ColorField::Fg => c.fg_color.clone(),
            ColorField::Accent => c.accent_color.clone(),
            ColorField::ModBg => c.module_bg.clone(),
            ColorField::Hover => c.hover_color.clone(),
            ColorField::Border => c.border_color.clone(),
            ColorField::Mem => c.memory_color.clone(),
        }
    };
    let set_color = |c: &mut PanelConfig, f: ColorField, val: String| match f {
        ColorField::Bg => c.bg_color = val,
        ColorField::Fg => c.fg_color = val,
        ColorField::Accent => c.accent_color = val,
        ColorField::ModBg => c.module_bg = val,
        ColorField::Hover => c.hover_color = val,
        ColorField::Border => c.border_color = val,
        ColorField::Mem => c.memory_color = val,
    };

    let mut color_labels = Vec::new();
    for (field, title) in color_specs {
        let field = *field;
        let controls = gtk::Box::new(Orientation::Horizontal, 8);
        let hex_lbl = plume::label("", "ps-muted");
        hex_lbl.set_width_chars(8);
        let init = get_color(&cfg, field);
        hex_lbl.set_text(if init.is_empty() { "Из темы" } else { &init });
        let pick = gtk::Button::with_label("Выбрать…");
        pick.add_css_class("ps-btn");
        pick.connect_clicked(glib::clone!(
            #[strong]
            state,
            #[weak]
            dialog,
            #[weak]
            hex_lbl,
            move |_| {
                let dlg = gtk::ColorDialog::builder()
                    .title(*title)
                    .with_alpha(false)
                    .build();
                let cur_hex = get_color(&state.cfg.borrow(), field);
                let cur = gdk::RGBA::parse(if cur_hex.is_empty() { "#2f7fe6" } else { &cur_hex })
                    .unwrap_or_else(|_| gdk::RGBA::new(0.18, 0.50, 0.90, 1.0));
                dlg.choose_rgba(Some(&dialog), Some(&cur), gio::Cancellable::NONE, glib::clone!(
                    #[strong]
                    state,
                    #[weak]
                    hex_lbl,
                    move |res| {
                        if let Ok(rgba) = res {
                            let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                            let hex = format!("#{:02x}{:02x}{:02x}", b(rgba.red()), b(rgba.green()), b(rgba.blue()));
                            set_color(&mut state.cfg.borrow_mut(), field, hex.clone());
                            hex_lbl.set_text(&hex);
                            state.preview.queue_draw();
                        }
                    }
                ));
            }
        ));
        let reset = gtk::Button::with_label("Из темы");
        reset.add_css_class("ps-btn");
        reset.connect_clicked(glib::clone!(
            #[strong]
            state,
            #[weak]
            hex_lbl,
            move |_| {
                set_color(&mut state.cfg.borrow_mut(), field, String::new());
                hex_lbl.set_text("Из темы");
                state.preview.queue_draw();
            }
        ));
        controls.append(&hex_lbl);
        controls.append(&pick);
        controls.append(&reset);
        setting_row(&color_card, title, &controls);
        color_labels.push((field, hex_lbl));
    }
    tab3.append(&color_card);

    let css_card = gtk::Box::new(Orientation::Vertical, 8);
    css_card.add_css_class("ps-card");
    let css_head = gtk::Box::new(Orientation::Horizontal, 8);
    let css_title = plume::label("Стили Waybar (CSS)", "ps-card-title");
    css_title.set_hexpand(true);
    css_head.append(&css_title);
    let css_clear = gtk::Button::with_label("Очистить CSS");
    css_clear.add_css_class("ps-btn");
    css_clear.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| state.css_buf.set_text("")
    ));
    css_head.append(&css_clear);
    css_card.append(&css_head);
    let css_view = gtk::TextView::with_buffer(&state.css_buf);
    css_view.set_monospace(true);
    css_view.set_top_margin(8);
    css_view.set_bottom_margin(8);
    css_view.set_left_margin(10);
    css_view.set_right_margin(10);
    let css_scroll = gtk::ScrolledWindow::new();
    css_scroll.set_min_content_height(150);
    css_scroll.set_child(Some(&css_view));
    css_card.append(&css_scroll);
    tab3.append(&css_card);
    stack.add_named(&tab3_scroll, Some("tab-3"));

    // Wire refresh closure for presets & reset.
    let refresh_fn: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        state,
        #[weak]
        dd_style,
        #[weak]
        dd_pos,
        #[weak]
        sc_scale,
        #[weak]
        sc_height,
        #[weak]
        sc_opacity,
        #[weak]
        sc_radius,
        #[weak]
        sc_mod_rad,
        #[weak]
        sc_mx,
        #[weak]
        sc_my,
        #[weak]
        sc_spacing,
        #[weak]
        sc_pad,
        #[weak]
        sc_border,
        #[weak]
        dd_sep,
        #[weak]
        dd_font,
        #[weak]
        sc_fsize,
        #[weak]
        dd_weight,
        #[weak]
        ent_launcher,
        #[weak]
        sw_launcher_only,
        #[weak]
        dd_ws_style,
        #[weak]
        dd_ws_active,
        #[weak]
        dd_mem_style,
        #[weak]
        ent_mem_fmt,
        #[weak]
        row_mem_fmt,
        #[weak]
        sc_mem_int,
        #[weak]
        sc_mem_warn,
        #[weak]
        sc_mem_crit,
        #[weak]
        dd_cpu_style,
        #[weak]
        sc_cpu_int,
        #[weak]
        ent_disk,
        #[weak]
        dd_clock,
        #[weak]
        ent_clock_fmt,
        #[weak]
        row_clock_fmt,
        #[weak]
        sw_net_full,
        #[weak]
        sw_audio_icon,
        #[weak]
        sw_bat_icon,
        #[weak]
        dd_taskbar,
        #[weak]
        sc_tb_len,
        #[weak]
        row_tb_len,
        move || {
            state.syncing.set(true);
            let c = state.cfg.borrow();
            let sel = |vals: &[&str], v: &str| vals.iter().position(|x| *x == v).unwrap_or(0) as u32;
            dd_style.set_selected(sel(PANEL_STYLES, &c.style));
            dd_pos.set_selected(sel(PANEL_POSITIONS, &c.position));
            sc_scale.set_value(c.scale as f64);
            sc_height.set_value(c.height_extra as f64);
            sc_opacity.set_value(c.opacity as f64);
            sc_radius.set_value(c.radius as f64);
            sc_mod_rad.set_value(c.module_radius as f64);
            sc_mx.set_value(c.margin_x as f64);
            sc_my.set_value(c.margin_y as f64);
            sc_spacing.set_value(c.spacing as f64);
            sc_pad.set_value(c.module_padding as f64);
            sc_border.set_value(c.border_width as f64);
            dd_sep.set_selected(sel(SEPARATOR_STYLES, &c.separator_style));
            let fidx = if c.font_family.is_empty() {
                0
            } else {
                font_items.iter().position(|f| f == &c.font_family).unwrap_or(0)
            };
            dd_font.set_selected(fidx as u32);
            sc_fsize.set_value(c.font_size as f64);
            dd_weight.set_selected(FONT_WEIGHTS.iter().position(|w| *w == c.font_weight).unwrap_or(0) as u32);
            ent_launcher.set_text(&c.launcher_text);
            sw_launcher_only.set_active(c.launcher_only_text);
            dd_ws_style.set_selected(sel(WS_STYLES, &c.ws_style));
            dd_ws_active.set_selected(sel(WS_ACTIVES, &c.ws_active));
            dd_mem_style.set_selected(sel(MEMORY_STYLES, &c.memory_style));
            ent_mem_fmt.set_text(&c.memory_format);
            row_mem_fmt.set_visible(c.memory_style == "custom");
            sc_mem_int.set_value(c.memory_interval as f64);
            sc_mem_warn.set_value(c.memory_warn as f64);
            sc_mem_crit.set_value(c.memory_crit as f64);
            dd_cpu_style.set_selected(sel(CPU_STYLES, &c.cpu_style));
            sc_cpu_int.set_value(c.cpu_interval as f64);
            ent_disk.set_text(&c.disk_path);
            dd_clock.set_selected(sel(CLOCK_STYLES, &c.clock_style));
            ent_clock_fmt.set_text(&c.clock_format);
            row_clock_fmt.set_visible(c.clock_style == "custom");
            sw_net_full.set_active(c.network_style == "full");
            sw_audio_icon.set_active(c.audio_style == "icon");
            sw_bat_icon.set_active(c.battery_style == "icon");
            dd_taskbar.set_selected(sel(TASKBAR_MODES, c.taskbar_mode()));
            sc_tb_len.set_value(c.taskbar_max_len as f64);
            row_tb_len.set_visible(matches!(c.taskbar_mode(), "titles" | "both"));
            for (f, lbl) in &color_labels {
                let v = get_color(&c, *f);
                lbl.set_text(if v.is_empty() { "Из темы" } else { &v });
            }
            state.syncing.set(false);
        }
    ));
    state.refresh_controls.replace(Some(refresh_fn));

    // Wire live preview bindings.
    macro_rules! bind_dd {
        ($dd:expr, $vals:expr, $field:ident) => {
            $dd.connect_selected_notify(glib::clone!(
                #[strong]
                state,
                move |d| {
                    if state.syncing.get() { return; }
                    if let Some(v) = $vals.get(d.selected() as usize) {
                        state.cfg.borrow_mut().$field = (*v).to_owned();
                        state.preview.queue_draw();
                    }
                }
            ));
        };
    }
    macro_rules! bind_scale {
        ($sc:expr, $field:ident) => {
            $sc.connect_value_changed(glib::clone!(
                #[strong]
                state,
                move |s| {
                    if state.syncing.get() { return; }
                    state.cfg.borrow_mut().$field = s.value().round() as i64;
                    state.preview.queue_draw();
                }
            ));
        };
    }
    bind_dd!(dd_style, PANEL_STYLES, style);
    bind_dd!(dd_pos, PANEL_POSITIONS, position);
    bind_scale!(sc_scale, scale);
    bind_scale!(sc_height, height_extra);
    bind_scale!(sc_opacity, opacity);
    bind_scale!(sc_radius, radius);
    bind_scale!(sc_mod_rad, module_radius);
    bind_scale!(sc_mx, margin_x);
    bind_scale!(sc_my, margin_y);
    bind_scale!(sc_spacing, spacing);
    bind_scale!(sc_pad, module_padding);
    bind_scale!(sc_border, border_width);
    bind_dd!(dd_sep, SEPARATOR_STYLES, separator_style);
    bind_scale!(sc_fsize, font_size);
    dd_weight.connect_selected_notify(glib::clone!(
        #[strong]
        state,
        move |d| {
            if state.syncing.get() { return; }
            state.cfg.borrow_mut().font_weight =
                FONT_WEIGHTS.get(d.selected() as usize).copied().unwrap_or(0);
            state.preview.queue_draw();
        }
    ));
    dd_font.connect_selected_notify(glib::clone!(
        #[strong]
        state,
        move |d| {
            if state.syncing.get() { return; }
            let idx = d.selected() as usize;
            let fam = if idx == 0 {
                String::new()
            } else {
                d.selected_item()
                    .and_downcast::<gtk::StringObject>()
                    .map(|s| s.string().to_string())
                    .unwrap_or_default()
            };
            state.cfg.borrow_mut().font_family = fam;
            state.preview.queue_draw();
        }
    ));
    ent_launcher.connect_changed(glib::clone!(
        #[strong]
        state,
        move |e| {
            if state.syncing.get() { return; }
            state.cfg.borrow_mut().launcher_text =
                plume::panel::sanitize_short_text(Some(e.text().as_str()), 24);
            state.preview.queue_draw();
        }
    ));
    sw_launcher_only.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |sw| {
            if state.syncing.get() { return; }
            state.cfg.borrow_mut().launcher_only_text = sw.is_active();
            state.preview.queue_draw();
        }
    ));
    bind_dd!(dd_ws_style, WS_STYLES, ws_style);
    bind_dd!(dd_ws_active, WS_ACTIVES, ws_active);
    dd_mem_style.connect_selected_notify(glib::clone!(
        #[strong]
        state,
        #[weak]
        row_mem_fmt,
        move |d| {
            if state.syncing.get() { return; }
            if let Some(v) = MEMORY_STYLES.get(d.selected() as usize) {
                state.cfg.borrow_mut().memory_style = (*v).to_owned();
                row_mem_fmt.set_visible(*v == "custom");
                state.preview.queue_draw();
            }
        }
    ));
    ent_mem_fmt.connect_changed(glib::clone!(
        #[strong]
        state,
        move |e| {
            if state.syncing.get() { return; }
            state.cfg.borrow_mut().memory_format =
                plume::panel::sanitize_short_text(Some(e.text().as_str()), 64);
            state.preview.queue_draw();
        }
    ));
    bind_scale!(sc_mem_int, memory_interval);
    bind_scale!(sc_mem_warn, memory_warn);
    bind_scale!(sc_mem_crit, memory_crit);
    bind_dd!(dd_cpu_style, CPU_STYLES, cpu_style);
    bind_scale!(sc_cpu_int, cpu_interval);
    ent_disk.connect_changed(glib::clone!(
        #[strong]
        state,
        move |e| {
            if state.syncing.get() { return; }
            state.cfg.borrow_mut().disk_path =
                plume::panel::sanitize_disk_path(Some(e.text().as_str()));
        }
    ));
    dd_clock.connect_selected_notify(glib::clone!(
        #[strong]
        state,
        #[weak]
        row_clock_fmt,
        move |d| {
            if state.syncing.get() { return; }
            if let Some(v) = CLOCK_STYLES.get(d.selected() as usize) {
                state.cfg.borrow_mut().clock_style = (*v).to_owned();
                row_clock_fmt.set_visible(*v == "custom");
                state.preview.queue_draw();
            }
        }
    ));
    ent_clock_fmt.connect_changed(glib::clone!(
        #[strong]
        state,
        move |e| {
            if state.syncing.get() { return; }
            state.cfg.borrow_mut().clock_format =
                plume::panel::sanitize_short_text(Some(e.text().as_str()), 64);
            state.preview.queue_draw();
        }
    ));
    sw_net_full.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |sw| {
            if state.syncing.get() { return; }
            state.cfg.borrow_mut().network_style = if sw.is_active() { "full" } else { "icon" }.to_owned();
            state.preview.queue_draw();
        }
    ));
    sw_audio_icon.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |sw| {
            if state.syncing.get() { return; }
            state.cfg.borrow_mut().audio_style = if sw.is_active() { "icon" } else { "full" }.to_owned();
            state.preview.queue_draw();
        }
    ));
    sw_bat_icon.connect_active_notify(glib::clone!(
        #[strong]
        state,
        move |sw| {
            if state.syncing.get() { return; }
            state.cfg.borrow_mut().battery_style = if sw.is_active() { "icon" } else { "full" }.to_owned();
            state.preview.queue_draw();
        }
    ));
    dd_taskbar.connect_selected_notify(glib::clone!(
        #[strong]
        state,
        #[weak]
        row_tb_len,
        move |d| {
            if state.syncing.get() { return; }
            if let Some(mode) = TASKBAR_MODES.get(d.selected() as usize) {
                let changed_presence = {
                    let mut c = state.cfg.borrow_mut();
                    let was = c.contains_module("taskbar");
                    c.set_taskbar_mode(mode);
                    was != c.contains_module("taskbar")
                };
                row_tb_len.set_visible(matches!(*mode, "titles" | "both"));
                if changed_presence {
                    rebuild_modules_ui(&state);
                }
                state.preview.queue_draw();
            }
        }
    ));
    bind_scale!(sc_tb_len, taskbar_max_len);

    // Bottom action bar.
    let footer = gtk::Box::new(Orientation::Horizontal, 8);
    let btn_reset = gtk::Button::with_label("Сбросить");
    btn_reset.add_css_class("ps-btn");
    btn_reset.connect_clicked(glib::clone!(
        #[strong]
        state,
        move |_| {
            apply_preset(&mut state.cfg.borrow_mut(), "plume");
            state.css_buf.set_text("");
            if let Some(ref f) = *state.refresh_controls.borrow() {
                f();
            }
            rebuild_modules_ui(&state);
            state.preview.queue_draw();
            state.status_lbl.set_text("Выбраны стандартные настройки");
        }
    ));
    let btn_cancel = gtk::Button::with_label("Отмена");
    btn_cancel.add_css_class("ps-btn");
    btn_cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| dialog.close()
    ));
    let btn_save = gtk::Button::with_label("Сохранить и применить");
    btn_save.add_css_class("ps-btn-primary");
    btn_save.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        dialog,
        move |_| {
            let (start, end) = state.css_buf.bounds();
            let css_text = state.css_buf.text(&start, &end, false).to_string();
            if let Err(err) = save_custom_css(&css_text) {
                state.status_lbl.set_text(&err);
                return;
            }
            let cfg_snap = {
                let mut c = state.cfg.borrow_mut();
                if c.memory_crit <= c.memory_warn {
                    c.memory_crit = (c.memory_warn + 1).min(100);
                }
                c.show_memory = c.contains_module("memory");
                c.clone()
            };
            if let Err(err) = cfg_snap.save() {
                state.status_lbl.set_text(&format!("Ошибка сохранения: {err}"));
                return;
            }
            let _ = std::env::var_os("PLUME_RUNTIME").is_some()
                && plume::start(c"plume-apply-theme", Some(c"--panel"));
            (state.on_saved)(&cfg_snap);
            dialog.close();
        }
    ));

    footer.append(&btn_reset);
    footer.append(&status_lbl);
    footer.append(&btn_cancel);
    footer.append(&btn_save);
    root.append(&footer);

    dialog.present();
}

#[cfg(test)]
mod tests {
    use super::preview_layout;

    #[test]
    fn preview_keeps_middle_centred_until_a_side_needs_room() {
        assert_eq!(preview_layout(400.0, [40.0, 80.0, 120.0], 8.0), (1.0, 160.0, 280.0));
        assert_eq!(preview_layout(400.0, [40.0, 80.0, 200.0], 8.0), (1.0, 112.0, 200.0));
    }

    #[test]
    fn crowded_preview_fits_both_gaps_without_overlaps() {
        let (fit, center, right) = preview_layout(160.0, [104.0, 80.0, 120.0], 8.0);
        assert_eq!((fit, center, right), (0.5, 112.0, 200.0));
    }
}
