use crate::color::{DialInk, Rgb8, srgb_u8_to_linear};
use crate::sense::SenseSnapshot;
use crate::state::FaceKind;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use std::fs;
use std::process::Command;
use std::sync::OnceLock;

pub const DIAL_SIZE: usize = 480;
const CAP_RATIO: f32 = 0.73;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy)]
pub struct TextBox {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

#[derive(Debug, Clone, Copy)]
struct Reading {
    name: &'static str,
    v: f32,
    f: f32,
    hot: bool,
    limit: f32,
}

static SYSTEM_FONT: OnceLock<FontArc> = OnceLock::new();

fn system_mono_bold() -> &'static FontArc {
    SYSTEM_FONT.get_or_init(load_system_mono_bold)
}

fn load_system_mono_bold() -> FontArc {
    let mut paths = Vec::new();
    if let Ok(out) = Command::new("fc-match")
        .args(["-f", "%{file}\n", "monospace:style=Bold"])
        .output()
        && out.status.success()
    {
        let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !p.is_empty() {
            paths.push(p);
        }
    }
    for fallback in [
        "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Bold.ttf",
        "/usr/share/fonts/TTF/JetBrainsMono-Bold.ttf",
        "/usr/share/fonts/TTF/CaskaydiaMonoNerdFont-Bold.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono-Bold.ttf",
    ] {
        paths.push(fallback.to_string());
    }

    for p in paths {
        if let Ok(bytes) = fs::read(&p)
            && let Ok(font) = FontArc::try_from_vec(bytes)
        {
            return font;
        }
    }
    panic!("no system monospace Bold TTF font found under fc-match or /usr/share/fonts");
}

/// Convert a CSS / QML `font.pixelSize` (`em` square in pixels) into `ab_glyph`'s `PxScale`
/// (`ascent - descent`), so glyph cap heights and character advances match QML and HTML canvas.
fn css_px_scale(font: &FontArc, css_px: f32) -> PxScale {
    let upem = font.units_per_em().unwrap_or(1000.0);
    PxScale::from(css_px * font.height_unscaled() / upem)
}

/// Render the selected 480x480 circular face (`Block`, `Mark`, or `Columns`) into an RGB24 buffer.
pub fn render_face_rgb(face: FaceKind, ink: DialInk, sense: &SenseSnapshot) -> Vec<u8> {
    let mut canvas = PlateCanvas::new(ink);
    match face {
        FaceKind::Block => draw_block(&mut canvas, sense),
        FaceKind::Mark => draw_mark(&mut canvas, sense),
        FaceKind::Columns => draw_columns(&mut canvas, sense),
    }
    canvas.buf
}

/// Backwards-compatible entry point rendering the default `Block` face.
pub fn render_rest_dial_rgb(ink: DialInk, sense: &SenseSnapshot, _show_numeral: bool) -> Vec<u8> {
    render_face_rgb(FaceKind::Block, ink, sense)
}

/// Scale a 480x480 sRGB frame in place for night or idle dimming.
pub fn attenuate_rgb_frame(buf: &mut [u8], srgb_scale: f32) {
    let s = srgb_scale.clamp(0.0, 1.0);
    if s >= 0.999 {
        return;
    }
    for byte in buf.iter_mut() {
        *byte = ((*byte as f32) * s).round() as u8;
    }
}

struct PlateCanvas {
    buf: Vec<u8>,
    ink: DialInk,
    font: &'static FontArc,
    boxes: Vec<TextBox>,
}

impl PlateCanvas {
    fn new(ink: DialInk) -> Self {
        let mut buf = vec![0u8; DIAL_SIZE * DIAL_SIZE * 3];
        for px in buf.as_chunks_mut::<3>().0 {
            *px = [ink.ground.r, ink.ground.g, ink.ground.b];
        }
        Self {
            buf,
            ink,
            font: system_mono_bold(),
            boxes: Vec::new(),
        }
    }

    fn stop(&self, t: f32) -> Rgb8 {
        let idx = (t * 4.0).floor().clamp(0.0, 3.0) as usize;
        self.ink.stops[idx]
    }

