//! Harmonious theme palette generator: HSL custom tint + perceptual OKLab/CIE-L* Material 3 tokens
//! and wallpaper seed color extraction (zero external crates).

use std::{collections::HashMap, path::Path};

fn parse_rgb(hex: &str) -> Option<(f64, f64, f64)> {
    let b = hex.as_bytes();
    if b.len() != 7 || b[0] != b'#' || !b[1..].iter().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let ch = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok().map(|v| v as f64 / 255.0);
    Some((ch(1)?, ch(3)?, ch(5)?))
}

fn rgb_to_hex(r: f64, g: f64, b: f64) -> String {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b))
}

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn rgb_to_hsl(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if (max - r).abs() < 1e-6 {
        ((g - b) / d).rem_euclid(6.0) * 60.0
    } else if (max - g).abs() < 1e-6 {
        ((b - r) / d + 2.0) * 60.0
    } else {
        ((r - g) / d + 4.0) * 60.0
    };
    (h, s, l)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hp.rem_euclid(2.0) - 1.0).abs());
    let (r1, g1, b1) = match hp.floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c * 0.5;
    (r1 + m, g1 + m, b1 + m)
}

fn hsl_hex(h: f64, s: f64, l: f64) -> String {
    let (r, g, b) = hsl_to_rgb(h, s, l);
    rgb_to_hex(r, g, b)
}

pub fn is_light_tint(seed_hex: &str) -> bool {
    let Some((r, g, b)) = parse_rgb(seed_hex) else {
        return false;
    };
    relative_lum(r, g, b) >= 0.50
}

pub fn relative_lum_hex(hex: &str) -> f64 {
    parse_rgb(hex).map_or(0.0, |(r, g, b)| relative_lum(r, g, b))
}

