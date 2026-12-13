//! App settings (settings.json in the data folder). Same defaults and rules as ui/src/lib/settings.ts.

use serde::{Deserialize, Serialize};
use tekaudio_core::{EqSettings, RgMode, RgSettings};

pub const FONTS: [&str; 6] = ["Segoe UI", "Inter", "Calibri", "Verdana", "Atkinson Hyperlegible", "System"];
pub const MIN_FONT: u32 = 11;
pub const MAX_FONT: u32 = 24;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomColours {
    pub text: Option<String>,
    pub accent: Option<String>,
    pub background: Option<String>,
    pub button: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    // Appearance
    pub theme: String,
    pub custom: CustomColours,
    pub font_family: String,
    pub font_size: u32,
    pub reduce_glass: bool,
    pub density: String,
    // Library
    pub scan_on_start: bool,
    pub art_names: Vec<String>,
    // Playback
    pub replay_gain: RgSettings,
    pub resume_on_start: bool,
    pub volume: f32,
    pub muted: bool,
    // Sound
    pub eq: EqSettings,
    // Lyrics
    pub show_lyrics: bool,
    pub lyrics_font_scale: f32,
    // Tags
    pub backup_before_write: bool,
    // Integration
    pub close_to_tray: bool,
    pub media_keys: bool,
    pub mini_on_top: bool,
    // Network: empty in v0.1. TekMusic contacts no host at all.
    pub network_hosts: Vec<String>,
    pub update_check: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "ember".into(),
            custom: CustomColours::default(),
            font_family: "Segoe UI".into(),
            font_size: 14,
            reduce_glass: false,
            density: "comfortable".into(),
            scan_on_start: true,
            art_names: crate::art::FOLDER_NAMES.iter().map(|s| s.to_string()).collect(),
            replay_gain: RgSettings::default(),
            resume_on_start: true,
            volume: 0.8,
            muted: false,
            eq: EqSettings::default(),
            show_lyrics: true,
            lyrics_font_scale: 1.0,
            backup_before_write: true,
            close_to_tray: false,
            media_keys: true,
            mini_on_top: true,
            network_hosts: vec![],
            update_check: false,
        }
    }
}

fn hex6(v: &Option<String>) -> Option<String> {
    v.as_ref().map(|s| s.trim().to_lowercase()).filter(|s| s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit()))
}

impl Settings {
    /// Same rules as normalizeSettings() in the UI.
    pub fn normalized(mut self) -> Self {
        let t = self.theme.trim().to_lowercase();
        self.theme = match t.as_str() {
            "ember" | "jungle" | "custom" => t,
            // older names
            "tektribe ember" => "ember".into(),
            _ => "ember".into(),
        };
        self.custom = CustomColours { text: hex6(&self.custom.text), accent: hex6(&self.custom.accent), background: hex6(&self.custom.background), button: hex6(&self.custom.button) };
        if !FONTS.contains(&self.font_family.as_str()) {
            self.font_family = "Segoe UI".into();
        }
        self.font_size = self.font_size.clamp(MIN_FONT, MAX_FONT);
        if !matches!(self.density.as_str(), "comfortable" | "compact") {
            self.density = "comfortable".into();
        }
        self.volume = if self.volume.is_finite() { self.volume.clamp(0.0, 1.0) } else { 0.8 };
        self.lyrics_font_scale = if self.lyrics_font_scale.is_finite() { self.lyrics_font_scale.clamp(0.7, 2.0) } else { 1.0 };
        self.eq = self.eq.clone().normalized();
        let rg = &mut self.replay_gain;
        rg.preamp_db = if rg.preamp_db.is_finite() { rg.preamp_db.clamp(-15.0, 15.0) } else { 0.0 };
        rg.untagged_db = if rg.untagged_db.is_finite() { rg.untagged_db.clamp(-15.0, 15.0) } else { 0.0 };
        // v0.1 has nothing on the network page; the list stays empty whatever the file says.
        self.network_hosts.clear();
        self
    }

    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str::<Settings>(&s).ok()).unwrap_or_default().normalized()
    }

    pub fn save(&self, path: &std::path::Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    pub fn rg_mode(&self) -> RgMode {
        self.replay_gain.mode
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_and_normalising() {
        let d = Settings::default();
        assert_eq!(d.theme, "ember");
        assert!(!d.update_check, "update check is off by default");
        assert!(d.network_hosts.is_empty());
        let s: Settings = serde_json::from_str(r##"{"theme":"TekTribe Ember","fontSize":99,"fontFamily":"Comic","volume":7,"custom":{"text":"#ABCDEF","accent":"red"},"networkHosts":["x.com"]}"##).unwrap();
        let s = s.normalized();
        assert_eq!(s.theme, "ember");
        assert_eq!(s.font_size, MAX_FONT);
        assert_eq!(s.font_family, "Segoe UI");
        assert_eq!(s.volume, 1.0);
        assert_eq!(s.custom.text.as_deref(), Some("#abcdef"));
        assert_eq!(s.custom.accent, None);
        assert!(s.network_hosts.is_empty());
        let j: Settings = serde_json::from_str(r#"{"theme":"Jungle"}"#).unwrap();
        assert_eq!(j.normalized().theme, "jungle");
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.json");
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p), s);
    }
}
