use serde::{Deserialize, Serialize};
use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MotionMode {
    #[default]
    Drift,
    Still,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FaceKind {
    #[default]
    Block,
    Mark,
    Columns,
}

impl FaceKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "block" => Some(Self::Block),
            "mark" => Some(Self::Mark),
            "columns" | "col" | "cols" => Some(Self::Columns),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Mark => "mark",
            Self::Columns => "columns",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Block => Self::Mark,
            Self::Mark => Self::Columns,
            Self::Columns => Self::Block,
        }
    }
}

const fn default_brightness_pct() -> u32 {
    100
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RigState {
    #[serde(default)]
    pub stealth: bool,
    #[serde(default)]
    pub motion: MotionMode,
    #[serde(default = "default_brightness_pct")]
    pub brightness_pct: u32,
    #[serde(default)]
    pub face: FaceKind,
}

impl Default for RigState {
    fn default() -> Self {
        Self {
            stealth: false,
            motion: MotionMode::Drift,
            brightness_pct: 100,
            face: FaceKind::Block,
        }
    }
}

pub fn state_dir() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_STATE_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("omarig");
    }
    let home = env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".local/state/omarig")
}

pub fn state_file_path() -> PathBuf {
    state_dir().join("state.json")
}

impl RigState {
    pub fn load() -> Self {
        let Ok(raw) = fs::read_to_string(state_file_path()) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) -> io::Result<()> {
        let dir = state_dir();
        fs::create_dir_all(&dir)?;
        let tmp = dir.join("state.json.tmp");
        let dst = dir.join("state.json");
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| io::Error::other(format!("serialize state: {e}")))?;
        fs::write(&tmp, json)?;
        fs::rename(&tmp, &dst)?;
        Ok(())
    }

    pub fn gain(&self) -> f32 {
        ((self.brightness_pct as f32) / 100.0).clamp(0.05, 2.0)
    }

    /// Linear light gain for case fans, GPU bar, and monitor aura.
    /// Night hours (22:00..07:00) drop active brightness to 45%, and idle/asleep
    /// dims the chamber to a steady low glow (12% day, 6% night).
    pub fn effective_chamber_gain(&self, idle: bool, night: bool) -> f32 {
        let factor = match (idle, night) {
            (false, false) => 1.00,
            (false, true) => 0.45,
            (true, false) => 0.12,
            (true, true) => 0.06,
        };
        (self.gain() * factor).clamp(0.02, 2.0)
    }

    /// Gamma-encoded sRGB multiplier for the 480x480 LCD frame matching ~45% linear
    /// luminance at night and ~12% day / ~6% night when idle, unless a thermal limit triggers.
    pub fn effective_lcd_srgb_scale(&self, idle: bool, night: bool, thermal_fault: bool) -> f32 {
        if thermal_fault {
            return 1.0;
        }
        let user_linear = self.gain().clamp(0.05, 1.0);
        let target_linear = match (idle, night) {
            (false, false) => user_linear,
            (false, true) => user_linear * 0.45,
            (true, false) => user_linear * 0.12,
            (true, true) => user_linear * 0.06,
        };
        target_linear.powf(1.0 / 2.2).clamp(0.18, 1.0)
    }

    pub fn is_drift(&self) -> bool {
        self.motion == MotionMode::Drift
    }
}

pub const NIGHT_START_HOUR: u32 = 22;
pub const NIGHT_END_HOUR: u32 = 7;

pub const fn is_night_hour(hour: u32) -> bool {
    hour >= NIGHT_START_HOUR || hour < NIGHT_END_HOUR
}

pub fn local_hour_now() -> u32 {
    // SAFETY: `time` and `localtime_r` write into stack-allocated `time_t` and `tm` values.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            12
        } else {
            (tm.tm_hour as u32).min(23)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_state_and_json_roundtrip() {
        let def = RigState::default();
        assert!(!def.stealth);
        assert!(def.is_drift());
        assert_eq!(def.brightness_pct, 100);
        assert_eq!(def.face, FaceKind::Block);
        assert!((def.gain() - 1.0).abs() < 1e-6);

        // Backward compatibility with state.json missing `face`
        let legacy = r#"{"stealth":false,"motion":"drift","brightness_pct":90}"#;
        let upgraded: RigState = serde_json::from_str(legacy).unwrap();
        assert_eq!(upgraded.face, FaceKind::Block);
        assert_eq!(upgraded.brightness_pct, 90);

        let custom = RigState {
            stealth: true,
            motion: MotionMode::Still,
            brightness_pct: 140,
            face: FaceKind::Mark,
        };
        let raw = serde_json::to_string(&custom).unwrap();
        assert!(raw.contains("\"still\""));
        assert!(raw.contains("\"mark\""));
        let parsed: RigState = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed, custom);
        assert!(!parsed.is_drift());
        assert_eq!(parsed.face.next(), FaceKind::Columns);
        assert!((parsed.gain() - 1.4).abs() < 1e-6);
    }

    #[test]
    fn gain_clamps_extremes() {
        let low = RigState {
            brightness_pct: 0,
            ..RigState::default()
        };
        let high = RigState {
            brightness_pct: 500,
            ..RigState::default()
        };
        assert!((low.gain() - 0.05).abs() < 1e-6);
        assert!((high.gain() - 2.0).abs() < 1e-6);
    }

    #[test]
    fn night_and_idle_schedules_order_strictly() {
        assert!(is_night_hour(22));
        assert!(is_night_hour(23));
        assert!(is_night_hour(0));
        assert!(is_night_hour(6));
        assert!(!is_night_hour(7));
        assert!(!is_night_hour(14));
        assert!(!is_night_hour(21));
        assert!(local_hour_now() <= 23);

        let st = RigState::default();
        let day = st.effective_chamber_gain(false, false);
        let night = st.effective_chamber_gain(false, true);
        let day_idle = st.effective_chamber_gain(true, false);
        let night_idle = st.effective_chamber_gain(true, true);
        assert!(day > night && night > day_idle && day_idle > night_idle && night_idle >= 0.02);

        let lcd_day = st.effective_lcd_srgb_scale(false, false, false);
        let lcd_night = st.effective_lcd_srgb_scale(false, true, false);
        let lcd_day_idle = st.effective_lcd_srgb_scale(true, false, false);
        let lcd_night_idle = st.effective_lcd_srgb_scale(true, true, false);
        assert!(lcd_day > lcd_night && lcd_night > lcd_day_idle && lcd_day_idle > lcd_night_idle);
        assert!((st.effective_lcd_srgb_scale(true, true, true) - 1.0).abs() < 1e-6);
    }
}
