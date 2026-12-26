use crate::color::{DialInk, Rgb8};
use crate::sense::SenseSnapshot;
use std::f32::consts::PI;

pub const DIAL_SIZE: usize = 480;

/// Render the 480x480 *Rest* / *Load* circular headroom dial ("printed, not displayed")
/// into an RGB24 buffer (`480 * 480 * 3` bytes) using analytic signed-distance anti-aliasing.
///
/// Serves both for direct CLI testing and as `omarigd`'s zero-Qt fallback plate renderer
/// during shell reloads or fullscreen Wayland sessions.
pub fn render_rest_dial_rgb(ink: DialInk, sense: &SenseSnapshot, show_numeral: bool) -> Vec<u8> {
    let mut buf = vec![0u8; DIAL_SIZE * DIAL_SIZE * 3];
    let bg = if sense.fault { ink.urgent } else { ink.ground };
    for px in buf.as_chunks_mut::<3>().0 {
        *px = [bg.r, bg.g, bg.b];
    }

    let cx = 240.0_f32;
    let cy = 240.0_f32;

    // 270-degree open gauge sweep: starts bottom-left (135 deg in screen coords: +X right, +Y down)
    // clockwise 270 deg to bottom-right (405 deg = 45 deg).
    let start_deg = 135.0_f32;
    let sweep_deg = 270.0_f32;

    let faint_tick = blend_rgb(ink.ground, ink.ink, if ink.is_light { 0.24 } else { 0.22 });
    let major_tick = blend_rgb(ink.ground, ink.ink, if ink.is_light { 0.58 } else { 0.55 });
    let track_col = blend_rgb(ink.ground, ink.ink, if ink.is_light { 0.16 } else { 0.15 });

    // Subtle 270-degree outer track arc at radius 204, lightly tinted toward the scene chord's mid tone.
    let tinted_track = blend_rgb(track_col, ink.arc_mid, if ink.is_light { 0.14 } else { 0.18 });
    draw_arc_aa(&mut buf, cx, cy, 204.0, 1.5, start_deg, start_deg + sweep_deg, tinted_track);

    // Active headroom arc painted as a smooth 3-stop Scene Chord gradient (accent -> mid -> warm horizon tip).
    let load = sense.headroom_load.clamp(0.0, 1.0);
    let needle_deg = start_deg + sweep_deg * load;
    if load > 0.005 {
        if sense.fault {
            draw_arc_aa(&mut buf, cx, cy, 204.0, 2.8, start_deg, needle_deg, ink.urgent);
        } else {
            draw_chord_arc_aa(
                &mut buf,
                cx,
                cy,
                204.0,
                3.0,
                start_deg,
                needle_deg,
                ink.accent,
                ink.arc_mid,
                ink.arc_tip,
            );
        }
    }

    // 37 radial ticks (every 7.5 deg across 270 deg); major every 9 ticks (0%, 25%, 50%, 75%, 100% wall).
    for i in 0..=36 {
        let deg = start_deg + (i as f32) * (sweep_deg / 36.0);
        let rad = deg * PI / 180.0;
        let (ux, uy) = (rad.cos(), rad.sin());
        let is_wall = i == 36;
        let is_major = i % 9 == 0;

        let r_outer = 196.0;
        let (r_inner, thickness, col) = if is_wall {
            (172.0, 3.2, ink.urgent)
        } else if is_major {
            (176.0, 2.0, major_tick)
        } else {
            (184.0, 1.2, faint_tick)
        };

        draw_segment_aa(
            &mut buf,
            cx + ux * r_inner,
            cy + uy * r_inner,
            cx + ux * r_outer,
            cy + uy * r_outer,
            thickness,
            col,
        );
    }

    // Hubless gradient needle: transitions smoothly from mid chord out to the warm horizon tip.
    let nrad = needle_deg * PI / 180.0;
    let (nx, ny) = (nrad.cos(), nrad.sin());
    let base_col = if sense.fault {
        ink.urgent
    } else {
        blend_rgb(ink.ink, ink.arc_mid, 0.65)
    };
    let tip_col = if sense.fault { ink.urgent } else { ink.arc_tip };
    draw_gradient_needle_aa(
        &mut buf,
        cx + nx * 36.0,
        cy + ny * 36.0,
        cx + nx * 186.0,
        cy + ny * 186.0,
        3.5,
        base_col,
        tip_col,
    );

    // Subtle open center ring mark (no heavy solid hub).
    draw_arc_aa(&mut buf, cx, cy, 8.0, 1.5, 0.0, 360.0, major_tick);

    // Optional large >=54px cap-height tabular temperature numeral in the bottom opening (90 deg = straight down)
    // woken under sustained load or explicit preview.
    if show_numeral {
        let deg_int = sense.hottest_c.round().clamp(0.0, 199.0) as u32;
        let text = format!("{deg_int}°");
        draw_tabular_numeral(&mut buf, 240.0, 344.0, 56.0, &text, ink.ink);
    }

    buf
}

