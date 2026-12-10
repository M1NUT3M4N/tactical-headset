//! Portable JSON configuration persistence for Tactical Headset v0.17.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const APP_VERSION: &str = "v0.18";
pub const APP_TITLE: &str = "Tactical Headset v0.18";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LimiterSettings {
    pub enabled: bool,
    pub ceiling_db: f32,
    pub floor_db: f32,
    pub recovery_ms: f32,
    pub ratio: f32,
    pub buffer_ms: i32,
    pub output_device: String,
    pub always_on_top: bool,
    pub graph_enabled: bool,
}

impl Default for LimiterSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            ceiling_db: -18.0,
            floor_db: -60.0,
            recovery_ms: 300.0,
            ratio: 100.0,
            buffer_ms: 15,
            output_device: String::new(),
            always_on_top: false,
            graph_enabled: true,
        }
    }
}

impl LimiterSettings {
    pub fn clamped(mut self) -> Self {
        self.ceiling_db = self.ceiling_db.clamp(-50.0, 0.0);
        self.floor_db = self.floor_db.clamp(-60.0, (self.ceiling_db - 2.0).max(-60.0));
        self.recovery_ms = self.recovery_ms.clamp(50.0, 1000.0);
        self.ratio = self.ratio.clamp(2.0, 100.0);
        let snapped = ((self.buffer_ms as f32 / 5.0).round() as i32) * 5;
        self.buffer_ms = snapped.clamp(15, 100);
        self.output_device = self.output_device.trim().to_string();
        self
    }

    pub fn hold_ms(&self) -> f32 {
        (self.recovery_ms * 0.27).min(150.0)
    }

    pub fn release_ms(&self) -> f32 {
        (self.recovery_ms - self.hold_ms()).max(35.0)
    }
}

pub fn config_path() -> PathBuf {
    let base = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("tactical_headset_settings.json")
}

pub fn load_settings(path: &Path) -> LimiterSettings {
    let Ok(raw) = fs::read_to_string(path) else {
        return LimiterSettings::default();
    };
    serde_json::from_str::<LimiterSettings>(&raw)
        .map(|s| s.clamped())
        .unwrap_or_default()
}

pub fn save_settings(settings: &LimiterSettings, path: &Path) {
    let clean = settings.clone().clamped();
    if let Ok(json) = serde_json::to_string_pretty(&clean) {
        let _ = fs::write(path, json);
    }
}
