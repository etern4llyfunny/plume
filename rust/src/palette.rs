//! Harmonious theme palette generator from a single `#rrggbb` seed color.

use std::collections::HashMap;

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

fn relative_lum(r: f64, g: f64, b: f64) -> f64 {
    let lin = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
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

    fn lum(hex: &str) -> f64 {
        let (r, g, b) = parse_rgb(hex).unwrap();
        let lin = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    fn contrast(a: &str, b: &str) -> f64 {
        let (la, lb) = (lum(a), lum(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    #[test]
    fn generates_readable_dark_and_light_tinted_palettes() {
        for seed in ["#8b5cf6", "#14532d", "#4d7c0f", "#0e7490", "#a16207", "#7f1d1d", "#fde68a", "#e0f2fe"] {
            let tokens = custom_tokens(seed);
            assert_eq!(tokens.len(), 9);
            assert!(contrast(&tokens["fg"], &tokens["bg"]) > 7.0, "seed {seed}");
            assert!(contrast(&tokens["fg"], &tokens["base"]) > 7.0, "seed {seed}");
            assert!(contrast(&tokens["muted"], &tokens["bg"]) > 4.5, "seed {seed}");
        }
        assert!(is_light_tint("#fde68a"));
        assert!(!is_light_tint("#8b5cf6"));
        let css = custom_palette_css("#8b5cf6");
        assert!(css.contains("@define-color plume_base #"));
    }
}