fn blend_rgb(a: Rgb8, b: Rgb8, t: f32) -> Rgb8 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { ((x as f32) * (1.0 - t) + (y as f32) * t).round() as u8 };
    Rgb8::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b))
}

fn put_pixel_alpha(buf: &mut [u8], x: i32, y: i32, col: Rgb8, alpha: f32) {
    if x < 0 || y < 0 || x >= DIAL_SIZE as i32 || y >= DIAL_SIZE as i32 || alpha <= 0.0 {
        return;
    }
    let a = alpha.clamp(0.0, 1.0);
    let idx = (y as usize * DIAL_SIZE + x as usize) * 3;
    buf[idx] = ((buf[idx] as f32) * (1.0 - a) + (col.r as f32) * a).round() as u8;
    buf[idx + 1] = ((buf[idx + 1] as f32) * (1.0 - a) + (col.g as f32) * a).round() as u8;
    buf[idx + 2] = ((buf[idx + 2] as f32) * (1.0 - a) + (col.b as f32) * a).round() as u8;
}

fn draw_segment_aa(
    buf: &mut [u8],
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    width: f32,
    col: Rgb8,
) {
    draw_gradient_needle_aa(buf, x0, y0, x1, y1, width, col, col);
}

#[allow(clippy::too_many_arguments)]
fn draw_gradient_needle_aa(
    buf: &mut [u8],
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    width: f32,
    col_start: Rgb8,
    col_end: Rgb8,
) {
    let half = width * 0.5;
    let pad = half + 1.5;
    let min_x = (x0.min(x1) - pad).floor() as i32;
    let max_x = (x0.max(x1) + pad).ceil() as i32;
    let min_y = (y0.min(y1) - pad).floor() as i32;
    let max_y = (y0.max(y1) + pad).ceil() as i32;

    let dx = x1 - x0;
    let dy = y1 - y0;
    let len_sq = (dx * dx + dy * dy).max(1e-6);

    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let fx = px as f32 + 0.5;
            let fy = py as f32 + 0.5;
            let t = (((fx - x0) * dx + (fy - y0) * dy) / len_sq).clamp(0.0, 1.0);
            let proj_x = x0 + t * dx;
            let proj_y = y0 + t * dy;
            let dist = ((fx - proj_x).powi(2) + (fy - proj_y).powi(2)).sqrt();
            let coverage = (half + 0.6 - dist).clamp(0.0, 1.0);
            if coverage > 0.0 {
                let c = blend_rgb(col_start, col_end, t);
                put_pixel_alpha(buf, px, py, c, coverage);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_chord_arc_aa(
    buf: &mut [u8],
    cx: f32,
    cy: f32,
    radius: f32,
    width: f32,
    deg_start: f32,
    deg_end: f32,
    c0: Rgb8,
    c1: Rgb8,
    c2: Rgb8,
) {
    let half = width * 0.5;
    let pad = radius + half + 2.0;
    let min_x = (cx - pad).floor() as i32;
    let max_x = (cx + pad).ceil() as i32;
    let min_y = (cy - pad).floor() as i32;
    let max_y = (cy + pad).ceil() as i32;
    let span = (deg_end - deg_start).max(1.0);

    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let dx = (px as f32 + 0.5) - cx;
            let dy = (py as f32 + 0.5) - cy;
            let r = (dx * dx + dy * dy).sqrt();
            let radial_dist = (r - radius).abs();
            if radial_dist > half + 1.0 {
                continue;
            }
            let mut deg = dy.atan2(dx) * 180.0 / PI;
            if deg < 0.0 {
                deg += 360.0;
            }
            if deg < deg_start - 2.0 {
                deg += 360.0;
            }
            if deg < deg_start || deg > deg_end {
                continue;
            }
            let t = ((deg - deg_start) / span).clamp(0.0, 1.0);
            let col = if t < 0.5 {
                blend_rgb(c0, c1, t * 2.0)
            } else {
                blend_rgb(c1, c2, (t - 0.5) * 2.0)
            };
            let coverage = (half + 0.6 - radial_dist).clamp(0.0, 1.0);
            if coverage > 0.0 {
                put_pixel_alpha(buf, px, py, col, coverage);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_arc_aa(
    buf: &mut [u8],
    cx: f32,
    cy: f32,
    radius: f32,
    width: f32,
    deg_start: f32,
    deg_end: f32,
    col: Rgb8,
) {
    let half = width * 0.5;
    let pad = radius + half + 2.0;
    let min_x = (cx - pad).floor() as i32;
    let max_x = (cx + pad).ceil() as i32;
    let min_y = (cy - pad).floor() as i32;
    let max_y = (cy + pad).ceil() as i32;
    let full_circle = (deg_end - deg_start) >= 359.9;

    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let dx = (px as f32 + 0.5) - cx;
            let dy = (py as f32 + 0.5) - cy;
            let r = (dx * dx + dy * dy).sqrt();
            let radial_dist = (r - radius).abs();
            if radial_dist > half + 1.0 {
                continue;
            }
            if !full_circle {
                let mut deg = dy.atan2(dx) * 180.0 / PI;
                if deg < 0.0 {
                    deg += 360.0;
                }
                // Unwrap relative to deg_start (e.g. 135..405).
                if deg < deg_start - 2.0 {
                    deg += 360.0;
                }
                if deg < deg_start || deg > deg_end {
                    continue;
                }
            }
            let coverage = (half + 0.6 - radial_dist).clamp(0.0, 1.0);
            if coverage > 0.0 {
                put_pixel_alpha(buf, px, py, col, coverage);
            }
        }
    }
}

/// Smooth geometric numerals constructed from anti-aliased circular bowls and clean stems
/// (>=50px cap height) so zero external font files are needed in the pure-Rust plate renderer.
fn draw_tabular_numeral(
    buf: &mut [u8],
    center_x: f32,
    center_y: f32,
    cap_h: f32,
    text: &str,
    col: Rgb8,
) {
    let stroke = (cap_h * 0.082).max(3.0);
    let digit_w = cap_h * 0.56;
    let gap = cap_h * 0.17;
    let deg_w = cap_h * 0.24;

    let mut total_w = 0.0_f32;
    for (idx, ch) in text.chars().enumerate() {
        if idx > 0 {
            total_w += gap;
        }
        total_w += if ch == '°' { deg_w } else { digit_w };
    }

    let mut x = center_x - total_w * 0.5;
    let top = center_y - cap_h * 0.5;
    let bot = center_y + cap_h * 0.5;
    let r = digit_w * 0.5;

    for ch in text.chars() {
        if ch == '°' {
            let dr = cap_h * 0.105;
            draw_arc_aa(buf, x + dr, top + dr + stroke * 0.2, dr, stroke * 0.82, 0.0, 360.0, col);
            x += deg_w + gap;
            continue;
        }
        let cx = x + r;
        let left = x;
        let right = x + digit_w;
        let top_c = top + r;
        let bot_c = bot - r;

        match ch {
            '0' => {
                draw_arc_aa(buf, cx, top_c, r, stroke, 180.0, 360.0, col);
                draw_arc_aa(buf, cx, bot_c, r, stroke, 0.0, 180.0, col);
                draw_segment_aa(buf, left, top_c, left, bot_c, stroke, col);
                draw_segment_aa(buf, right, top_c, right, bot_c, stroke, col);
            }
            '1' => {
                let stem_x = left + digit_w * 0.56;
                draw_segment_aa(buf, stem_x, top, stem_x, bot, stroke, col);
                draw_segment_aa(buf, stem_x - digit_w * 0.24, top + cap_h * 0.16, stem_x, top, stroke, col);
            }
            '2' => {
                draw_arc_aa(buf, cx, top_c, r, stroke, 195.0, 395.0, col);
                let diag_x = cx + r * (35.0_f32.to_radians()).cos();
                let diag_y = top_c + r * (35.0_f32.to_radians()).sin();
                draw_segment_aa(buf, diag_x, diag_y, left, bot, stroke, col);
                draw_segment_aa(buf, left, bot, right, bot, stroke, col);
            }
            '3' => {
                let ur = r * 0.88;
                let lr = r * 0.96;
                let mid_y = top + cap_h * 0.47;
                draw_arc_aa(buf, cx, top + ur, ur, stroke, 195.0, 450.0, col);
                draw_arc_aa(buf, cx, bot - lr, lr, stroke, 270.0, 525.0, col);
                draw_segment_aa(buf, cx - ur * 0.35, mid_y, cx, mid_y, stroke, col);
            }
            '4' => {
                let cross_y = top + cap_h * 0.64;
                let stem_x = left + digit_w * 0.74;
                draw_segment_aa(buf, stem_x, top, left, cross_y, stroke, col);
                draw_segment_aa(buf, left, cross_y, right, cross_y, stroke, col);
                draw_segment_aa(buf, stem_x, top, stem_x, bot, stroke, col);
            }
            '5' => {
                let lr = r * 0.96;
                let bowl_cy = bot - lr;
                let waist_y = bowl_cy - lr;
                draw_segment_aa(buf, left + digit_w * 0.08, top, right - digit_w * 0.06, top, stroke, col);
                draw_segment_aa(buf, left + digit_w * 0.08, top, left + digit_w * 0.04, waist_y + lr * 0.25, stroke, col);
                draw_arc_aa(buf, cx, bowl_cy, lr, stroke, 235.0, 520.0, col);
            }
            '6' => {
                draw_arc_aa(buf, cx, bot_c, r, stroke, 0.0, 360.0, col);
                draw_arc_aa(buf, cx, top_c, r, stroke, 180.0, 345.0, col);
                draw_segment_aa(buf, left, top_c, left, bot_c, stroke, col);
            }
            '7' => {
                draw_segment_aa(buf, left, top, right, top, stroke, col);
                draw_segment_aa(buf, right, top, left + digit_w * 0.30, bot, stroke, col);
            }
            '8' => {
                let ur = r * 0.88;
                let lr = r * 0.98;
                draw_arc_aa(buf, cx, top + ur, ur, stroke, 0.0, 360.0, col);
                draw_arc_aa(buf, cx, bot - lr, lr, stroke, 0.0, 360.0, col);
            }
            '9' => {
                draw_arc_aa(buf, cx, top_c, r, stroke, 0.0, 360.0, col);
                draw_arc_aa(buf, cx, bot_c, r, stroke, 0.0, 165.0, col);
                draw_segment_aa(buf, right, top_c, right, bot_c, stroke, col);
            }
            _ => {}
        }
        x += digit_w + gap;
    }
}