    fn lit(&self, t: f32) -> Rgb8 {
        let s = self.stop(t);
        if self.ink.is_light {
            blend_rgb(s, self.ink.ink, 0.18)
        } else {
            s
        }
    }

    fn dim(&self, t: f32) -> Rgb8 {
        blend_rgb(self.ink.ground, self.lit(t), 0.24)
    }

    fn on_red(&self) -> Rgb8 {
        if contrast(self.ink.ground, self.ink.urgent) >= contrast(self.ink.ink, self.ink.urgent) {
            self.ink.ground
        } else {
            self.ink.ink
        }
    }

    /// Fill an axis-aligned rectangle in center-origin coordinates (`(-240..240, -240..240)`).
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, col: Rgb8) {
        let x0 = (240.0 + x).round().clamp(0.0, DIAL_SIZE as f32) as usize;
        let y0 = (240.0 + y).round().clamp(0.0, DIAL_SIZE as f32) as usize;
        let x1 = (240.0 + x + w).round().clamp(0.0, DIAL_SIZE as f32) as usize;
        let y1 = (240.0 + y + h).round().clamp(0.0, DIAL_SIZE as f32) as usize;
        for py in y0..y1 {
            let row_off = py * DIAL_SIZE;
            for px in x0..x1 {
                let idx = (row_off + px) * 3;
                self.buf[idx] = col.r;
                self.buf[idx + 1] = col.g;
                self.buf[idx + 2] = col.b;
            }
        }
    }

    fn mono_advance(&self, size: f32) -> f32 {
        let scaled = self.font.as_scaled(css_px_scale(self.font, size));
        scaled.h_advance(scaled.glyph_id('0'))
    }

    fn draw_char(&mut self, ch: char, left_center: f32, baseline_center: f32, size: f32, col: Rgb8) {
        if ch == ' ' {
            return;
        }
        let scale = css_px_scale(self.font, size);
        let scaled = self.font.as_scaled(scale);
        let glyph = scaled
            .glyph_id(ch)
            .with_scale_and_position(scale, ab_glyph::point(240.0 + left_center, 240.0 + baseline_center));
        if let Some(outlined) = self.font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            let min_x = bounds.min.x.floor() as i32;
            let min_y = bounds.min.y.floor() as i32;
            let buf = &mut self.buf;
            outlined.draw(|gx, gy, cov| {
                if cov <= 0.002 {
                    return;
                }
                let px = min_x + gx as i32;
                let py = min_y + gy as i32;
                if px < 0 || py < 0 || px >= DIAL_SIZE as i32 || py >= DIAL_SIZE as i32 {
                    return;
                }
                let a = cov.clamp(0.0, 1.0);
                let idx = (py as usize * DIAL_SIZE + px as usize) * 3;
                buf[idx] = ((buf[idx] as f32) * (1.0 - a) + (col.r as f32) * a).round() as u8;
                buf[idx + 1] =
                    ((buf[idx + 1] as f32) * (1.0 - a) + (col.g as f32) * a).round() as u8;
                buf[idx + 2] =
                    ((buf[idx + 2] as f32) * (1.0 - a) + (col.b as f32) * a).round() as u8;
            });
        }
    }

    /// Draw a single line of multi-colored text spans where `y` is the top of the capitals.
    fn row(
        &mut self,
        parts: &[(&str, Rgb8)],
        x: f32,
        y: f32,
        size: f32,
        align: Align,
        track: f32,
    ) {
        let step = self.mono_advance(size) + track;
        let char_count: usize = parts.iter().map(|(s, _)| s.chars().count()).sum();
        if char_count == 0 {
            return;
        }
        let width = (char_count as f32) * step - track;
        let mut left = match align {
            Align::Left => x,
            Align::Center => x - width * 0.5,
            Align::Right => x - width,
        };
        let base = (y + CAP_RATIO * size).round();
        self.boxes.push(TextBox {
            l: left,
            t: y,
            r: left + width,
            b: base,
        });
        for &(text, col) in parts {
            for ch in text.chars() {
                self.draw_char(ch, left.round(), base, size, col);
                left += step;
            }
        }
    }

    /// Draw a hero temperature number with a raised `0.6x` degree ring and optional hot red backing block.
    fn temp(&mut self, r: &Reading, x: f32, y: f32, size: f32, align: Align, pad: f32) {
        let digits = format!("{}", r.v.round() as i32);
        let char_count = digits.chars().count();
        let step = self.mono_advance(size);
        let width = (char_count as f32) * step + 0.3 * size;
        let left = match align {
            Align::Left => x,
            Align::Right => x - width,
            Align::Center => x - width * 0.5 + 0.07 * size,
        };
        let base = (y + CAP_RATIO * size).round();
        self.boxes.push(TextBox {
            l: left,
            t: y,
            r: left + width,
            b: base,
        });
        if pad > 0.0 && r.hot {
            self.rect(
                (left - pad).round(),
                y - pad,
                (width + pad * 2.0).round(),
                base - y + pad * 2.0,
                self.ink.urgent,
            );
        }
        let col = if r.hot { self.on_red() } else { self.ink.ink };
        for (i, ch) in digits.chars().enumerate() {
            self.draw_char(ch, (left + (i as f32) * step).round(), base, size, col);
        }
        let deg_size = size * 0.6;
        let deg_x = (left + (char_count as f32) * step - 0.04 * size).round();
        let deg_base = (y + CAP_RATIO * deg_size).round();
        self.draw_char('°', deg_x, deg_base, deg_size, col);
    }

    fn label(&mut self, r: &Reading, x: f32, y: f32, size: f32, align: Align, filled: bool) {
        let col = if r.hot && filled {
            self.on_red()
        } else {
            self.ink.accent
        };
        self.row(&[(r.name, col)], x, y, size, align, 4.0);
    }
}

