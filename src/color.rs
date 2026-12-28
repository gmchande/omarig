use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb8 {
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0 };

    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn from_hex(s: &str) -> Option<Self> {
        let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
        if hex.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some(Self { r, g, b })
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// Decode gamma-encoded sRGB [0..255] into linear PWM LED duty [0..255],
    /// scaled by `level` in `0.0..=1.0`, preserving deep hue saturation on exposed SMD fan LEDs.
    pub fn to_linear_pwm(self, level: f32) -> Self {
        let lvl = level.clamp(0.0, 1.0);
        let lr = srgb_u8_to_linear(self.r) * lvl;
        let lg = srgb_u8_to_linear(self.g) * lvl;
        let lb = srgb_u8_to_linear(self.b) * lvl;
        quantize_linear_rgb(lr, lg, lb)
    }

    /// Gentler gamma (`1.55`) for thick milky-acrylic diffused bars / onboard GPU MCUs (like EVGA FTW3).
    pub fn to_diffused_bar_pwm(self, level: f32) -> Self {
        let lvl = level.clamp(0.0, 1.0);
        let map = |c: u8| -> f32 { ((c as f32) / 255.0).powf(1.55) * lvl };
        quantize_linear_rgb(map(self.r), map(self.g), map(self.b))
    }

    pub fn to_hsv(self) -> (f32, f32, f32) {
        let r = self.r as f32 / 255.0;
        let g = self.g as f32 / 255.0;
        let b = self.b as f32 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        let s = if max <= 1e-5 { 0.0 } else { d / max };
        let mut h = if d <= 1e-5 {
            0.0
        } else if (max - r).abs() < 1e-5 {
            60.0 * (((g - b) / d) % 6.0)
        } else if (max - g).abs() < 1e-5 {
            60.0 * (((b - r) / d) + 2.0)
        } else {
            60.0 * (((r - g) / d) + 4.0)
        };
        if h < 0.0 {
            h += 360.0;
        }
        (h, s, max)
    }

    pub fn from_hsv(h: f32, s: f32, v: f32) -> Self {
        let h = h.rem_euclid(360.0);
        let s = s.clamp(0.0, 1.0);
        let v = v.clamp(0.0, 1.0);
        let c = v * s;
        let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let m = v - c;
        let (r1, g1, b1) = if h < 60.0 {
            (c, x, 0.0)
        } else if h < 120.0 {
            (x, c, 0.0)
        } else if h < 180.0 {
            (0.0, c, x)
        } else if h < 240.0 {
            (0.0, x, c)
        } else if h < 300.0 {
            (x, 0.0, c)
        } else {
            (c, 0.0, x)
        };
        Self::new(
            ((r1 + m) * 255.0).round() as u8,
            ((g1 + m) * 255.0).round() as u8,
            ((b1 + m) * 255.0).round() as u8,
        )
    }

    /// Boost chroma/value so pastel or dark sRGB screen colors turn into vivid, luminous LED emitters
    /// without losing their hue identity.
    pub fn vivid_for_led(self, min_sat: f32, target_val: f32) -> Self {
        let (h, s, v) = self.to_hsv();
        if s < 0.08 {
            return self;
        }
        Self::from_hsv(h, s.max(min_sat).min(1.0), v.max(target_val).min(1.0))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemePalette {
    pub mode: ThemeMode,
    pub accent: Rgb8,
    pub background: Rgb8,
    pub lighter_background: Rgb8,
    pub foreground: Rgb8,
    pub urgent: Rgb8,
    pub magenta: Rgb8,
    pub cyan: Rgb8,
    pub warm: Rgb8,
    pub rose: Rgb8,
    #[serde(default)]
    pub candidates: Vec<Rgb8>,
}

impl Default for ThemePalette {
    fn default() -> Self {
        let accent = Rgb8::new(0x7a, 0xa2, 0xf7);
        let urgent = Rgb8::new(0xf7, 0x76, 0x8e);
        let magenta = Rgb8::new(0xbb, 0x9a, 0xf7);
        let cyan = Rgb8::new(0x0d, 0xb9, 0xd7);
        let warm = Rgb8::new(0xff, 0x9e, 0x64);
        let rose = Rgb8::new(0xff, 0x7a, 0x93);
        Self {
            mode: ThemeMode::Dark,
            accent,
            background: Rgb8::new(0x1a, 0x1b, 0x26),
            lighter_background: Rgb8::new(0x24, 0x28, 0x3b),
            foreground: Rgb8::new(0xc0, 0xca, 0xf5),
            urgent,
            magenta,
            cyan,
            warm,
            rose,
            candidates: vec![magenta, rose, warm, accent, cyan, urgent],
        }
    }
}

/// Rich multi-hue 4-stop spatial scene chord extracted from the active Omarchy wallpaper + `colors.toml`,
/// both in sRGB (for UI/LCD preview) and linear PWM bytes (for MSI 4-color custom-palette waves, EVGA, and ROG Aura).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneChord {
    /// 4 sRGB theme/wallpaper stops [sky_primary, sky_secondary, mid_glow, horizon_warm]
    pub srgb_stops: [Rgb8; 4],
    /// 4-color linear PWM chord for Canopy (`JARGB_V2_1` & `JAF_1`)
    pub canopy: [Rgb8; 4],
    /// 4-color linear PWM chord for Angled Wash (`JARGB_V2_2`)
    pub wash: [Rgb8; 4],
    /// 4-color linear PWM chord for Floor 140mm intakes (`JARGB_V2_3`)
    pub floor: [Rgb8; 4],
    /// 2-color diffused PWM pair for EVGA 3080 Ti Horizon Bar (primary + secondary cross-breathe or static)
    pub horizon_pair: [Rgb8; 2],
    /// 4-color linear PWM chord for ROG Monitor Stand / Rear Aura (`0b05:1d38`)
    pub monitor_aura: [Rgb8; 4],
}

impl SceneChord {
    pub const OFF: Self = Self {
        srgb_stops: [Rgb8::BLACK; 4],
        canopy: [Rgb8::BLACK; 4],
        wash: [Rgb8::BLACK; 4],
        floor: [Rgb8::BLACK; 4],
        horizon_pair: [Rgb8::BLACK; 2],
        monitor_aura: [Rgb8::BLACK; 4],
    };
}

impl ThemePalette {
    pub fn default_omarchy_path() -> PathBuf {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join(".local/state/omarchy/current/theme/colors.toml")
    }

    pub fn default_background_path() -> PathBuf {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join(".local/state/omarchy/current/background")
    }

    pub fn load_current() -> Self {
        Self::load_from_path(&Self::default_omarchy_path()).unwrap_or_default()
    }

    pub fn load_from_path(path: &Path) -> Option<Self> {
        let raw = fs::read_to_string(path).ok()?;
        Self::parse_toml(&raw)
    }

    pub fn parse_toml(raw: &str) -> Option<Self> {
        let map: BTreeMap<String, toml::Value> = toml::from_str(raw).ok()?;
        let get_opt = |key: &str| -> Option<Rgb8> {
            map.get(key)
                .and_then(|v| v.as_str())
                .and_then(Rgb8::from_hex)
        };
        let def = Self::default();
        let accent = get_opt("accent").unwrap_or(def.accent);
        let background = get_opt("background").unwrap_or(def.background);
        let mode = match map.get("mode").and_then(|v| v.as_str()) {
            Some("light") => ThemeMode::Light,
            Some("dark") => ThemeMode::Dark,
            _ => {
                let lum = 0.2126 * srgb_u8_to_linear(background.r)
                    + 0.7152 * srgb_u8_to_linear(background.g)
                    + 0.0722 * srgb_u8_to_linear(background.b);
                if lum > 0.45 {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                }
            }
        };

        let magenta = get_opt("bright_magenta")
            .or_else(|| get_opt("magenta"))
            .unwrap_or(accent);
        let cyan = get_opt("bright_cyan")
            .or_else(|| get_opt("cyan"))
            .unwrap_or(accent);
        let warm = get_opt("bright_yellow")
            .or_else(|| get_opt("orange"))
            .or_else(|| get_opt("yellow"))
            .unwrap_or(accent);
        let rose = get_opt("bright_red")
            .or_else(|| get_opt("red"))
            .unwrap_or(magenta);

        let candidate_keys = [
            "bright_magenta",
            "magenta",
            "bright_red",
            "red",
            "orange",
            "bright_yellow",
            "yellow",
            "accent",
            "bright_cyan",
            "cyan",
            "bright_blue",
            "blue",
            "bright_green",
            "green",
        ];
        let mut candidates = Vec::new();
        for key in candidate_keys {
            if let Some(c) = get_opt(key)
                && !candidates.contains(&c)
            {
                candidates.push(c);
            }
        }
        if candidates.is_empty() {
            candidates.push(accent);
        }

        Some(Self {
            mode,
            accent,
            background,
            lighter_background: get_opt("lighter_background").unwrap_or(background),
            foreground: get_opt("foreground").unwrap_or(def.foreground),
            urgent: get_opt("red").unwrap_or(def.urgent),
            magenta,
            cyan,
            warm,
            rose,
            candidates,
        })
    }

    /// Extract a rich 4-color spatial Scene Chord by sampling Top/Mid/Bottom chroma clusters of the
    /// active Omarchy wallpaper (`~/.local/state/omarchy/current/background`) harmonized with `colors.toml`.
    pub fn scene_chord(&self, gain: f32) -> SceneChord {
        self.scene_chord_with_bg(&Self::default_background_path(), gain)
    }

    pub fn scene_chord_with_bg(&self, bg_path: &Path, gain: f32) -> SceneChord {
        let g = gain.clamp(0.02, 2.0);
        let theme_quartet = self.distinct_theme_quartet();

        let stops: [Rgb8; 4] = if let Some(wp_stops) = sample_wallpaper_spatial_stops(bg_path) {
            // Fuse vivid spatial stops from the active wallpaper (top sky, mid clouds, horizon focal glow,
            // deep shadow/accent) with the theme's own palette so the glass tower visually extends the screen!
            [
                wp_stops[0].vivid_for_led(0.82, 0.96),
                wp_stops[1].vivid_for_led(0.82, 0.96),
                wp_stops[2].vivid_for_led(0.85, 0.98),
                distinct_complement(wp_stops, theme_quartet).vivid_for_led(0.80, 0.96),
            ]
        } else {
            theme_quartet.map(|c| c.vivid_for_led(0.80, 0.96))
        };

        let [c_top, c_mid, c_warm, c_deep] = stops;

        match self.mode {
            ThemeMode::Dark => {
                let l_canopy = (0.58 * g).clamp(0.0, 1.0);
                let l_wash = (0.64 * g).clamp(0.0, 1.0);
                let l_floor = (0.72 * g).clamp(0.0, 1.0);
                let l_horizon = (1.00 * g).clamp(0.0, 1.0);
                let l_aura = (0.55 * g).clamp(0.0, 1.0);

                SceneChord {
                    srgb_stops: stops,
                    // Canopy (top 3x120mm rad + angled/aux): upper sky -> mid glow -> deep accent -> warm horizon
                    canopy: [
                        c_top.to_linear_pwm(l_canopy),
                        c_mid.to_linear_pwm(l_canopy),
                        c_deep.to_linear_pwm(l_canopy),
                        c_warm.to_linear_pwm(l_canopy * 0.85),
                    ],
                    // Wash (rear / mid chamber): rotated phase so zones never march in monotonous lockstep
                    wash: [
                        c_mid.to_linear_pwm(l_wash),
                        c_warm.to_linear_pwm(l_wash),
                        c_top.to_linear_pwm(l_wash),
                        c_deep.to_linear_pwm(l_wash),
                    ],
                    // Floor (bottom 2x140mm intakes): anchored by the warm plume/lower wallpaper glow
                    floor: [
                        c_warm.to_linear_pwm(l_floor),
                        c_mid.to_linear_pwm(l_floor),
                        c_deep.to_linear_pwm(l_floor),
                        c_top.to_linear_pwm(l_floor),
                    ],
                    // EVGA 3080 Ti Horizon Bar: primary focal horizon glow gently cross-breathing with mid sky
                    horizon_pair: [
                        c_warm.to_diffused_bar_pwm(l_horizon),
                        c_mid.to_diffused_bar_pwm(l_horizon),
                    ],
                    // ROG Monitor Stand & Rear Aura: matches the wallpaper's lower/mid glow on the desk!
                    monitor_aura: [
                        c_mid.to_linear_pwm(l_aura),
                        c_warm.to_linear_pwm(l_aura),
                        c_deep.to_linear_pwm(l_aura),
                        c_top.to_linear_pwm(l_aura),
                    ],
                }
            }
            ThemeMode::Light => {
                let paper = warm_trimmed_white(self.background.to_linear_pwm((0.88 * g).clamp(0.0, 1.0)));
                let l_tint = (0.75 * g).clamp(0.0, 1.0);
                let l_horizon = (0.95 * g).clamp(0.0, 1.0);
                SceneChord {
                    srgb_stops: stops,
                    // Airy paper-white lightbox interleaved with vibrant theme accents
                    canopy: [
                        paper,
                        c_top.to_linear_pwm(l_tint),
                        paper,
                        c_mid.to_linear_pwm(l_tint),
                    ],
                    wash: [
                        c_mid.to_linear_pwm(l_tint),
                        paper,
                        c_warm.to_linear_pwm(l_tint),
                        paper,
                    ],
                    floor: [
                        paper,
                        c_warm.to_linear_pwm(l_tint),
                        c_deep.to_linear_pwm(l_tint),
                        paper,
                    ],
                    horizon_pair: [
                        self.accent.to_diffused_bar_pwm(l_horizon),
                        c_warm.to_diffused_bar_pwm(l_horizon),
                    ],
                    monitor_aura: [
                        paper,
                        c_top.to_linear_pwm(l_tint * 0.7),
                        paper,
                        c_warm.to_linear_pwm(l_tint * 0.7),
                    ],
                }
            }
        }
    }

    /// Pick 4 colors strictly from the theme's own `colors.toml` palette, preferring wide hue
    /// separation first and then distinct shades within duotone/ember themes (like Retro 82 or
    /// Matte Black) without ever inventing hues outside the theme.
    fn distinct_theme_quartet(&self) -> [Rgb8; 4] {
        let pool: Vec<Rgb8> = if self.candidates.is_empty() {
            vec![self.magenta, self.rose, self.warm, self.accent, self.cyan]
        } else {
            self.candidates.clone()
        };

        let chromatic: Vec<Rgb8> = pool
            .iter()
            .copied()
            .filter(|c| c.to_hsv().1 >= 0.12)
            .collect();

        if chromatic.is_empty() {
            // Pure grayscale monochrome theme: keep all 4 stops on the theme's own accent/foreground.
            return [self.accent; 4];
        }

        let mut picked: Vec<Rgb8> = Vec::with_capacity(4);
        // Pass 1: chromatically distinct hues (>= 22 deg apart).
        for &c in &chromatic {
            if picked.iter().all(|&p| hue_distance(p, c) >= 22.0) {
                picked.push(c);
                if picked.len() == 4 {
                    return [picked[0], picked[1], picked[2], picked[3]];
                }
            }
        }

        // Pass 2: duotone / warm-ember themes (e.g. Retro 82 teal+orange, Matte Black crimson+amber+gold):
        // pull additional distinct shades from the theme's own palette without leaving its hue family.
        for &c in &chromatic {
            if picked.len() == 4 {
                break;
            }
            if !picked.contains(&c) && picked.iter().all(|&p| rgb_distance(p, c) >= 20.0) {
                picked.push(c);
            }
        }

        let existing_len = picked.len().max(1);
        while picked.len() < 4 {
            let c = picked[picked.len() % existing_len];
            picked.push(c);
        }
        [picked[0], picked[1], picked[2], picked[3]]
    }

    pub fn dial_ink(&self, chord: &SceneChord) -> DialInk {
        DialInk {
            ground: self.background,
            surface: self.lighter_background,
            ink: self.foreground,
            accent: self.accent,
            stops: chord.srgb_stops,
            arc_mid: chord.srgb_stops[1],
            arc_tip: chord.srgb_stops[2],
            urgent: self.urgent,
            is_light: self.mode == ThemeMode::Light,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialInk {
    pub ground: Rgb8,
    pub surface: Rgb8,
    pub ink: Rgb8,
    pub accent: Rgb8,
    pub stops: [Rgb8; 4],
    pub arc_mid: Rgb8,
    pub arc_tip: Rgb8,
    pub urgent: Rgb8,
    pub is_light: bool,
}

impl DialInk {
    /// Rest light themes on a dark ground while idle so a dimmed screen never glows as a gray disc.
    pub fn for_idle(mut self) -> Self {
        if self.is_light {
            self.ground = Rgb8::new(0x10, 0x12, 0x18);
            self.surface = Rgb8::new(0x1a, 0x1d, 0x26);
            self.ink = Rgb8::new(0xd8, 0xde, 0xe9);
            self.is_light = false;
        }
        self
    }
}

fn rgb_distance(a: Rgb8, b: Rgb8) -> f32 {
    let dr = (a.r as f32) - (b.r as f32);
    let dg = (a.g as f32) - (b.g as f32);
    let db = (a.b as f32) - (b.b as f32);
    (dr * dr + dg * dg + db * db).sqrt()
}

fn hue_distance(a: Rgb8, b: Rgb8) -> f32 {
    let (ha, sa, _) = a.to_hsv();
    let (hb, sb, _) = b.to_hsv();
    if sa < 0.1 || sb < 0.1 {
        return 180.0;
    }
    let d = (ha - hb).abs();
    d.min(360.0 - d)
}

fn distinct_complement(wp: [Rgb8; 3], theme: [Rgb8; 4]) -> Rgb8 {
    // Choose whichever theme color adds the richest contrasting hue not already duplicated by the 3 wallpaper bands
    // (e.g. Tokyo Night's signature cyber blue/indigo `#7aa2f7` alongside `0-liftoff`'s violet, magenta, and orange!).
    let mut best = theme[3];
    let mut best_min_dist = -1.0_f32;
    for candidate in theme {
        let min_d = wp
            .iter()
            .map(|&w| hue_distance(w, candidate))
            .fold(360.0_f32, f32::min);
        if min_d > best_min_dist {
            best_min_dist = min_d;
            best = candidate;
        }
    }
    best
}

/// Decode the active wallpaper into a `36x24` binary PPM (`P6`) via ImageMagick (`magick`) in ~8 ms
/// and extract 3 high-chroma spatial representatives:
/// `[0]` = upper sky/canopy, `[1]` = mid clouds/wash (distinct hue), `[2]` = hottest horizon/focal glow.
pub fn sample_wallpaper_spatial_stops(path: &Path) -> Option<[Rgb8; 3]> {
    if !path.exists() {
        return None;
    }
    let output = Command::new("magick")
        .arg(path)
        .args(["-resize", "36x24!", "-depth", "8", "ppm:-"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let pixels = parse_ppm_p6(&output.stdout, 36 * 24)?;
    extract_spatial_stops_from_grid(&pixels, 36, 24)
}

fn parse_ppm_p6(data: &[u8], expected_pixels: usize) -> Option<Vec<Rgb8>> {
    let raw_bytes = expected_pixels * 3;
    if data.len() < raw_bytes + 10 || &data[0..2] != b"P6" {
        return None;
    }
    let rgb_slice = &data[data.len() - raw_bytes..];
    let mut out = Vec::with_capacity(expected_pixels);
    for &[r, g, b] in rgb_slice.as_chunks::<3>().0 {
        out.push(Rgb8::new(r, g, b));
    }
    Some(out)
}

fn extract_spatial_stops_from_grid(pixels: &[Rgb8], w: usize, h: usize) -> Option<[Rgb8; 3]> {
    if pixels.len() != w * h {
        return None;
    }

    // 12 hue buckets (30 deg each) across top half, bottom/mid, and full frame.
    let dominant_in_rows = |y_range: std::ops::Range<usize>, avoid: &[Rgb8]| -> Option<Rgb8> {
        let mut bucket_weight = [0.0_f32; 12];
        let mut bucket_r = [0.0_f32; 12];
        let mut bucket_g = [0.0_f32; 12];
        let mut bucket_b = [0.0_f32; 12];

        for y in y_range {
            for x in 0..w {
                let px = pixels[y * w + x];
                let (hue, sat, val) = px.to_hsv();
                if sat < 0.25 || val < 0.18 {
                    continue;
                }
                // Heavily reward vivid, luminous chromatic pixels over dull background shadows.
                let mut weight = sat.powf(1.8) * val.powf(1.3);
                for &prev in avoid {
                    let dist = hue_distance(px, prev);
                    if dist < 28.0 {
                        weight *= 0.18;
                    }
                }
                let bin = ((hue / 30.0).floor() as usize).min(11);
                bucket_weight[bin] += weight;
                bucket_r[bin] += (px.r as f32) * weight;
                bucket_g[bin] += (px.g as f32) * weight;
                bucket_b[bin] += (px.b as f32) * weight;
            }
        }

        let (best_bin, &best_w) = bucket_weight
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())?;
        if best_w < 0.4 {
            return None;
        }
        Some(Rgb8::new(
            (bucket_r[best_bin] / best_w).round() as u8,
            (bucket_g[best_bin] / best_w).round() as u8,
            (bucket_b[best_bin] / best_w).round() as u8,
        ))
    };

    let top = dominant_in_rows(0..(h / 2), &[])?;
    let mid = dominant_in_rows((h / 4)..((3 * h) / 4), &[top]).unwrap_or(top);
    let low = dominant_in_rows((h / 3)..h, &[top, mid]).unwrap_or(mid);

    Some([top, mid, low])
}

/// Trim excess green/blue channel gain on ~8500K-9000K SMD 5050 RGB LEDs so white reads as ~6000K paper white.
fn warm_trimmed_white(rgb: Rgb8) -> Rgb8 {
    Rgb8::new(
        rgb.r,
        ((rgb.g as f32) * 0.84).round() as u8,
        ((rgb.b as f32) * 0.62).round() as u8,
    )
}

/// IEC 61966-2-1 sRGB byte [0..255] to linear light [0.0..1.0].
pub fn srgb_u8_to_linear(c: u8) -> f32 {
    let s = (c as f32) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn quantize_linear_rgb(lr: f32, lg: f32, lb: f32) -> Rgb8 {
    let fr = (lr.clamp(0.0, 1.0) * 255.0).clamp(0.0, 255.0);
    let fg = (lg.clamp(0.0, 1.0) * 255.0).clamp(0.0, 255.0);
    let fb = (lb.clamp(0.0, 1.0) * 255.0).clamp(0.0, 255.0);

    if fr + fg + fb < 0.5 {
        return Rgb8::BLACK;
    }
    if fr.max(fg).max(fb) >= 24.0 {
        return Rgb8::new(fr.round() as u8, fg.round() as u8, fb.round() as u8);
    }

    let r0 = fr.floor() as u8;
    let g0 = fg.floor() as u8;
    let b0 = fb.floor() as u8;
    let r1 = (fr.ceil() as u8).max(r0);
    let g1 = (fg.ceil() as u8).max(g0);
    let b1 = (fb.ceil() as u8).max(b0);

    let target_norm = (fr * fr + fg * fg + fb * fb).sqrt();
    let mut best = Rgb8::new(fr.round() as u8, fg.round() as u8, fb.round() as u8);
    let mut best_loss = f32::MAX;

    for &cr in &[r0, r1] {
        for &cg in &[g0, g1] {
            for &cb in &[b0, b1] {
                if cr == 0 && cg == 0 && cb == 0 {
                    continue;
                }
                let (x, y, z) = (cr as f32, cg as f32, cb as f32);
                let cn = (x * x + y * y + z * z).sqrt();
                let cos = ((fr * x + fg * y + fb * z) / (target_norm * cn)).clamp(-1.0, 1.0);
                let angle_err = 1.0 - cos;
                let mag_err = ((cn - target_norm) / target_norm.max(1.0)).powi(2);
                let loss = angle_err * 8.0 + mag_err;
                if loss < best_loss {
                    best_loss = loss;
                    best = Rgb8::new(cr, cg, cb);
                }
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokyo_night_accent_gamma_decode_matches_physics() {
        let accent = Rgb8::from_hex("#7aa2f7").unwrap();
        let lin = accent.to_linear_pwm(1.0);
        assert!((lin.r as i16 - 50).abs() <= 1, "got {:?}", lin);
        assert!((lin.g as i16 - 92).abs() <= 1, "got {:?}", lin);
        assert!((lin.b as i16 - 237).abs() <= 1, "got {:?}", lin);
    }

    #[test]
    fn tokyo_night_toml_produces_distinct_multi_hue_quartet() {
        let sample = r##"
            mode = "dark"
            accent = "#7aa2f7"
            background = "#1a1b26"
            foreground = "#a9b1d6"
            red = "#f7768e"
            bright_red = "#ff7a93"
            bright_yellow = "#ff9e64"
            bright_cyan = "#0db9d7"
            bright_magenta = "#bb9af7"
        "##;
        let pal = ThemePalette::parse_toml(sample).unwrap();
        let chord = pal.scene_chord_with_bg(Path::new("/nonexistent"), 1.0);
        // Must contain 4 distinct chromatic hues (violet, rose-magenta, sunset-orange, cyber-blue), never 4 clones of blue!
        for i in 0..4 {
            for j in (i + 1)..4 {
                assert!(
                    hue_distance(chord.srgb_stops[i], chord.srgb_stops[j]) >= 18.0,
                    "stops {i} and {j} too close: {:?}",
                    chord.srgb_stops
                );
            }
        }
    }

    #[test]
    fn matte_black_and_retro_82_never_invent_outside_hues() {
        let matte = r##"
            mode = "dark"
            accent = "#e68e0d"
            background = "#121212"
            foreground = "#bebebe"
            red = "#D35F5F"
            yellow = "#b91c1c"
            orange = "#c63d3d"
            green = "#FFC107"
            cyan = "#bebebe"
            blue = "#e68e0d"
            magenta = "#D35F5F"
            bright_red = "#B91C1C"
            bright_green = "#FFC107"
            bright_blue = "#f59e0b"
            bright_magenta = "#B91C1C"
        "##;
        let pal_m = ThemePalette::parse_toml(matte).unwrap();
        let chord_m = pal_m.scene_chord_with_bg(Path::new("/nonexistent"), 1.0);
        for stop in chord_m.srgb_stops {
            let (h, _, _) = stop.to_hsv();
            // Matte Black is strictly red/amber/gold (hue 0..55 or 345..360), never green/blue/purple (65..340)!
            assert!(
                !(65.0..=340.0).contains(&h),
                "Matte Black invented alien hue {h} in {stop:?}"
            );
        }

        let retro = r##"
            mode = "dark"
            accent = "#faa968"
            background = "#05182e"
            foreground = "#f6dcac"
            red = "#f85525"
            yellow = "#e97b3c"
            orange = "#faa968"
            green = "#028391"
            cyan = "#8cbfb8"
            blue = "#3f8f8a"
            magenta = "#3f8f8a"
        "##;
        let pal_r = ThemePalette::parse_toml(retro).unwrap();
        let chord_r = pal_r.scene_chord_with_bg(Path::new("/nonexistent"), 1.0);
        for stop in chord_r.srgb_stops {
            let (h, _, _) = stop.to_hsv();
            // Retro 82 is strictly orange/vermilion (0..45) and teal (165..200), never purple/magenta (240..340)!
            assert!(
                !(240.0..=340.0).contains(&h),
                "Retro 82 invented alien hue {h} in {stop:?}"
            );
        }
    }

    #[test]
    fn night_and_idle_gains_stay_lit_above_black() {
        let pal = ThemePalette::default();
        let night_idle = pal.scene_chord_with_bg(Path::new("/nonexistent"), 0.06);
        assert_ne!(night_idle.canopy[0], Rgb8::BLACK);
        assert_ne!(night_idle.wash[0], Rgb8::BLACK);
        assert_ne!(night_idle.floor[0], Rgb8::BLACK);
        assert_ne!(night_idle.horizon_pair[0], Rgb8::BLACK);
    }
}
