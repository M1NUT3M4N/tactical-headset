//! Portable JSON configuration persistence for Tactical Headset v0.2.7.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const APP_VERSION: &str = "v0.2.7";
pub const APP_TITLE: &str = "Tactical Headset v0.2.7";

pub const DEFAULT_WIN_WIDTH: f32 = 780.0;
pub const DEFAULT_WIN_HEIGHT: f32 = 490.0;
pub const MIN_WIN_WIDTH: f32 = 580.0;
pub const MIN_WIN_HEIGHT: f32 = 415.0;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SoundPreset {
    pub name: String,
    pub ceiling_db: f32,
    pub floor_db: f32,
    pub recovery_ms: f32,
    pub ratio: f32,
}

impl Default for SoundPreset {
    fn default() -> Self {
        Self {
            name: String::new(),
            ceiling_db: -18.0,
            floor_db: -60.0,
            recovery_ms: 50.0,
            ratio: 100.0,
        }
    }
}

impl SoundPreset {
    pub fn clamped(mut self) -> Self {
        self.name = self.name.trim().to_string();
        self.ceiling_db = self.ceiling_db.clamp(-50.0, 0.0);
        self.floor_db = self.floor_db.clamp(-60.0, (self.ceiling_db - 2.0).max(-60.0));
        self.recovery_ms = self.recovery_ms.clamp(50.0, 1000.0);
        self.ratio = self.ratio.clamp(2.0, 100.0);
        self
    }
}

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
    pub graph_enabled: bool,
    pub window_width: f32,
    pub window_height: f32,
    pub presets: Vec<SoundPreset>,
    pub active_preset: String,
}

/// Zero-allocation, `Copy`-only subset of settings read on the real-time WASAPI audio thread.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DspParams {
    pub enabled: bool,
    pub ceiling_db: f32,
    pub floor_db: f32,
    pub recovery_ms: f32,
    pub ratio: f32,
}

impl DspParams {
    pub fn hold_ms(&self) -> f32 {
        (self.recovery_ms * 0.27).min(150.0)
    }

    pub fn release_ms(&self) -> f32 {
        (self.recovery_ms - self.hold_ms()).max(35.0)
    }
}

impl From<&LimiterSettings> for DspParams {
    fn from(s: &LimiterSettings) -> Self {
        Self {
            enabled: s.enabled,
            ceiling_db: s.ceiling_db,
            floor_db: s.floor_db,
            recovery_ms: s.recovery_ms,
            ratio: s.ratio,
        }
    }
}