fn share(v: f32, limit: f32) -> f32 {
    ((v - 25.0) / (limit - 25.0).max(1.0)).clamp(0.0, 1.0)
}

fn make_reading(name: &'static str, v: f32, limit: f32) -> Reading {
    let f = share(v, limit);
    Reading {
        name,
        v,
        f,
        hot: f >= 0.98,
        limit,
    }
}

fn extract_pair(sense: &SenseSnapshot) -> (Reading, Reading) {
    let cpu = make_reading("CPU", sense.cpu_temp_c.unwrap_or(25.0), sense.cpu_limit_c);
    let second = if let Some(ref g) = sense.gpu {
        make_reading("GPU", g.temp_c, g.limit_c)
    } else {
        make_reading("NVME", sense.nvme_temp_c.unwrap_or(25.0), sense.nvme_limit_c)
    };
    (cpu, second)
}

fn extract_alarm(sense: &SenseSnapshot) -> Option<Reading> {
    if sense.gpu.is_some()
        && let Some(nvme_t) = sense.nvme_temp_c
    {
        let r = make_reading("NVME", nvme_t, sense.nvme_limit_c);
        if r.hot {
            return Some(r);
        }
    }
    if let Some(mem_t) = sense.mem_temp_c {
        let r = make_reading("MEM", mem_t, sense.mem_limit_c);
        if r.hot {
            return Some(r);
        }
    }
    None
}

fn format_vram_gb(mib: u64) -> String {
    let gb = (mib as f32) / 1024.0;
    if gb >= 99.95 {
        format!("{:.0}", gb)
    } else {
        format!("{:.1}", gb)
    }
}

fn draw_support_row(c: &mut PlateCanvas, sense: &SenseSnapshot, y: f32, size: f32) {
    if let Some(hot) = extract_alarm(sense) {
        let label = format!("{} ", hot.name);
        let val = format!("{}°", hot.v.round() as i32);
        let col = c.ink.urgent;
        c.row(&[(&label, col), (&val, col)], 0.0, y, size, Align::Center, 0.0);
        return;
    }
    if let Some(ref g) = sense.gpu {
        let w_str = format!("{}", g.power_w.round() as i32);
        let v_str = format_vram_gb(g.vram_used_mib);
        let fg = c.ink.ink;
        let acc = c.ink.accent;
        c.row(
            &[(&w_str, fg), ("W", acc), ("  ", fg), (&v_str, fg), ("G", acc)],
            0.0,
            y,
            size,
            Align::Center,
            0.0,
        );
    } else {
        let mem_t = sense.mem_temp_c.unwrap_or(25.0).round() as i32;
        let val = format!("{mem_t}°");
        let acc = c.ink.accent;
        let fg = c.ink.ink;
        c.row(&[("MEM ", acc), (&val, fg)], 0.0, y, size, Align::Center, 0.0);
    }
}

