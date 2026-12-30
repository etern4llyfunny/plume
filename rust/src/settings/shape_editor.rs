use super::model::config_dir;
use gtk::{
    Align, Orientation, cairo, gdk, gdk_pixbuf, glib, prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
};

pub const MASK_SIZE: usize = 512;
const CANVAS_DISPLAY: i32 = 336;
const MIN_COVERAGE: f64 = 0.05;
const MAX_UNDO: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Lasso,
    Brush,
    Eraser,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Rect,
    Rounded,
    Capsule,
    Oval,
    Chamfer,
}

#[derive(Clone)]
pub struct ShapeMask {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl ShapeMask {
    pub fn filled(width: usize, height: usize, value: u8) -> Self {
        Self {
            width,
            height,
            data: vec![value; width * height],
        }
    }

    pub fn from_preset(preset: Preset, width: usize, height: usize) -> Self {
        let mut mask = Self::filled(width, height, 0);
        let w = width as f64;
        let h = height as f64;
        let hw = w * 0.5;
        let hh = h * 0.5;
        for y in 0..height {
            let py = y as f64 + 0.5;
            for x in 0..width {
                let px = x as f64 + 0.5;
                let a = match preset {
                    Preset::Rect => 255,
                    Preset::Rounded => sdf_rounded_alpha(px, py, hw, hh, w.min(h) * 0.14),
                    Preset::Capsule => sdf_rounded_alpha(px, py, hw, hh, w.min(h) * 0.48),
                    Preset::Oval => {
                        let nx = (px - hw) / (hw - 2.0).max(1.0);
                        let ny = (py - hh) / (hh - 2.0).max(1.0);
                        let d = (nx * nx + ny * ny).sqrt() - 1.0;
                        let px_d = d * w.min(h) * 0.5;
                        ((0.5 - px_d).clamp(0.0, 1.0) * 255.0).round() as u8
                    }
                    Preset::Chamfer => {
                        let dx = (px - hw).abs();
                        let dy = (py - hh).abs();
                        let cut = w.min(h) * 0.16;
                        let d_box = (dx - (hw - 1.0)).max(dy - (hh - 1.0));
                        let d_diag = (dx + dy - (hw + hh - 2.0 - cut)) * std::f64::consts::FRAC_1_SQRT_2;
                        let d = d_box.max(d_diag);
                        ((0.5 - d).clamp(0.0, 1.0) * 255.0).round() as u8
                    }
                };
                mask.data[y * width + x] = a;
            }
        }
        mask
    }

    pub fn coverage(&self) -> f64 {
        if self.data.is_empty() {
            return 0.0;
        }
        let filled = self.data.iter().filter(|&&a| a >= 128).count();
        filled as f64 / self.data.len() as f64
    }