impl Default for LimiterSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            ceiling_db: -18.0,
            floor_db: -60.0,
            recovery_ms: 50.0,
            ratio: 100.0,
            buffer_ms: 15,
            output_device: String::new(),
            graph_enabled: true,
            window_width: DEFAULT_WIN_WIDTH,
            window_height: DEFAULT_WIN_HEIGHT,
            presets: Vec::new(),
            active_preset: String::new(),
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
        if !self.window_width.is_finite() || self.window_width < 100.0 {
            self.window_width = DEFAULT_WIN_WIDTH;
        } else {
            self.window_width = self.window_width.clamp(MIN_WIN_WIDTH, 3840.0);
        }
        if !self.window_height.is_finite() || self.window_height < 100.0 {
            self.window_height = DEFAULT_WIN_HEIGHT;
        } else {
            self.window_height = self.window_height.clamp(MIN_WIN_HEIGHT, 2160.0);
        }

        let mut clean_presets = Vec::with_capacity(self.presets.len());
        let mut seen = std::collections::HashSet::new();
        for p in self.presets.drain(..) {
            let cp = p.clamped();
            if cp.name.is_empty() {
                continue;
            }
            let key = cp.name.to_lowercase();
            if seen.insert(key) {
                clean_presets.push(cp);
            }
        }
        self.presets = clean_presets;
        self.active_preset = self.active_preset.trim().to_string();
        if !self.active_preset.is_empty()
            && !self
                .presets
                .iter()
                .any(|p| p.name.eq_ignore_ascii_case(&self.active_preset))
        {
            self.active_preset.clear();
        }
        self
    }

    pub fn save_preset_from_current(&mut self, raw_name: &str) -> bool {
        let name = raw_name.trim().to_string();
        if name.is_empty() {
            return false;
        }
        let entry = SoundPreset {
            name: name.clone(),
            ceiling_db: self.ceiling_db,
            floor_db: self.floor_db,
            recovery_ms: self.recovery_ms,
            ratio: self.ratio,
        }
        .clamped();
        if let Some(existing) = self
            .presets
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(&name))
        {
            *existing = entry;
        } else {
            self.presets.push(entry);
        }
        self.active_preset = name;
        true
    }

    pub fn apply_preset_by_name(&mut self, name: &str) -> bool {
        let Some(p) = self
            .presets
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .cloned()
        else {
            return false;
        };
        self.ceiling_db = p.ceiling_db;
        self.floor_db = p.floor_db;
        self.recovery_ms = p.recovery_ms;
        self.ratio = p.ratio;
        self.active_preset = p.name;
        true
    }

    pub fn delete_active_preset(&mut self) -> bool {
        if self.active_preset.is_empty() {
            return false;
        }
        let target = self.active_preset.clone();
        let before = self.presets.len();
        self.presets.retain(|p| !p.name.eq_ignore_ascii_case(&target));
        self.active_preset.clear();
        self.presets.len() != before
    }

    pub fn dsp_params(&self) -> DspParams {
        DspParams::from(self)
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

/// Atomically saves settings + personal presets via write-temp -> fsync -> rename,
/// preventing truncated/corrupted JSON if the system loses power or crashes mid-save.
pub fn save_settings(settings: &LimiterSettings, path: &Path) {
    let clean = settings.clone().clamped();
    let Ok(json) = serde_json::to_string_pretty(&clean) else {
        return;
    };
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    let tmp_name = format!(
        "{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("tactical_headset_settings.json")
    );
    let tmp_path = path.with_file_name(tmp_name);

    let write_ok = (|| -> std::io::Result<()> {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(json.as_bytes())?;
        f.sync_all()?;
        Ok(())
    })()
    .is_ok();

    if !write_ok {
        let _ = fs::remove_file(&tmp_path);
        return;
    }

    for attempt in 0..3 {
        if fs::rename(&tmp_path, path).is_ok() {
            return;
        }
        if attempt < 2 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    let _ = fs::remove_file(&tmp_path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_window_size_persistence_and_legacy_json_compat() {
        // Legacy v0.18 JSON (including deprecated always_on_top) loads safely with new defaults
        let legacy = r#"{"enabled":true,"ceiling_db":-22.0,"buffer_ms":15,"always_on_top":true}"#;
        let parsed: LimiterSettings = serde_json::from_str::<LimiterSettings>(legacy).unwrap().clamped();
        assert_eq!(parsed.recovery_ms, 50.0);
        assert_eq!(parsed.window_width, DEFAULT_WIN_WIDTH);
        assert_eq!(parsed.window_height, DEFAULT_WIN_HEIGHT);

        // Slightly below min width due to DPI rounding clamps to MIN_WIN_WIDTH (never resets to default!)
        let mut narrow = LimiterSettings::default();
        narrow.window_width = MIN_WIN_WIDTH - 2.0;
        narrow.window_height = MIN_WIN_HEIGHT - 1.0;
        let clamped_narrow = narrow.clamped();
        assert_eq!(clamped_narrow.window_width, MIN_WIN_WIDTH);
        assert_eq!(clamped_narrow.window_height, MIN_WIN_HEIGHT);

        // Custom resized window round-trips cleanly and clamps out-of-range values
        let mut s = LimiterSettings::default();
        s.window_width = 960.0;
        s.window_height = 640.0;
        let json = serde_json::to_string(&s.clamped()).unwrap();
        let loaded: LimiterSettings = serde_json::from_str::<LimiterSettings>(&json).unwrap().clamped();
        assert_eq!(loaded.window_width, 960.0);
        assert_eq!(loaded.window_height, 640.0);

        // Zero / corrupted size resets safely to default
        let mut bad = LimiterSettings::default();
        bad.window_width = 0.0;
        bad.window_height = f32::NAN;
        let fixed = bad.clamped();
        assert_eq!(fixed.window_width, DEFAULT_WIN_WIDTH);
        assert_eq!(fixed.window_height, DEFAULT_WIN_HEIGHT);
    }

    #[test]
    fn test_personal_presets_json_roundtrip_and_crud() {
        let mut s = LimiterSettings::default();
        s.ceiling_db = -22.0;
        s.floor_db = -36.0;
        s.recovery_ms = 80.0;
        s.ratio = 100.0;
        assert!(s.save_preset_from_current("배그"));

        s.ceiling_db = -14.0;
        s.floor_db = -60.0;
        s.recovery_ms = 120.0;
        s.ratio = 12.0;
        assert!(s.save_preset_from_current("영화"));
        assert_eq!(s.presets.len(), 2);
        assert_eq!(s.active_preset, "영화");

        // Round-trip through JSON
        let json = serde_json::to_string_pretty(&s.clamped()).unwrap();
        let mut loaded: LimiterSettings = serde_json::from_str::<LimiterSettings>(&json).unwrap().clamped();
        assert_eq!(loaded.presets.len(), 2);
        assert_eq!(loaded.active_preset, "영화");

        // Apply saved preset restores exact 4 tuning values
        assert!(loaded.apply_preset_by_name("배그"));
        assert_eq!(loaded.ceiling_db, -22.0);
        assert_eq!(loaded.floor_db, -36.0);
        assert_eq!(loaded.recovery_ms, 80.0);
        assert_eq!(loaded.ratio, 100.0);

        // Overwrite existing preset keeps count unchanged
        loaded.ceiling_db = -24.5;
        assert!(loaded.save_preset_from_current("배그"));
        assert_eq!(loaded.presets.len(), 2);
        assert_eq!(loaded.presets[0].ceiling_db, -24.5);

        // Delete active preset removes it and clears active_preset
        assert!(loaded.delete_active_preset());
        assert_eq!(loaded.presets.len(), 1);
        assert!(loaded.active_preset.is_empty());
        assert_eq!(loaded.presets[0].name, "영화");
    }

    #[test]
    fn test_atomic_save_settings_preserves_presets_without_tmp_residue() {
        let dir = std::env::temp_dir().join(format!(
            "tactical_headset_atomic_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let cfg_file = dir.join("tactical_headset_settings.json");
        let tmp_file = dir.join("tactical_headset_settings.json.tmp");

        let mut s = LimiterSettings::default();
        s.ceiling_db = -21.5;
        s.save_preset_from_current("배그");
        save_settings(&s, &cfg_file);
        assert!(cfg_file.exists());
        assert!(!tmp_file.exists(), "temp file must be atomically renamed away");

        // Overwrite existing file cleanly
        s.ceiling_db = -16.0;
        s.save_preset_from_current("발로란트");
        save_settings(&s, &cfg_file);
        assert!(!tmp_file.exists(), "temp file must not remain after overwrite");

        let loaded = load_settings(&cfg_file);
        assert_eq!(loaded.presets.len(), 2);
        assert_eq!(loaded.active_preset, "발로란트");
        assert_eq!(loaded.ceiling_db, -16.0);

        let _ = fs::remove_dir_all(&dir);
    }
}