/* ---------- 1. Block (Default) ---------- */

fn draw_block(c: &mut PlateCanvas, sense: &SenseSnapshot) {
    const CELL: f32 = 16.0;
    let (a, b) = extract_pair(sense);

    for yi in 0..30 {
        let y = -14.5 + (yi as f32);
        for xi in 0..30 {
            let x = -14.5 + (xi as f32);
            let d = x.hypot(y);
            if y.abs() < 2.0 || d > 13.9 {
                continue;
            }
            let angle = 180.0 - y.abs().atan2(x).to_degrees();
            let t = ((angle - 10.0) / 160.0).clamp(0.0, 1.0);
            let ring = d >= 12.1;
            let r = if y < 0.0 { &a } else { &b };
            let px = (x - 0.5) * CELL;
            let py = (y - 0.5) * CELL;
            if r.hot {
                c.rect(px, py, CELL, CELL, c.ink.urgent);
            } else if ring {
                let col = if t <= r.f { c.lit(t) } else { c.dim(t) };
                c.rect(px, py, CELL, CELL, col);
            }
        }
    }

    c.label(&a, 0.0, -166.0, 30.0, Align::Center, true);
    c.temp(&a, 0.0, -130.0, 108.0, Align::Center, 0.0);
    draw_support_row(c, sense, -15.0, 40.0);
    c.temp(&b, 0.0, 51.0, 108.0, Align::Center, 0.0);
    c.label(&b, 0.0, 144.0, 30.0, Align::Center, true);
}

/* ---------- 2. Mark (Omarchy double-walled emblem meter) ---------- */

fn walk_grid(points: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut path = vec![points[0]];
    for &(tx, ty) in &points[1..] {
        let (mut cx, mut cy) = *path.last().unwrap();
        while cx != tx || cy != ty {
            cx += (tx - cx).signum();
            cy += (ty - cy).signum();
            path.push((cx, cy));
        }
    }
    path
}

fn draw_mark(c: &mut PlateCanvas, sense: &SenseSnapshot) {
    const M: f32 = 19.0;
    let (a, b) = extract_pair(sense);
    let outer = walk_grid(&[(8, 16), (0, 16), (0, 0), (16, 0), (16, 16), (11, 16)]);
    let inner = walk_grid(&[(12, 2), (14, 2), (14, 14), (2, 14), (2, 2), (8, 2)]);
    let spokes: [(i32, i32, usize); 3] = [(8, 15, 0), (1, 8, 16), (8, 1, 32)];

    let shade = |c: &PlateCanvas, r: &Reading, idx: usize, len: usize| -> Rgb8 {
        if r.hot {
            return c.ink.urgent;
        }
        let t = (idx as f32) / ((len.saturating_sub(1)).max(1) as f32);
        if t <= r.f { c.lit(t) } else { c.dim(t) }
    };

    for (i, &(col, line)) in outer.iter().enumerate() {
        let color = shade(c, &a, i, outer.len());
        c.rect(-162.0 + (col as f32) * M, -162.0 + (line as f32) * M, M, M, color);
    }
    for (i, &(col, line)) in inner.iter().enumerate() {
        let color = shade(c, &b, i, inner.len());
        c.rect(-162.0 + (col as f32) * M, -162.0 + (line as f32) * M, M, M, color);
    }
    for &(col, line, outer_idx) in &spokes {
        let color = shade(c, &a, outer_idx, outer.len());
        c.rect(-162.0 + (col as f32) * M, -162.0 + (line as f32) * M, M, M, color);
    }

    if a.hot {
        c.rect(-101.0, -101.0, 201.0, 99.0, c.ink.urgent);
    }
    if b.hot {
        c.rect(-101.0, 1.0, 201.0, 99.0, c.ink.urgent);
    }

    c.label(&a, 0.0, -93.0, 26.0, Align::Center, true);
    c.temp(&a, 0.0, -64.0, 76.0, Align::Center, 0.0);
    c.label(&b, 0.0, 9.0, 26.0, Align::Center, true);
    c.temp(&b, 0.0, 38.0, 76.0, Align::Center, 0.0);

    let hot = extract_alarm(sense);
    if let Some(ref g) = sense.gpu {
        let w_str = format!("{}", g.power_w.round() as i32);
        let fg = c.ink.ink;
        let acc = c.ink.accent;
        c.row(&[(&w_str, fg), ("W", acc)], 0.0, -212.0, 36.0, Align::Center, 0.0);
    }
    if let Some(hr) = hot {
        let lbl = format!("{} ", hr.name);
        let val = format!("{}°", hr.v.round() as i32);
        let urg = c.ink.urgent;
        c.row(&[(&lbl, urg), (&val, urg)], 0.0, 185.0, 36.0, Align::Center, 0.0);
    } else if let Some(ref g) = sense.gpu {
        let v_str = format_vram_gb(g.vram_used_mib);
        let fg = c.ink.ink;
        let acc = c.ink.accent;
        c.row(&[(&v_str, fg), ("G", acc)], 0.0, 185.0, 36.0, Align::Center, 0.0);
    }
}