    pub fn stroke_segment(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, radius: f64, erase: bool) {
        if self.width == 0 || self.height == 0 {
            return;
        }
        let pad = radius + 2.0;
        let min_x = (x0.min(x1) - pad).floor().max(0.0) as usize;
        let max_x = (x0.max(x1) + pad).ceil().min(self.width as f64 - 1.0) as usize;
        let min_y = (y0.min(y1) - pad).floor().max(0.0) as usize;
        let max_y = (y0.max(y1) + pad).ceil().min(self.height as f64 - 1.0) as usize;
        if min_x > max_x || min_y > max_y {
            return;
        }
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len_sq = dx * dx + dy * dy;
        for y in min_y..=max_y {
            let py = y as f64 + 0.5;
            let row = y * self.width;
            for x in min_x..=max_x {
                let px = x as f64 + 0.5;
                let t = if len_sq > 1e-6 {
                    (((px - x0) * dx + (py - y0) * dy) / len_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let cx = x0 + t * dx;
                let cy = y0 + t * dy;
                let dist = (px - cx).hypot(py - cy);
                let cov = ((radius + 0.75 - dist) / 1.5).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let val = (cov * 255.0).round() as u8;
                let slot = &mut self.data[row + x];
                if erase {
                    let inv = 255u8.saturating_sub(val);
                    *slot = (*slot).min(inv);
                } else {
                    *slot = (*slot).max(val);
                }
            }
        }
    }

    pub fn fill_polygon(&mut self, points: &[(f64, f64)]) {
        if points.len() < 3 || self.width == 0 || self.height == 0 {
            return;
        }
        let mut min_y = self.height as f64;
        let mut max_y = 0.0f64;
        let mut min_x = self.width as f64;
        let mut max_x = 0.0f64;
        for &(x, y) in points {
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        let x0 = min_x.floor().max(0.0) as usize;
        let x1 = max_x.ceil().min(self.width as f64 - 1.0) as usize;
        let y0 = min_y.floor().max(0.0) as usize;
        let y1 = max_y.ceil().min(self.height as f64 - 1.0) as usize;
        if x0 > x1 || y0 > y1 {
            return;
        }
        self.data.fill(0);

        // 2x2 supersampled scanline even-odd fill for smooth anti-aliased edges.
        let mut hits = Vec::with_capacity(64);
        for y in y0..=y1 {
            let row = y * self.width;
            let mut accum = vec![0u8; x1 - x0 + 1];
            for sy in 0..2 {
                let fy = y as f64 + (sy as f64 + 0.5) * 0.5;
                hits.clear();
                let mut prev = points[points.len() - 1];
                for &curr in points {
                    let (ax, ay) = prev;
                    let (bx, by) = curr;
                    if (ay <= fy && by > fy) || (by <= fy && ay > fy) {
                        let t = (fy - ay) / (by - ay);
                        hits.push(ax + t * (bx - ax));
                    }
                    prev = curr;
                }
                hits.sort_by(f64::total_cmp);
                for pair in hits.as_chunks::<2>().0 {
                    let lx = pair[0].max(x0 as f64);
                    let rx = pair[1].min(x1 as f64 + 1.0);
                    if rx <= lx {
                        continue;
                    }
                    for sx in 0..2 {
                        let sub = (sx as f64 + 0.5) * 0.5;
                        let start = (lx - sub).ceil().max(x0 as f64) as usize;
                        let end_excl = (rx - sub).ceil().min(x1 as f64 + 1.0) as usize;
                        if start < end_excl {
                            for x in start..end_excl {
                                accum[x - x0] = accum[x - x0].saturating_add(1);
                            }
                        }
                    }
                }
            }
            for (i, &count) in accum.iter().enumerate() {
                if count > 0 {
                    self.data[row + x0 + i] = ((count as u16 * 255) / 4) as u8;
                }
            }
        }
    }

    pub fn to_rgba_bytes(&self, rgb: (u8, u8, u8)) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.data.len() * 4);
        for &a in &self.data {
            out.push(rgb.0);
            out.push(rgb.1);
            out.push(rgb.2);
            out.push(a);
        }
        out
    }

    pub fn to_texture(&self, rgb: (u8, u8, u8)) -> gdk::Texture {
        let bytes = glib::Bytes::from_owned(self.to_rgba_bytes(rgb));
        gdk::MemoryTexture::new(
            self.width as i32,
            self.height as i32,
            gdk::MemoryFormat::R8g8b8a8,
            &bytes,
            self.width * 4,
        )
        .upcast()
    }

    pub fn save_png(&self, path: &Path) -> Result<(), String> {
        let tex = self.to_texture((255, 255, 255));
        let png = tex.save_to_png_bytes();
        plume::runtime::write_bytes_changed(path, png.as_ref())
            .map(|_| ())
            .map_err(|err| format!("Не удалось сохранить маску окна: {err}"))
    }

    pub fn load_png(path: &Path) -> Option<Self> {
        let path_str = path.to_str()?;
        plume::runtime::valid_shape_mask_path(Some(path_str))?;
        let pixbuf = gdk_pixbuf::Pixbuf::from_file_at_scale(
            path,
            MASK_SIZE as i32,
            MASK_SIZE as i32,
            false,
        )
        .ok()?;
        let w = pixbuf.width() as usize;
        let h = pixbuf.height() as usize;
        let channels = pixbuf.n_channels() as usize;
        let stride_raw = pixbuf.rowstride();
        if stride_raw <= 0 {
            return None;
        }
        let stride = stride_raw as usize;
        let has_alpha = pixbuf.has_alpha();
        let bytes = pixbuf.read_pixel_bytes();
        let raw = bytes.as_ref();
        if w != MASK_SIZE || h != MASK_SIZE || channels < 3 {
            return None;
        }
        let needed = (h - 1).checked_mul(stride)?.checked_add(w.checked_mul(channels)?)?;
        if raw.len() < needed {
            return None;
        }
        let mut data = vec![0u8; w * h];
        for y in 0..h {
            let row = y * stride;
            for x in 0..w {
                let idx = row + x * channels;
                let a = if has_alpha && channels >= 4 {
                    raw[idx + 3]
                } else {
                    raw[idx]
                };
                data[y * w + x] = a;
            }
        }
        let mask = Self {
            width: w,
            height: h,
            data,
        };
        (mask.coverage() >= MIN_COVERAGE).then_some(mask)
    }
}

fn sdf_rounded_alpha(px: f64, py: f64, hw: f64, hh: f64, radius: f64) -> u8 {
    let rr = radius.clamp(0.0, hw.min(hh));
    let qx = (px - hw).abs() - (hw - rr);
    let qy = (py - hh).abs() - (hh - rr);
    let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rr;
    ((0.5 - dist).clamp(0.0, 1.0) * 255.0).round() as u8
}

pub fn default_mask_path() -> PathBuf {
    config_dir().join("window-shape.png")
}

pub fn load_or_default_mask() -> ShapeMask {
    let path = default_mask_path();
    ShapeMask::load_png(&path).unwrap_or_else(|| ShapeMask::from_preset(Preset::Rounded, MASK_SIZE, MASK_SIZE))
}

pub fn render_mask_preview(mask: &ShapeMask, size: i32, accent_hex: &str, light: bool) -> gdk::Texture {
    let s = size.max(16) as usize;
    let mut pixels = vec![0u8; s * s * 4];
    let accent = gdk::RGBA::parse(accent_hex).unwrap_or_else(|_| gdk::RGBA::new(0.18, 0.50, 0.90, 1.0));
    let ar = (accent.red() * 255.0).round() as f64;
    let ag = (accent.green() * 255.0).round() as f64;
    let ab = (accent.blue() * 255.0).round() as f64;
    let (c1, c2) = if light { (222.0, 234.0) } else { (34.0, 44.0) };
    let cell = (s / 8).max(4);
    for y in 0..s {
        let my = ((y as f64 + 0.5) * mask.height as f64 / s as f64).min(mask.height as f64 - 1.0) as usize;
        for x in 0..s {
            let mx = ((x as f64 + 0.5) * mask.width as f64 / s as f64).min(mask.width as f64 - 1.0) as usize;
            let a = mask.data[my * mask.width + mx] as f64 / 255.0;
            let checker = if ((x / cell) + (y / cell)) % 2 == 0 { c1 } else { c2 };
            let bar = if y * 6 < s { 0.35 } else { 0.0 };
            let fr = (ar * (1.0 - bar) + 255.0 * bar * 0.25).clamp(0.0, 255.0);
            let fg = (ag * (1.0 - bar) + 255.0 * bar * 0.25).clamp(0.0, 255.0);
            let fb = (ab * (1.0 - bar) + 255.0 * bar * 0.25).clamp(0.0, 255.0);
            let r = (checker * (1.0 - a) + fr * a).round() as u8;
            let g = (checker * (1.0 - a) + fg * a).round() as u8;
            let b = (checker * (1.0 - a) + fb * a).round() as u8;
            let idx = (y * s + x) * 4;
            pixels[idx] = r;
            pixels[idx + 1] = g;
            pixels[idx + 2] = b;
            pixels[idx + 3] = 255;
        }
    }
    let bytes = glib::Bytes::from_owned(pixels);
    gdk::MemoryTexture::new(s as i32, s as i32, gdk::MemoryFormat::R8g8b8a8, &bytes, s * 4).upcast()
}

struct EditorState {
    mask: RefCell<ShapeMask>,
    cached_surface: RefCell<Option<cairo::ImageSurface>>,
    mask_dirty: Cell<bool>,
    undo: RefCell<Vec<Vec<u8>>>,
    tool: Cell<Tool>,
    brush_radius: Cell<f64>,
    lasso_points: RefCell<Vec<(f64, f64)>>,
    drag_last: Cell<Option<(f64, f64)>>,
    cursor_pos: Cell<Option<(f64, f64)>>,
    accent: gdk::RGBA,
    light: bool,
    area: gtk::DrawingArea,
    undo_btn: gtk::Button,
    error_lbl: gtk::Label,
}

impl EditorState {
    fn push_undo(&self) {
        let mut stack = self.undo.borrow_mut();
        if stack.len() >= MAX_UNDO {
            stack.remove(0);
        }
        stack.push(self.mask.borrow().data.clone());
        drop(stack);
        self.undo_btn.set_sensitive(true);
    }

