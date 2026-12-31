//! Reusable Cairo vector shapes for Material You (M3 Expressive) and Nothing OS.

use gtk::gdk;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

pub fn set_hex_rgba(cr: &gtk::cairo::Context, hex: &str, alpha: f64) {
    let rgba = gdk::RGBA::parse(hex).unwrap_or(gdk::RGBA::BLACK);
    cr.set_source_rgba(
        f64::from(rgba.red()),
        f64::from(rgba.green()),
        f64::from(rgba.blue()),
        alpha,
    );
}

/// Trace a smooth M3 Expressive scalloped/cookie polygon (`lobes` = 12 for clock, 8 for sunny, 4 for clover).
pub fn scallop_path(cr: &gtk::cairo::Context, cx: f64, cy: f64, radius: f64, lobes: usize, amp: f64) {
    let steps = (lobes * 20).max(96);
    for i in 0..=steps {
        let t = (i as f64 / steps as f64) * TAU;
        let r = radius * (1.0 + amp * (lobes as f64 * t).cos());
        let x = cx + r * t.cos();
        let y = cy + r * t.sin();
        if i == 0 {
            cr.move_to(x, y);
        } else {
            cr.line_to(x, y);
        }
    }
    cr.close_path();
}

/// Trace an organic M3 Expressive pebble/blob contour tilted slightly for weather/badge accents.
pub fn pebble_path(cr: &gtk::cairo::Context, cx: f64, cy: f64, rx: f64, ry: f64, rot: f64) {
    let steps = 96usize;
    let (sr, cr_r) = rot.sin_cos();
    for i in 0..=steps {
        let t = (i as f64 / steps as f64) * TAU;
        let wobble = 1.0 + 0.08 * (2.0 * t + 0.6).cos() + 0.045 * (3.0 * t - 0.9).sin();
        let lx = rx * wobble * t.cos();
        let ly = ry * wobble * t.sin();
        let x = cx + lx * cr_r - ly * sr;
        let y = cy + lx * sr + ly * cr_r;
        if i == 0 {
            cr.move_to(x, y);
        } else {
            cr.line_to(x, y);
        }
    }
    cr.close_path();
}

/// Draw the signature Material 3 Expressive 12-lobe scalloped analog clock widget.
#[allow(clippy::too_many_arguments)]
pub fn draw_m3_clock(
    cr: &gtk::cairo::Context,
    w: i32,
    h: i32,
    hour: f64,
    minute: f64,
    second: f64,
    container_hex: &str,
    accent_hex: &str,
    on_container_hex: &str,
    day_short: &str,
) {
    let size = f64::from(w.min(h));
    let cx = f64::from(w) * 0.5;
    let cy = f64::from(h) * 0.5;
    let outer_r = size * 0.43;

    // 12-lobe cookie/scallop dial body
    scallop_path(cr, cx, cy, outer_r, 12, 0.055);
    set_hex_rgba(cr, container_hex, 1.0);
    let _ = cr.fill();

    // Orbiting seconds dot (M3 Expressive clock motif)
    let sec_ang = (second / 60.0) * TAU - FRAC_PI_2;
    let sec_r = outer_r * 0.72;
    cr.arc(cx + sec_ang.cos() * sec_r, cy + sec_ang.sin() * sec_r, size * 0.044, 0.0, TAU);
    set_hex_rgba(cr, on_container_hex, 0.94);
    let _ = cr.fill();

    // Hour hand (thick capsule in accent tone)
    let hr_ang = (((hour % 12.0) + minute / 60.0) / 12.0) * TAU - FRAC_PI_2;
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    cr.set_line_width((size * 0.095).max(5.0));
    set_hex_rgba(cr, accent_hex, 1.0);
    cr.move_to(cx, cy);
    cr.line_to(cx + hr_ang.cos() * outer_r * 0.44, cy + hr_ang.sin() * outer_r * 0.44);
    let _ = cr.stroke();

    // Minute hand (bright capsule in on-container ink)
    let min_ang = ((minute + second / 60.0) / 60.0) * TAU - FRAC_PI_2;
    cr.set_line_width((size * 0.075).max(4.0));
    set_hex_rgba(cr, on_container_hex, 1.0);
    cr.move_to(cx, cy);
    cr.line_to(cx + min_ang.cos() * outer_r * 0.60, cy + min_ang.sin() * outer_r * 0.60);
    let _ = cr.stroke();

    // Subtle date curved along upper-right inner rim (clears hand tips at all minutes)
    if !day_short.is_empty() {
        cr.select_font_face("Roboto Flex", gtk::cairo::FontSlant::Normal, gtk::cairo::FontWeight::Bold);
        cr.set_font_size((size * 0.078).max(8.5));
        set_hex_rgba(cr, accent_hex, 0.96);
        let _ = cr.save();
        cr.translate(cx + outer_r * 0.46, cy - outer_r * 0.54);
        cr.rotate(0.72);
        if let Ok(ext) = cr.text_extents(day_short) {
            cr.move_to(-ext.width() * 0.5, ext.height() * 0.5);
            let _ = cr.show_text(day_short);
        }
        let _ = cr.restore();
    }

    // Tiny center pivot pin
    cr.arc(cx, cy, size * 0.025, 0.0, TAU);
    set_hex_rgba(cr, container_hex, 1.0);
    let _ = cr.fill();
}