/* ---------- 3. Columns (Twin 14-segment level stacks + all 6 readings) ---------- */

fn draw_columns(c: &mut PlateCanvas, sense: &SenseSnapshot) {
    let (a, b) = extract_pair(sense);
    let hot_alarm = extract_alarm(sense);

    for (right_idx, r) in [a, b].iter().enumerate() {
        let is_right = right_idx == 1;
        let on = (r.f * 14.0).round().max(1.0) as usize;
        let bar_x = if is_right { 6.0 } else { -54.0 };
        for i in 0..14 {
            let t = (i as f32 + 0.5) / 14.0;
            let col = if r.hot {
                c.ink.urgent
            } else if i < on {
                c.lit(t)
            } else {
                c.dim(t)
            };
            c.rect(bar_x, 171.0 - (i as f32) * 28.0, 48.0, 22.0, col);
        }

        let x = if is_right { 68.0 } else { -68.0 };
        let align = if is_right { Align::Left } else { Align::Right };
        c.label(r, x, -84.0, 28.0, align, false);
        c.temp(r, x, -50.0, 72.0, align, 6.0);

        let fg = c.ink.ink;
        let acc = c.ink.accent;
        let urg = c.ink.urgent;

        if let Some(ref g) = sense.gpu {
            if is_right {
                let w_str = format!("{}", g.power_w.round() as i32);
                let v_str = format_vram_gb(g.vram_used_mib);
                c.row(&[(&w_str, fg), ("W", acc)], x, 26.0, 26.0, align, 0.0);
                c.row(&[(&v_str, fg), ("G", acc)], x, 59.0, 26.0, align, 0.0);
            } else {
                let nvme = make_reading("NVME", sense.nvme_temp_c.unwrap_or(25.0), sense.nvme_limit_c);
                let mem = make_reading("MEM", sense.mem_temp_c.unwrap_or(25.0), sense.mem_limit_c);
                let nvme_val = format!("{}°", nvme.v.round() as i32);
                let mem_val = format!("{}°", mem.v.round() as i32);
                c.row(
                    &[
                        ("NVME ", if nvme.hot { urg } else { acc }),
                        (&nvme_val, if nvme.hot { urg } else { fg }),
                    ],
                    x,
                    26.0,
                    26.0,
                    align,
                    0.0,
                );
                c.row(
                    &[
                        ("MEM ", if mem.hot { urg } else { acc }),
                        (&mem_val, if mem.hot { urg } else { fg }),
                    ],
                    x,
                    59.0,
                    26.0,
                    align,
                    0.0,
                );
            }
        } else {
            let max_val = format!("{}°", r.limit.round() as i32);
            c.row(&[("MAX ", acc), (&max_val, fg)], x, 26.0, 26.0, align, 0.0);
            if !is_right && let Some(hr) = hot_alarm {
                let lbl = format!("{} ", hr.name);
                let val = format!("{}°", hr.v.round() as i32);
                c.row(&[(&lbl, urg), (&val, urg)], x, 59.0, 26.0, align, 0.0);
            }
        }
    }
}

