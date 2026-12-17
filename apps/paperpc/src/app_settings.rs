//! Definições globais da aplicação (separadas da configuração Lua ativa).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_language() -> String {
    "pt".to_owned()
}

fn default_theme() -> String {
    "system".to_owned()
}

fn default_last_page() -> String {
    "home".to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub auto_run: bool,
    #[serde(default = "default_true")]
    pub system_tray: bool,
    #[serde(default)]
    pub start_minimized: bool,
    #[serde(default = "default_true")]
    pub hardware_acceleration: bool,
    #[serde(default)]
    pub auto_update: bool,
    #[serde(default)]
    pub discord_rpc: bool,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_last_page")]
    pub last_page: String,
    #[serde(default)]
    pub modifications_enabled: bool,
    #[serde(default)]
    pub modifications_acknowledged: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_run: false,
            system_tray: true,
            start_minimized: false,
            hardware_acceleration: true,
            auto_update: false,
            discord_rpc: false,
            language: default_language(),
            theme: default_theme(),
            last_page: default_last_page(),
            modifications_enabled: false,
            modifications_acknowledged: false,
        }
    }
}

impl AppSettings {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Self>(&text).ok())
            .map(Self::sanitized)
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                format!("não foi possível criar '{}': {error}", parent.display())
            })?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|error| format!("não foi possível serializar definições: {error}"))?;
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, text).map_err(|error| {
            format!(
                "não foi possível escrever '{}': {error}",
                temporary.display()
            )
        })?;
        fs::rename(&temporary, path)
            .map_err(|error| format!("não foi possível substituir '{}': {error}", path.display()))
    }

    pub fn sanitized(mut self) -> Self {
        if self.language != "en" {
            self.language = "pt".to_owned();
        }
        if !matches!(self.theme.as_str(), "system" | "light" | "dark") {
            self.theme = "system".to_owned();
        }
        if !matches!(
            self.last_page.as_str(),
            "home"
                | "wallpapers"
                | "widgets"
                | "plugins"
                | "mods"
                | "windhawk"
                | "profiles"
                | "settings"
        ) {
            self.last_page = default_last_page();
        }
        if !self.modifications_acknowledged {
            self.modifications_enabled = false;
        }
        self
    }

    pub fn is_english(&self) -> bool {
        self.language == "en"
    }

    pub fn device_changed(&self, other: &Self) -> bool {
        self.hardware_acceleration != other.hardware_acceleration
            || self.auto_update != other.auto_update
    }
}

pub fn default_settings_path() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|dir| dir.join("PaperPC").join("settings.json"))
        .unwrap_or_else(|| std::env::temp_dir().join("paperpc-settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_safe_and_valid() {
        let settings = AppSettings::default();
        assert!(!settings.auto_run);
        assert!(settings.system_tray);
        assert!(!settings.start_minimized);
        assert!(settings.hardware_acceleration);
        assert!(!settings.auto_update);
        assert!(!settings.discord_rpc);
        assert_eq!(settings.language, "pt");
        assert_eq!(settings.theme, "system");
        assert_eq!(settings.last_page, "home");
        assert!(!settings.modifications_enabled);
        assert!(!settings.modifications_acknowledged);
    }

    #[test]
    fn saves_and_loads_settings_roundtrip() {
        let path =
            std::env::temp_dir().join(format!("paperpc-settings-test-{}.json", std::process::id()));
        let mut settings = AppSettings::default();
        settings.auto_run = true;
        settings.start_minimized = true;
        settings.hardware_acceleration = false;
        settings.discord_rpc = true;
        settings.language = "en".to_owned();
        settings.theme = "light".to_owned();
        settings.last_page = "profiles".to_owned();
        settings.modifications_acknowledged = true;
        settings.modifications_enabled = true;
        settings.save(&path).unwrap();
        let loaded = AppSettings::load(&path);
        assert_eq!(loaded, settings);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn sanitizes_unknown_preferences() {
        let settings = AppSettings {
            language: "xx".to_owned(),
            theme: "neon".to_owned(),
            last_page: "unknown".to_owned(),
            ..AppSettings::default()
        }
        .sanitized();
        assert_eq!(settings.language, "pt");
        assert_eq!(settings.theme, "system");
        assert_eq!(settings.last_page, "home");
    }

    #[test]
    fn older_settings_without_discord_rpc_keep_presence_disabled() {
        let settings: AppSettings = serde_json::from_str(
            r#"{"auto_run":false,"system_tray":true,"start_minimized":false,"hardware_acceleration":true,"auto_update":false,"language":"pt","theme":"system","last_page":"home"}"#,
        )
        .expect("older settings should remain compatible");
        assert!(!settings.discord_rpc);
        assert!(!settings.modifications_enabled);
        assert!(!settings.modifications_acknowledged);
    }

    #[test]
    fn modifications_require_acknowledgement() {
        let settings = AppSettings {
            modifications_enabled: true,
            modifications_acknowledged: false,
            ..AppSettings::default()
        }
        .sanitized();
        assert!(!settings.modifications_enabled);
        assert!(!settings.modifications_acknowledged);
    }
}
