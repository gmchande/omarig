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

    pub fn is_drift(&self) -> bool {
        self.motion == MotionMode::Drift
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
}