/// Draw the signature Nothing OS dot-matrix / Glyph-ring analog clock with one red signal dot.
#[allow(clippy::too_many_arguments)]
pub fn draw_nothing_clock(
    cr: &gtk::cairo::Context,
    w: i32,
    h: i32,
    hour: f64,
    minute: f64,
    second: f64,
    card_hex: &str,
    fg_hex: &str,
    muted_hex: &str,
    border_hex: &str,
    signal_hex: &str,
) {
    let size = f64::from(w.min(h));
    let cx = f64::from(w) * 0.5;
    let cy = f64::from(h) * 0.5;
    let outer_r = size * 0.45;

    // Minimal circle face with crisp 1px border
    cr.arc(cx, cy, outer_r, 0.0, TAU);
    set_hex_rgba(cr, card_hex, 1.0);
    let _ = cr.fill_preserve();
    cr.set_line_width(1.0);
    set_hex_rgba(cr, border_hex, 1.0);
    let _ = cr.stroke();

    // 12 dot-matrix hour markers (cardinal dots slightly larger)
    let tick_r = outer_r * 0.80;
    for i in 0..12 {
        let ang = (i as f64 / 12.0) * TAU - FRAC_PI_2;
        let is_cardinal = i % 3 == 0;
        let r_dot = if is_cardinal { size * 0.024 } else { size * 0.015 };
        cr.arc(cx + ang.cos() * tick_r, cy + ang.sin() * tick_r, r_dot, 0.0, TAU);
        set_hex_rgba(cr, if is_cardinal { fg_hex } else { muted_hex }, if is_cardinal { 0.95 } else { 0.55 });
        let _ = cr.fill();
    }

    // Hour & minute crisp hairline hands built from clean lines
    let hr_ang = (((hour % 12.0) + minute / 60.0) / 12.0) * TAU - FRAC_PI_2;
    let min_ang = ((minute + second / 60.0) / 60.0) * TAU - FRAC_PI_2;
    cr.set_line_cap(gtk::cairo::LineCap::Round);

    cr.set_line_width((size * 0.044).max(2.6));
    set_hex_rgba(cr, fg_hex, 1.0);
    cr.move_to(cx, cy);
    cr.line_to(cx + hr_ang.cos() * outer_r * 0.45, cy + hr_ang.sin() * outer_r * 0.45);
    let _ = cr.stroke();

    cr.set_line_width((size * 0.028).max(1.8));
    set_hex_rgba(cr, fg_hex, 0.92);
    cr.move_to(cx, cy);
    cr.line_to(cx + min_ang.cos() * outer_r * 0.66, cy + min_ang.sin() * outer_r * 0.66);
    let _ = cr.stroke();

    // Signature single Nothing Red (#D71921) seconds dot orbiting along the Glyph track
    let sec_ang = (second / 60.0) * TAU - FRAC_PI_2;
    let sec_r = outer_r * 0.90;
    cr.arc(cx + sec_ang.cos() * sec_r, cy + sec_ang.sin() * sec_r, (size * 0.036).max(2.8), 0.0, TAU);
    set_hex_rgba(cr, signal_hex, 1.0);
    let _ = cr.fill();

    // Center dot
    cr.arc(cx, cy, (size * 0.028).max(2.0), 0.0, TAU);
    set_hex_rgba(cr, fg_hex, 1.0);
    let _ = cr.fill();

    // Subtle faint glyph arc bottom-left (reference to Nothing Phone Glyph bar)
    cr.set_line_width(1.5);
    set_hex_rgba(cr, fg_hex, 0.22);
    cr.arc(cx, cy, outer_r * 0.62, PI * 0.68, PI * 0.94);
    let _ = cr.stroke();
}