    fn undo(&self) {
        let Some(prev) = self.undo.borrow_mut().pop() else {
            return;
        };
        self.mask.borrow_mut().data = prev;
        self.lasso_points.borrow_mut().clear();
        self.drag_last.set(None);
        self.mask_dirty.set(true);
        self.undo_btn.set_sensitive(!self.undo.borrow().is_empty());
        self.error_lbl.set_visible(false);
        self.area.queue_draw();
    }

    fn to_mask_coords(&self, x: f64, y: f64) -> (f64, f64) {
        let w = self.area.width().max(1) as f64;
        let h = self.area.height().max(1) as f64;
        (
            (x / w * MASK_SIZE as f64).clamp(0.0, MASK_SIZE as f64),
            (y / h * MASK_SIZE as f64).clamp(0.0, MASK_SIZE as f64),
        )
    }

    fn draw(&self, cr: &cairo::Context, width: i32, height: i32) {
        let w = width.max(1) as f64;
        let h = height.max(1) as f64;
        let cell = 16.0;
        let (c1, c2) = if self.light { (0.86, 0.92) } else { (0.12, 0.16) };
        let mut y = 0.0;
        let mut row = 0;
        while y < h {
            let mut x = 0.0;
            let mut col = row % 2;
            while x < w {
                let c = if col % 2 == 0 { c1 } else { c2 };
                cr.set_source_rgb(c, c, c + 0.02);
                cr.rectangle(x, y, cell, cell);
                let _ = cr.fill();
                x += cell;
                col += 1;
            }
            y += cell;
            row += 1;
        }

        // Draw masked window mockup (reuse cached Cairo surface across hover repaints).
        if self.mask_dirty.get() || self.cached_surface.borrow().is_none() {
            let mask = self.mask.borrow();
            let mut argb = vec![0u8; mask.width * mask.height * 4];
            let (bg_r, bg_g, bg_b) = if self.light { (246u8, 248u8, 252u8) } else { (26u8, 30u8, 38u8) };
            let (hdr_r, hdr_g, hdr_b) = if self.light { (228u8, 233u8, 241u8) } else { (19u8, 22u8, 28u8) };
            let ac_r = (self.accent.red() * 255.0).round() as u8;
            let ac_g = (self.accent.green() * 255.0).round() as u8;
            let ac_b = (self.accent.blue() * 255.0).round() as u8;
            for py in 0..mask.height {
                let is_hdr = py < 56;
                for px in 0..mask.width {
                    let a = mask.data[py * mask.width + px] as u16;
                    let (r, g, b) = if is_hdr {
                        (hdr_r, hdr_g, hdr_b)
                    } else if (56..60).contains(&py) {
                        (ac_r, ac_g, ac_b)
                    } else {
                        (bg_r, bg_g, bg_b)
                    };
                    // Premultiplied BGRA (native little-endian Cairo ARGB32).
                    let i = (py * mask.width + px) * 4;
                    argb[i] = ((b as u16 * a) / 255) as u8;
                    argb[i + 1] = ((g as u16 * a) / 255) as u8;
                    argb[i + 2] = ((r as u16 * a) / 255) as u8;
                    argb[i + 3] = a as u8;
                }
            }
            let surf = cairo::ImageSurface::create_for_data(
                argb,
                cairo::Format::ARgb32,
                mask.width as i32,
                mask.height as i32,
                (mask.width * 4) as i32,
            )
            .ok();
            self.cached_surface.replace(surf);
            self.mask_dirty.set(false);
        }

        if let Some(ref surf) = *self.cached_surface.borrow() {
            let _ = cr.save();
            cr.scale(w / MASK_SIZE as f64, h / MASK_SIZE as f64);
            let _ = cr.set_source_surface(surf, 0.0, 0.0);
            let _ = cr.paint_with_alpha(0.92);
            let _ = cr.restore();
        }

        // Keep the title bar guide visible on both themes.
        let ink = if self.light { 0.0 } else { 1.0 };
        let _ = cr.save();
        cr.set_source_rgba(ink, ink, ink, 0.16);
        cr.set_line_width(1.0);
        cr.rectangle(0.5, 0.5, w - 1.0, h - 1.0);
        let _ = cr.stroke();
        cr.set_source_rgba(ink, ink, ink, 0.48);
        cr.set_dash(&[4.0, 4.0], 0.0);
        let hdr_y = h * (56.0 / MASK_SIZE as f64);
        cr.move_to(0.0, hdr_y);
        cr.line_to(w, hdr_y);
        let _ = cr.stroke();
        cr.set_dash(&[], 0.0);
        let _ = cr.restore();

        // Live lasso preview.
        let pts = self.lasso_points.borrow();
        if pts.len() >= 2 {
            let sx = w / MASK_SIZE as f64;
            let sy = h / MASK_SIZE as f64;
            cr.move_to(pts[0].0 * sx, pts[0].1 * sy);
            for &(px, py) in &pts[1..] {
                cr.line_to(px * sx, py * sy);
            }
            cr.close_path();
            cr.set_source_rgba(
                self.accent.red() as f64,
                self.accent.green() as f64,
                self.accent.blue() as f64,
                0.28,
            );
            let _ = cr.fill_preserve();
            cr.set_source_rgba(
                self.accent.red() as f64,
                self.accent.green() as f64,
                self.accent.blue() as f64,
                0.95,
            );
            cr.set_line_width(2.0);
            cr.set_dash(&[6.0, 4.0], 0.0);
            let _ = cr.stroke();
            cr.set_dash(&[], 0.0);
        }
        drop(pts);

        // Live brush/eraser outline cursor.
        if let Some((cx, cy)) = self.cursor_pos.get()
            && matches!(self.tool.get(), Tool::Brush | Tool::Eraser)
        {
            let r = self.brush_radius.get() * (w / MASK_SIZE as f64);
            cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
            if self.tool.get() == Tool::Eraser {
                cr.set_source_rgba(0.95, 0.35, 0.35, 0.9);
            } else {
                cr.set_source_rgba(
                    self.accent.red() as f64,
                    self.accent.green() as f64,
                    self.accent.blue() as f64,
                    0.9,
                );
            }
            cr.set_line_width(1.5);
            let _ = cr.stroke();
        }
    }
}

pub fn open_shape_editor(
    parent: &gtk::Window,
    accent_hex: &str,
    light: bool,
    on_saved: impl Fn(PathBuf, ShapeMask) + 'static,
) {
    let dialog = plume::dialog_window(parent, "Редактор формы окна", 560, 696);
    let root = gtk::Box::new(Orientation::Vertical, 12);
    root.add_css_class("ps-page");
    root.add_css_class("narrow");
    dialog.set_child(Some(&root));

    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
    let editor = gtk::Box::new(Orientation::Vertical, 8);
    scroll.set_child(Some(&editor));
    root.append(&scroll);

    let hint = plume::label(
        "Обведите окно лассо или уточните края кистью и ластиком. Пунктир показывает нижнюю границу заголовка.",
        "ps-muted",
    );
    hint.set_wrap(true);
    hint.set_xalign(0.0);
    editor.append(&hint);

    let tools_box = gtk::Box::new(Orientation::Horizontal, 2);
    tools_box.add_css_class("ps-modes");
    tools_box.set_halign(Align::Center);
    let btn_lasso = gtk::ToggleButton::with_label("Лассо");
    let btn_brush = gtk::ToggleButton::with_label("Кисть");
    let btn_eraser = gtk::ToggleButton::with_label("Ластик");
    btn_brush.set_group(Some(&btn_lasso));
    btn_eraser.set_group(Some(&btn_lasso));
    btn_lasso.set_active(true);
    tools_box.append(&btn_lasso);
    tools_box.append(&btn_brush);
    tools_box.append(&btn_eraser);
    editor.append(&tools_box);

    let brush_row = gtk::Box::new(Orientation::Horizontal, 12);
    brush_row.set_halign(Align::Center);
    brush_row.append(&plume::label("Размер кисти", "ps-muted"));
    let brush_scale = gtk::Scale::with_range(Orientation::Horizontal, 8.0, 96.0, 2.0);
    brush_scale.set_size_request(180, -1);
    brush_scale.set_value(36.0);
    brush_scale.set_draw_value(true);
    brush_scale.set_value_pos(gtk::PositionType::Right);
    brush_row.append(&brush_scale);
    brush_row.set_visible(false);
    editor.append(&brush_row);

    let frame = gtk::Frame::new(None);
    frame.set_halign(Align::Center);
    frame.set_overflow(gtk::Overflow::Hidden);
    let area = gtk::DrawingArea::new();
    area.set_content_width(CANVAS_DISPLAY);
    area.set_content_height(CANVAS_DISPLAY);
    area.set_cursor_from_name(Some("crosshair"));
    frame.set_child(Some(&area));
    editor.append(&frame);

    let presets_row = gtk::FlowBox::new();
    presets_row.set_selection_mode(gtk::SelectionMode::None);
    presets_row.set_halign(Align::Center);
    presets_row.set_column_spacing(8);
    presets_row.set_row_spacing(8);
    presets_row.set_max_children_per_line(6);

    let undo_btn = gtk::Button::with_label("Отменить");
    undo_btn.add_css_class("ps-btn");
    undo_btn.set_sensitive(false);
    let fill_btn = gtk::Button::with_label("Залить всё");
    fill_btn.add_css_class("ps-btn");
    let clear_btn = gtk::Button::with_label("Очистить");
    clear_btn.add_css_class("ps-btn");

    let error_lbl = plume::label("", "error");
    error_lbl.set_wrap(true);
    error_lbl.set_visible(false);

    let accent = gdk::RGBA::parse(accent_hex).unwrap_or_else(|_| gdk::RGBA::new(0.18, 0.50, 0.90, 1.0));
    let state = Rc::new(EditorState {
        mask: RefCell::new(load_or_default_mask()),
        cached_surface: RefCell::new(None),
        mask_dirty: Cell::new(true),
        undo: RefCell::new(Vec::new()),
        tool: Cell::new(Tool::Lasso),
        brush_radius: Cell::new(36.0),
        lasso_points: RefCell::new(Vec::new()),
        drag_last: Cell::new(None),
        cursor_pos: Cell::new(None),
        accent,
        light,
        area: area.clone(),
        undo_btn: undo_btn.clone(),
        error_lbl: error_lbl.clone(),
    });

    area.set_draw_func(glib::clone!(
        #[weak]
        state,
        move |_, cr, w, h| state.draw(cr, w, h)
    ));

    let motion = gtk::EventControllerMotion::new();
    motion.connect_motion(glib::clone!(
        #[weak]
        state,
        move |_, x, y| {
            state.cursor_pos.set(Some((x, y)));
            if matches!(state.tool.get(), Tool::Brush | Tool::Eraser) {
                state.area.queue_draw();
            }
        }
    ));
    motion.connect_leave(glib::clone!(
        #[weak]
        state,
        move |_| {
            state.cursor_pos.set(None);
            state.area.queue_draw();
        }
    ));
    area.add_controller(motion);

    let drag = gtk::GestureDrag::new();
    drag.set_button(gdk::BUTTON_PRIMARY);
    let active_tool = Rc::new(Cell::new(None));
    drag.connect_drag_begin(glib::clone!(
        #[weak]
        state,
        #[strong]
        active_tool,
        move |_, x, y| {
            state.error_lbl.set_visible(false);
            let tool = state.tool.get();
            active_tool.set(Some(tool));
            let (mx, my) = state.to_mask_coords(x, y);
            match tool {
                Tool::Lasso => {
                    let mut pts = state.lasso_points.borrow_mut();
                    pts.clear();
                    pts.push((mx, my));
                }
                Tool::Brush | Tool::Eraser => {
                    state.push_undo();
                    state.drag_last.set(Some((mx, my)));
                    state.mask.borrow_mut().stroke_segment(
                        mx,
                        my,
                        mx,
                        my,
                        state.brush_radius.get(),
                        tool == Tool::Eraser,
                    );
                    state.mask_dirty.set(true);
                }
            }
            state.area.queue_draw();
        }
    ));
    drag.connect_drag_update(glib::clone!(
        #[weak]
        state,
        #[strong]
        active_tool,
        move |gesture, ox, oy| {
            let Some(tool) = active_tool.get() else {
                return;
            };
            let Some((sx, sy)) = gesture.start_point() else {
                return;
            };
            let (x, y) = (sx + ox, sy + oy);
            state.cursor_pos.set(Some((x, y)));
            let (mx, my) = state.to_mask_coords(x, y);
            match tool {
                Tool::Lasso => {
                    let mut pts = state.lasso_points.borrow_mut();
                    if pts
                        .last()
                        .is_none_or(|&(lx, ly)| (mx - lx).hypot(my - ly) >= 2.5)
                    {
                        pts.push((mx, my));
                    }
                }
                Tool::Brush | Tool::Eraser => {
                    let (lx, ly) = state.drag_last.get().unwrap_or((mx, my));
                    state.drag_last.set(Some((mx, my)));
                    state.mask.borrow_mut().stroke_segment(
                        lx,
                        ly,
                        mx,
                        my,
                        state.brush_radius.get(),
                        tool == Tool::Eraser,
                    );
                    state.mask_dirty.set(true);
                }
            }
            state.area.queue_draw();
        }
    ));
    drag.connect_drag_end(glib::clone!(
        #[weak]
        state,
        #[strong]
        active_tool,
        move |_, _, _| {
            if active_tool.take() == Some(Tool::Lasso) {
                let pts = state.lasso_points.borrow_mut().drain(..).collect::<Vec<_>>();
                if pts.len() >= 3 {
                    state.push_undo();
                    state.mask.borrow_mut().fill_polygon(&pts);
                    state.mask_dirty.set(true);
                }
            }
            state.drag_last.set(None);
            state.area.queue_draw();
        }
    ));
    drag.connect_cancel(glib::clone!(
        #[weak]
        state,
        #[strong]
        active_tool,
        move |_, _| {
            active_tool.set(None);
            state.lasso_points.borrow_mut().clear();
            state.drag_last.set(None);
            state.area.queue_draw();
        }
    ));
    area.add_controller(drag);

    for (btn, tool, show_brush) in [
        (&btn_lasso, Tool::Lasso, false),
        (&btn_brush, Tool::Brush, true),
        (&btn_eraser, Tool::Eraser, true),
    ] {
        btn.connect_toggled(glib::clone!(
            #[weak]
            state,
            #[weak]
            brush_row,
            move |toggle| {
                if toggle.is_active() {
                    state.tool.set(tool);
                    brush_row.set_visible(show_brush);
                    state.lasso_points.borrow_mut().clear();
                    state.area.queue_draw();
                }
            }
        ));
    }
    brush_scale.connect_value_changed(glib::clone!(
        #[weak]
        state,
        move |sc| {
            state.brush_radius.set(sc.value());
            state.area.queue_draw();
        }
    ));

    for (label, preset) in [
        ("Прямоугольник", Preset::Rect),
        ("Скругление", Preset::Rounded),
        ("Капсула", Preset::Capsule),
        ("Овал", Preset::Oval),
        ("Скосы", Preset::Chamfer),
    ] {
        let b = gtk::Button::with_label(label);
        b.add_css_class("ps-btn");
        b.add_css_class("ps-btn-sm");
        b.connect_clicked(glib::clone!(
            #[weak]
            state,
            move |_| {
                state.push_undo();
                state
                    .mask
                    .replace(ShapeMask::from_preset(preset, MASK_SIZE, MASK_SIZE));
                state.mask_dirty.set(true);
                state.error_lbl.set_visible(false);
                state.area.queue_draw();
            }
        ));
        presets_row.append(&b);
    }
    editor.append(&presets_row);

    let edit_actions = gtk::Box::new(Orientation::Horizontal, 8);
    edit_actions.set_halign(Align::Center);
    edit_actions.append(&undo_btn);
    edit_actions.append(&fill_btn);
    edit_actions.append(&clear_btn);
    editor.append(&edit_actions);

    undo_btn.connect_clicked(glib::clone!(
        #[weak]
        state,
        move |_| state.undo()
    ));
    fill_btn.connect_clicked(glib::clone!(
        #[weak]
        state,
        move |_| {
            state.push_undo();
            state.mask.replace(ShapeMask::filled(MASK_SIZE, MASK_SIZE, 255));
            state.mask_dirty.set(true);
            state.error_lbl.set_visible(false);
            state.area.queue_draw();
        }
    ));
    clear_btn.connect_clicked(glib::clone!(
        #[weak]
        state,
        move |_| {
            state.push_undo();
            state.mask.replace(ShapeMask::filled(MASK_SIZE, MASK_SIZE, 0));
            state.mask_dirty.set(true);
            state.error_lbl.set_visible(false);
            state.area.queue_draw();
        }
    ));

    root.append(&error_lbl);

    let bottom = gtk::Box::new(Orientation::Horizontal, 8);
    bottom.append(&super::widgets::shortcut_label("Super + Q"));
    let safety = plume::label("Закрыть окно", "ps-muted");
    safety.set_hexpand(true);
    safety.set_xalign(0.0);
    safety.set_wrap(true);
    let cancel_btn = gtk::Button::with_label("Отмена");
    cancel_btn.add_css_class("ps-btn");
    let save_btn = gtk::Button::with_label("Сохранить");
    save_btn.add_css_class("ps-btn-primary");
    bottom.append(&safety);
    bottom.append(&cancel_btn);
    bottom.append(&save_btn);
    root.append(&bottom);

    let dlg_cancel = dialog.downgrade();
    cancel_btn.connect_clicked(move |_| {
        if let Some(dlg) = dlg_cancel.upgrade() {
            dlg.close();
        }
    });

    let on_saved = Rc::new(on_saved);
    let dlg_save = dialog.downgrade();
    save_btn.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[strong]
        on_saved,
        move |_| {
            let mask = state.mask.borrow().clone();
            if mask.coverage() < MIN_COVERAGE {
                state
                    .error_lbl
                    .set_text("Увеличьте форму, чтобы окно оставалось видимым");
                state.error_lbl.set_visible(true);
                return;
            }
            let path = default_mask_path();
            if let Err(err) = mask.save_png(&path) {
                state.error_lbl.set_text(&err);
                state.error_lbl.set_visible(true);
                return;
            }
            on_saved(path, mask);
            if let Some(dlg) = dlg_save.upgrade() {
                dlg.close();
            }
        }
    ));