fn blend_rgb(a: Rgb8, b: Rgb8, t: f32) -> Rgb8 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { ((x as f32) * (1.0 - t) + (y as f32) * t).round() as u8 };
    Rgb8::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b))
}

fn luminance(c: Rgb8) -> f32 {
    0.2126 * srgb_u8_to_linear(c.r)
        + 0.7152 * srgb_u8_to_linear(c.g)
        + 0.0722 * srgb_u8_to_linear(c.b)
}

fn contrast(a: Rgb8, b: Rgb8) -> f32 {
    let x = luminance(a);
    let y = luminance(b);
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::ThemePalette;
    use crate::sense::GpuSense;
    use std::path::Path;

    fn sample_sense(cpu: f32, gpu: Option<(f32, f32, u64)>, nvme: f32, mem: f32) -> SenseSnapshot {
        SenseSnapshot {
            cpu_temp_c: Some(cpu),
            cpu_limit_c: 95.0,
            nvme_temp_c: Some(nvme),
            nvme_limit_c: 88.0,
            mem_temp_c: Some(mem),
            mem_limit_c: 85.0,
            gpu: gpu.map(|(t, w, vram_mib)| GpuSense {
                name: "Test GPU".to_string(),
                temp_c: t,
                limit_c: 88.0,
                power_w: w,
                power_limit_w: 400.0,
                fan_pct: Some(50),
                vram_used_mib: vram_mib,
                vram_total_mib: 12288,
            }),
            headroom_load: 0.5,
            cpu_load_norm: 0.5,
            gpu_load_norm: 0.5,
            hottest_c: cpu,
            fault: cpu >= 94.0,
        }
    }

    #[test]
    fn all_three_faces_pass_circle_bounds_and_non_overlap_audit() {
        let pal = ThemePalette::default();
        let chord = pal.scene_chord_with_bg(Path::new("/nonexistent"), 1.0);
        let ink = pal.dial_ink(&chord);

        let states = [
            ("cool_idle", sample_sense(41.0, Some((32.0, 38.0, 1638)), 35.0, 33.0)),
            ("ai_load", sample_sense(76.0, Some((73.0, 358.0, 11059)), 54.0, 49.0)),
            ("thermal_limit", sample_sense(95.0, Some((88.0, 400.0, 12288)), 81.0, 74.0)),
            ("three_digits_all_hot", sample_sense(100.0, Some((100.0, 400.0, 12288)), 100.0, 100.0)),
            ("cpu_only_three_digits", sample_sense(100.0, None, 100.0, 100.0)),
            ("coldest", sample_sense(9.0, Some((8.0, 8.0, 410)), 9.0, 9.0)),
        ];

        for face in [FaceKind::Block, FaceKind::Mark, FaceKind::Columns] {
            for (label, sense) in &states {
                let mut canvas = PlateCanvas::new(ink);
                match face {
                    FaceKind::Block => draw_block(&mut canvas, sense),
                    FaceKind::Mark => draw_mark(&mut canvas, sense),
                    FaceKind::Columns => draw_columns(&mut canvas, sense),
                }
                assert_eq!(canvas.buf.len(), DIAL_SIZE * DIAL_SIZE * 3);

                for (i, p) in canvas.boxes.iter().enumerate() {
                    let reach_x = (-p.l).max(p.r);
                    let reach_y = (-p.t).max(p.b);
                    let reach = reach_x.hypot(reach_y);
                    assert!(
                        reach <= 236.5,
                        "face {:?} state {label}: text box {p:?} reaches {reach:.1}px (>236.5px circle margin)",
                        face
                    );
                    for q in &canvas.boxes[i + 1..] {
                        let overlaps = p.l < q.r && q.l < p.r && p.t < q.b && q.t < p.b;
                        assert!(
                            !overlaps,
                            "face {:?} state {label}: text boxes overlap: {p:?} vs {q:?}",
                            face
                        );
                    }
                }
            }
        }
    }
}