pub fn contrast_ratio(a: &str, b: &str) -> f64 {
    let (la, lb) = (relative_lum_hex(a), relative_lum_hex(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn relative_lum(r: f64, g: f64, b: f64) -> f64 {
    0.2126 * srgb_to_linear(r) + 0.7152 * srgb_to_linear(g) + 0.0722 * srgb_to_linear(b)
}

pub fn blend_hex(a: &str, b: &str, t: f64) -> String {
    let (ra, ga, ba) = parse_rgb(a).unwrap_or((0.0, 0.0, 0.0));
    let (rb, gb, bb) = parse_rgb(b).unwrap_or((1.0, 1.0, 1.0));
    let t = t.clamp(0.0, 1.0);
    rgb_to_hex(ra + (rb - ra) * t, ga + (gb - ga) * t, ba + (bb - ba) * t)
}

pub fn on_color(bg_hex: &str) -> &'static str {
    let (r, g, b) = parse_rgb(bg_hex).unwrap_or((0.18, 0.50, 0.90));
    if relative_lum(r, g, b) > 0.179 {
        "#000000"
    } else {
        "#ffffff"
    }
}

// --- OKLab / OKLCH perceptual color space (Bjorn Ottosson) & CIE L* Tone mapping ---

fn srgb_to_oklch(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let lr = srgb_to_linear(r);
    let lg = srgb_to_linear(g);
    let lb = srgb_to_linear(b);

    let l = 0.412_221_470_8 * lr + 0.536_332_536_3 * lg + 0.051_445_992_9 * lb;
    let m = 0.211_903_498_2 * lr + 0.680_699_545_1 * lg + 0.107_396_956_6 * lb;
    let s = 0.088_302_461_9 * lr + 0.281_718_837_6 * lg + 0.629_978_700_5 * lb;

    let l_ = l.cbrt();
    let m_ = m.cbrt();
    let s_ = s.cbrt();

    let ok_l = 0.210_454_255_3 * l_ + 0.793_617_785_0 * m_ - 0.004_072_046_8 * s_;
    let ok_a = 1.977_998_495_1 * l_ - 2.428_592_205_0 * m_ + 0.450_593_709_9 * s_;
    let ok_b = 0.025_904_037_1 * l_ + 0.782_771_766_2 * m_ - 0.808_675_766_0 * s_;

    let c = (ok_a * ok_a + ok_b * ok_b).sqrt();
    let h = ok_b.atan2(ok_a).to_degrees().rem_euclid(360.0);
    (ok_l, c, h)
}

fn oklch_to_linear_rgb(ok_l: f64, c: f64, h_deg: f64) -> (f64, f64, f64) {
    let rad = h_deg.to_radians();
    let a = c * rad.cos();
    let b = c * rad.sin();

    let l_ = ok_l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m_ = ok_l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s_ = ok_l - 0.089_484_177_5 * a - 1.291_485_548_0 * b;

    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;

    let r = 4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s;
    let g = -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s;
    let bl = -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701_0 * s;
    (r, g, bl)
}

fn in_srgb_gamut(r: f64, g: f64, b: f64) -> bool {
    const EPS: f64 = 1e-4;
    (-EPS..=1.0 + EPS).contains(&r)
        && (-EPS..=1.0 + EPS).contains(&g)
        && (-EPS..=1.0 + EPS).contains(&b)
}

/// Convert Material 3 Tone (CIE L* in 0..=100) to CIE relative luminance Y.
fn tone_to_luminance(tone: f64) -> f64 {
    let t = tone.clamp(0.0, 100.0);
    if t <= 8.0 {
        t / 903.296_296_3
    } else {
        let f = (t + 16.0) / 116.0;
        f * f * f
    }
}

/// Compute a sRGB hex color at the exact perceptual Material 3 tone (CIE L*),
/// gamut-mapping smoothly by reducing chroma when needed.
pub fn tone_hex(hue_deg: f64, target_chroma: f64, tone: f64) -> String {
    if tone <= 0.0 {
        return "#000000".to_owned();
    }
    if tone >= 100.0 {
        return "#ffffff".to_owned();
    }
    let target_y = tone_to_luminance(tone);
    let max_c = target_chroma.clamp(0.0, 0.32);

    // Solve for ok_l giving target CIE Y at chroma c (binary search, monotonic).
    let solve_l = |c: f64| -> (f64, (f64, f64, f64)) {
        let mut lo = 0.0;
        let mut hi = 1.0;
        let mut best_l = target_y.cbrt();
        let mut best_rgb = oklch_to_linear_rgb(best_l, c, hue_deg);
        for _ in 0..18 {
            let mid = (lo + hi) * 0.5;
            let rgb = oklch_to_linear_rgb(mid, c, hue_deg);
            let y = 0.2126 * rgb.0 + 0.7152 * rgb.1 + 0.0722 * rgb.2;
            best_l = mid;
            best_rgb = rgb;
            if y < target_y {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (best_l, best_rgb)
    };

    let (_, rgb0) = solve_l(max_c);
    let final_rgb = if in_srgb_gamut(rgb0.0, rgb0.1, rgb0.2) {
        rgb0
    } else {
        let mut lo = 0.0;
        let mut hi = max_c;
        let mut ok_rgb = oklch_to_linear_rgb(target_y.cbrt(), 0.0, hue_deg);
        for _ in 0..14 {
            let mid = (lo + hi) * 0.5;
            let (_, rgb) = solve_l(mid);
            if in_srgb_gamut(rgb.0, rgb.1, rgb.2) {
                ok_rgb = rgb;
                lo = mid;
            } else {
                hi = mid;
            }
        }
        ok_rgb
    };
    rgb_to_hex(
        linear_to_srgb(final_rgb.0),
        linear_to_srgb(final_rgb.1),
        linear_to_srgb(final_rgb.2),
    )
}

/// Official Material Design 3 Tonal Color Scheme derived from a seed `#rrggbb` color.
/// Follows M3 surface container tones:
/// - Light: lowest=100, low=96, default=94, high=92, highest=90, on_surface=10, on_variant=30
/// - Dark:  lowest=4,   low=10, default=12, high=17, highest=22, on_surface=90, on_variant=80
pub fn m3_tokens(seed_hex: &str, light: bool) -> HashMap<String, String> {
    let (r, g, b) = parse_rgb(seed_hex).unwrap_or((0.404, 0.314, 0.643)); // M3 baseline #6750A4
    let (_, seed_c, h) = srgb_to_oklch(r, g, b);
    let primary_c = seed_c.clamp(0.11, 0.21);
    let secondary_c = (primary_c * 0.42).clamp(0.035, 0.065);
    let tertiary_h = (h + 60.0).rem_euclid(360.0);
    let tertiary_c = (primary_c * 0.62).clamp(0.06, 0.12);
    let neutral_c = (primary_c * 0.09).clamp(0.006, 0.015);
    let neutral_var_c = (primary_c * 0.16).clamp(0.012, 0.028);

    let mut m = HashMap::new();
    if light {
        let surf_lowest = tone_hex(h, neutral_c, 100.0);
        let surf_low = tone_hex(h, neutral_c, 96.0);
        let surf = tone_hex(h, neutral_c, 94.0);
        let surf_high = tone_hex(h, neutral_c, 92.0);
        let surf_highest = tone_hex(h, neutral_c, 90.0);
        let on_surf = tone_hex(h, neutral_c, 10.0);
        let on_surf_var = tone_hex(h, neutral_var_c, 30.0);
        let outline = tone_hex(h, neutral_var_c, 50.0);
        let outline_var = tone_hex(h, neutral_var_c, 80.0);
        let primary = tone_hex(h, primary_c, 40.0);
        let on_primary = tone_hex(h, primary_c, 100.0);
        let prim_cont = tone_hex(h, primary_c * 0.68, 90.0);
        let on_prim_cont = tone_hex(h, primary_c, 10.0);
        let sec_cont = tone_hex(h, secondary_c, 90.0);
        let on_sec_cont = tone_hex(h, secondary_c, 10.0);
        let tertiary = tone_hex(tertiary_h, tertiary_c, 40.0);

        m.insert("base".into(), surf_high.clone());
        m.insert("bg".into(), surf_low.clone());
        m.insert("card".into(), surf_lowest.clone());
        m.insert("hover".into(), surf_highest.clone());
        m.insert("border".into(), outline_var.clone());
        m.insert("outline".into(), outline);
        m.insert("outline_variant".into(), outline_var);
        m.insert("fg".into(), on_surf);
        m.insert("muted".into(), on_surf_var);
        m.insert("accent".into(), primary);
        m.insert("on_accent".into(), on_primary);
        m.insert("container".into(), sec_cont);
        m.insert("on_container".into(), on_sec_cont);
        m.insert("primary_container".into(), prim_cont);
        m.insert("on_primary_container".into(), on_prim_cont);
        m.insert("tertiary".into(), tertiary);
        m.insert("surface_lowest".into(), surf_lowest);
        m.insert("surface_low".into(), surf_low);
        m.insert("surface".into(), surf);
        m.insert("surface_high".into(), surf_high);
        m.insert("surface_highest".into(), surf_highest);
        m.insert("danger".into(), "#b3261e".into()); // M3 baseline Error40
        m.insert("positive".into(), tone_hex(150.0, 0.12, 36.0));
    } else {
        let surf_lowest = tone_hex(h, neutral_c, 4.0);
        let surf_low = tone_hex(h, neutral_c, 10.0);
        let surf = tone_hex(h, neutral_c, 12.0);
        let surf_high = tone_hex(h, neutral_c, 17.0);
        let surf_highest = tone_hex(h, neutral_c, 22.0);
        let on_surf = tone_hex(h, neutral_c, 90.0);
        let on_surf_var = tone_hex(h, neutral_var_c, 80.0);
        let outline = tone_hex(h, neutral_var_c, 60.0);
        let outline_var = tone_hex(h, neutral_var_c, 30.0);
        let primary = tone_hex(h, primary_c * 0.90, 80.0);
        let on_primary = tone_hex(h, primary_c, 20.0);
        let prim_cont = tone_hex(h, primary_c * 0.78, 30.0);
        let on_prim_cont = tone_hex(h, primary_c * 0.85, 90.0);
        let sec_cont = tone_hex(h, secondary_c, 30.0);
        let on_sec_cont = tone_hex(h, secondary_c, 90.0);
        let tertiary = tone_hex(tertiary_h, tertiary_c * 0.85, 80.0);

        m.insert("base".into(), surf_lowest.clone());
        m.insert("bg".into(), surf.clone());
        m.insert("card".into(), surf_high.clone());
        m.insert("hover".into(), surf_highest.clone());
        m.insert("border".into(), outline_var.clone());
        m.insert("outline".into(), outline);
        m.insert("outline_variant".into(), outline_var);
        m.insert("fg".into(), on_surf);
        m.insert("muted".into(), on_surf_var);
        m.insert("accent".into(), primary);
        m.insert("on_accent".into(), on_primary);
        m.insert("container".into(), sec_cont);
        m.insert("on_container".into(), on_sec_cont);
        m.insert("primary_container".into(), prim_cont);
        m.insert("on_primary_container".into(), on_prim_cont);
        m.insert("tertiary".into(), tertiary);
        m.insert("surface_lowest".into(), surf_lowest);
        m.insert("surface_low".into(), surf_low);
        m.insert("surface".into(), surf);
        m.insert("surface_high".into(), surf_high);
        m.insert("surface_highest".into(), surf_highest);
        m.insert("danger".into(), "#f2b8b5".into()); // M3 baseline Error80
        m.insert("positive".into(), tone_hex(150.0, 0.11, 78.0));
    }
    m
}

/// Extract a harmonious seed color from raw RGB/RGBA pixels following Material Color Utilities
/// `Score` heuristics (excited hue proportions over a 30-degree smoothing window).
pub fn extract_seed_from_pixels(
    pixels: &[u8],
    width: usize,
    height: usize,
    rowstride: usize,
    n_channels: usize,
) -> Option<String> {
    if width == 0 || height == 0 || n_channels < 3 {
        return None;
    }
    let mut hue_weights = [0.0f64; 360];
    let mut hue_chroma_sum = [0.0f64; 360];
    let mut total_weight = 0.0f64;

    for y in 0..height {
        let row_start = y.checked_mul(rowstride)?;
        for x in 0..width {
            let idx = row_start.checked_add(x * n_channels)?;
            let Some(px) = pixels.get(idx..idx + n_channels) else {
                continue;
            };
            if n_channels >= 4 && px[3] < 128 {
                continue;
            }
            let r = px[0] as f64 / 255.0;
            let g = px[1] as f64 / 255.0;
            let b = px[2] as f64 / 255.0;
            let (ok_l, c, h) = srgb_to_oklch(r, g, b);
            // Ignore near-black, near-white, and desaturated pixels.
            if ok_l < 0.22 || ok_l > 0.90 || c < 0.035 {
                continue;
            }
            let bin = (h.round() as usize) % 360;
            let w = 1.0 + c * 4.0;
            hue_weights[bin] += w;
            hue_chroma_sum[bin] += c * w;
            total_weight += w;
        }
    }
    if total_weight <= 1e-6 {
        return None;
    }

    let mut best_hue = 285usize; // fallback M3 violet hue
    let mut best_score = -1.0f64;
    let mut best_chroma = 0.14f64;

    for hue in 0..360 {
        let mut excited_w = 0.0;
        let mut excited_c = 0.0;
        for delta in -15isize..=15 {
            let bin = (hue as isize + delta).rem_euclid(360) as usize;
            excited_w += hue_weights[bin];
            excited_c += hue_chroma_sum[bin];
        }
        if excited_w <= 1e-6 {
            continue;
        }
        let proportion = excited_w / total_weight;
        let avg_chroma = excited_c / excited_w;
        // Prefer hues present across meaningful image area with healthy chroma.
        let chroma_score = ((avg_chroma - 0.05) / 0.18).clamp(0.0, 1.0);
        let score = proportion * 0.70 + chroma_score * 0.30;
        if score > best_score {
            best_score = score;
            best_hue = hue;
            best_chroma = avg_chroma.clamp(0.11, 0.20);
        }
    }

    if best_score < 0.0 {
        return None;
    }
    Some(tone_hex(best_hue as f64, best_chroma, 50.0))
}

/// Downscale a wallpaper image file with `gdk-pixbuf` and extract its Material You seed color.
pub fn extract_seed_from_file(path: &Path) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if matches!(
        ext.as_str(),
        "mp4" | "m4v" | "mkv" | "webm" | "mov" | "avi" | "wmv" | "flv" | "ogv" | "ogg"
    ) {
        return None;
    }
    let pixbuf = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, 64, 64, true).ok()?;
    let w = usize::try_from(pixbuf.width()).ok()?;
    let h = usize::try_from(pixbuf.height()).ok()?;
    let stride = usize::try_from(pixbuf.rowstride()).ok()?;
    let ch = usize::try_from(pixbuf.n_channels()).ok()?;
    let bytes = pixbuf.read_pixel_bytes();
    extract_seed_from_pixels(bytes.as_ref(), w, h, stride, ch)
}

pub fn custom_tokens(seed_hex: &str) -> HashMap<String, String> {
    let (r, g, b) = parse_rgb(seed_hex).unwrap_or((0.36, 0.16, 0.62));
    let (h, s, l) = rgb_to_hsl(r, g, b);
    let mut map = HashMap::new();
    let entries: [(&str, String); 9] = if relative_lum(r, g, b) >= 0.50 {
        let s_soft = s.clamp(0.18, 0.55);
        [
            ("base", hsl_hex(h, s_soft, 0.90)),
            ("bg", hsl_hex(h, s_soft * 0.85, 0.95)),
            ("card", hsl_hex(h, s_soft * 0.45, 0.99)),
            ("hover", hsl_hex(h, s_soft, 0.85)),
            ("border", hsl_hex(h, s_soft * 1.05, 0.78)),
            ("fg", hsl_hex(h, s_soft.min(0.32), 0.14)),
            ("muted", hsl_hex(h, s_soft.min(0.28), 0.36)),
            ("danger", "#b92735".to_owned()),
            ("positive", "#107253".to_owned()),
        ]
    } else {
        let s_rich = s.clamp(0.28, 0.58);
        let mut base_l = l.clamp(0.13, 0.20);
        // Green, cyan, and yellow hues have higher relative luminance at the same HSL L.
        while base_l > 0.07 {
            let (br, bg, bb) = hsl_to_rgb(h, s_rich, (base_l + 0.05).min(0.26));
            if relative_lum(br, bg, bb) <= 0.06 {
                break;
            }
            base_l -= 0.015;
        }
        [
            ("base", hsl_hex(h, s_rich, base_l)),
            ("bg", hsl_hex(h, s_rich, (base_l + 0.05).min(0.26))),
            ("card", hsl_hex(h, s_rich, (base_l + 0.11).min(0.33))),
            ("hover", hsl_hex(h, s_rich, (base_l + 0.18).min(0.40))),
            ("border", hsl_hex(h, (s_rich * 0.95).clamp(0.24, 0.52), (base_l + 0.27).min(0.49))),
            ("fg", hsl_hex(h, s_rich.min(0.35), 0.97)),
            ("muted", hsl_hex(h, s_rich.min(0.42), 0.82)),
            ("danger", "#ff8fa8".to_owned()),
            ("positive", "#6ad9b3".to_owned()),
        ]
    };
    for (k, v) in entries {
        map.insert(k.to_owned(), v);
    }
    map
}

pub fn custom_palette_css(seed_hex: &str) -> String {
    let t = custom_tokens(seed_hex);
    format!(
        "@define-color plume_base {};\n\
         @define-color plume_bg {};\n\
         @define-color plume_card {};\n\
         @define-color plume_hover {};\n\
         @define-color plume_border {};\n\
         @define-color plume_fg {};\n\
         @define-color plume_muted {};\n\
         @define-color plume_danger {};\n\
         @define-color plume_positive {};\n",
        t["base"], t["bg"], t["card"], t["hover"], t["border"],
        t["fg"], t["muted"], t["danger"], t["positive"],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_readable_dark_and_light_tinted_palettes() {
        for seed in ["#8b5cf6", "#14532d", "#4d7c0f", "#0e7490", "#a16207", "#7f1d1d", "#fde68a", "#e0f2fe"] {
            let tokens = custom_tokens(seed);
            assert_eq!(tokens.len(), 9);
            assert!(contrast_ratio(&tokens["fg"], &tokens["bg"]) > 7.0, "seed {seed}");
            assert!(contrast_ratio(&tokens["fg"], &tokens["base"]) > 7.0, "seed {seed}");
            assert!(contrast_ratio(&tokens["muted"], &tokens["bg"]) > 4.5, "seed {seed}");
        }
        assert!(is_light_tint("#fde68a"));
        assert!(!is_light_tint("#8b5cf6"));
        let css = custom_palette_css("#8b5cf6");
        assert!(css.contains("@define-color plume_base #"));
    }

    #[test]
    fn m3_tonal_palettes_meet_contrast_and_tone_ordering() {
        for seed in ["#6750a4", "#0061a4", "#006e1c", "#984061", "#b87300", "#1b6d6d"] {
            for light in [false, true] {
                let t = m3_tokens(seed, light);
                assert!(contrast_ratio(&t["fg"], &t["bg"]) >= 7.0, "seed {seed} light={light}");
                assert!(contrast_ratio(&t["fg"], &t["card"]) >= 7.0, "seed {seed} light={light}");
                assert!(contrast_ratio(&t["muted"], &t["bg"]) >= 4.5, "seed {seed} light={light}");
                assert!(contrast_ratio(&t["on_accent"], &t["accent"]) >= 4.5, "seed {seed} light={light}");
                let l_low = relative_lum_hex(&t["surface_lowest"]);
                let l_high = relative_lum_hex(&t["surface_highest"]);
                if light {
                    assert!(l_low > l_high, "light lowest should be brighter than highest");
                } else {
                    assert!(l_low < l_high, "dark lowest should be darker than highest");
                }
            }
        }
    }

    #[test]
    fn extracts_dominant_chromatic_seed_from_pixels() {
        // 8x8 mostly teal image with a few neutral grey pixels.
        let mut px = Vec::with_capacity(8 * 8 * 4);
        for i in 0..64 {
            if i < 12 {
                px.extend_from_slice(&[128, 128, 128, 255]);
            } else {
                px.extend_from_slice(&[18, 148, 138, 255]);
            }
        }
        let seed = extract_seed_from_pixels(&px, 8, 8, 32, 4).expect("seed");
        let (r, g, b) = parse_rgb(&seed).unwrap();
        let (_, c, h) = srgb_to_oklch(r, g, b);
        assert!(c > 0.08, "expected chromatic seed, got {seed}");
        assert!((160.0..=220.0).contains(&h), "expected teal hue, got {h} ({seed})");

        // Pure greyscale image yields None.
        let grey = vec![120u8; 4 * 4 * 3];
        assert!(extract_seed_from_pixels(&grey, 4, 4, 12, 3).is_none());
    }
}