    let keys = gtk::EventControllerKey::new();
    let dlg_keys = dialog.downgrade();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        state,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, mods| {
            if key == gdk::Key::Escape {
                if let Some(dlg) = dlg_keys.upgrade() {
                    dlg.close();
                }
                return glib::Propagation::Stop;
            }
            if mods.contains(gdk::ModifierType::CONTROL_MASK)
                && (key.to_lower() == gdk::Key::z || key.to_lower() == gdk::Key::Cyrillic_ya)
            {
                state.undo();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    dialog.add_controller(keys);

    keep_editor_alive(&dialog, state);
    dialog.present();
}

fn keep_editor_alive(dialog: &gtk::Window, state: Rc<EditorState>) {
    let holder = Rc::new(RefCell::new(Some(state)));
    dialog.connect_destroy(move |_| {
        holder.borrow_mut().take();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_have_valid_coverage_and_expected_corners() {
        for preset in [
            Preset::Rect,
            Preset::Rounded,
            Preset::Capsule,
            Preset::Oval,
            Preset::Chamfer,
        ] {
            let m = ShapeMask::from_preset(preset, 128, 128);
            let cov = m.coverage();
            assert!(cov > 0.60, "preset coverage too small: {cov}");
            assert_eq!(m.data[64 * 128 + 64], 255);
            if preset != Preset::Rect {
                assert_eq!(m.data[0], 0);
            }
        }
    }

    #[test]
    fn lasso_polygon_fills_interior_and_preserves_asymmetry() {
        let mut m = ShapeMask::filled(128, 128, 0);
        // Cut off only the top-right corner.
        m.fill_polygon(&[
            (0.0, 0.0),
            (64.0, 0.0),
            (128.0, 64.0),
            (128.0, 128.0),
            (0.0, 128.0),
        ]);
        assert!(m.data[10 * 128 + 10] >= 200);
        assert_eq!(m.data[10 * 128 + 118], 0);
        assert!(m.data[118 * 128 + 118] >= 200);
        assert!(m.data[118 * 128 + 10] >= 200);
        assert!(m.coverage() > 0.80 && m.coverage() < 0.92);
    }

    #[test]
    fn brush_and_eraser_modify_coverage() {
        let mut m = ShapeMask::filled(128, 128, 0);
        m.stroke_segment(32.0, 64.0, 96.0, 64.0, 16.0, false);
        let painted = m.coverage();
        assert!(painted > 0.12);
        m.stroke_segment(32.0, 64.0, 96.0, 64.0, 8.0, true);
        assert!(m.coverage() < painted);
    }
}
