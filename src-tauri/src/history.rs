use crate::state::TriggerMode;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const MAX_HISTORY_ENTRIES: usize = 50;

pub fn default_idle_unload_minutes() -> u32 {
    10
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppSettings {
    pub shortcut: String,
    pub mode: TriggerMode,
    pub mic_device: String,
    pub language: String,
    pub model_pack: String,
    pub restore_clipboard: bool,
    #[serde(default = "default_idle_unload_minutes")]
    pub idle_unload_minutes: u32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            shortcut: if cfg!(target_os = "macos") {
                "Option+Space".to_string()
            } else {
                "Alt+Space".to_string()
            },
            mode: TriggerMode::Both,
            mic_device: "default".to_string(),
            language: "en".to_string(),
            model_pack: "en-ru-uk".to_string(),
            restore_clipboard: true,
            idle_unload_minutes: default_idle_unload_minutes(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HistoryEntry {
    pub id: String,
    pub text: String,
    pub language: String,
    pub timestamp_ms: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct AppStore {
    pub settings: AppSettings,
    pub history: Vec<HistoryEntry>,
}

impl AppStore {
    pub fn load_from_path(path: &Path) -> Self {
        let Ok(contents) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&contents).unwrap_or_default()
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create store directory: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize store: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| format!("Failed to write store: {e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("Failed to commit store: {e}"))?;
        Ok(())
    }

    pub fn push_history(&mut self, entry: HistoryEntry) {
        self.history.insert(0, entry);
        if self.history.len() > MAX_HISTORY_ENTRIES {
            self.history.truncate(MAX_HISTORY_ENTRIES);
        }
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn positive_save_and_load_roundtrip() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("state.json");

        let mut store = AppStore::default();
        store.settings.mode = TriggerMode::PushToTalk;
        store.push_history(HistoryEntry {
            id: "1".into(),
            text: "Hello TinySpeech".into(),
            language: "en".into(),
            timestamp_ms: 1700000000000,
            duration_ms: 1200,
        });
        store.save_to_path(&path).unwrap();

        let loaded = AppStore::load_from_path(&path);
        assert_eq!(loaded, store);
    }

    #[test]
    fn positive_history_caps_at_50_entries() {
        let mut store = AppStore::default();
        for i in 0..65 {
            store.push_history(HistoryEntry {
                id: i.to_string(),
                text: format!("Entry {i}"),
                language: "en".into(),
                timestamp_ms: i as u64,
                duration_ms: 500,
            });
        }
        assert_eq!(store.history.len(), MAX_HISTORY_ENTRIES);
        assert_eq!(store.history[0].id, "64");
        assert_eq!(store.history[49].id, "15");
    }

    #[test]
    fn negative_missing_or_corrupt_file_returns_defaults() {
        let dir = TempDir::new().unwrap();
        let missing = dir.path().join("does_not_exist.json");
        assert_eq!(AppStore::load_from_path(&missing), AppStore::default());

        let corrupt = dir.path().join("corrupt.json");
        std::fs::write(&corrupt, "{ invalid json !!!").unwrap();
        assert_eq!(AppStore::load_from_path(&corrupt), AppStore::default());
    }

    #[test]
    fn positive_legacy_settings_json_without_idle_unload_deserializes_with_default() {
        let legacy = r#"{
            "settings": {
                "shortcut": "RightCmd",
                "mode": "both",
                "mic_device": "default",
                "language": "en",
                "model_pack": "en-ru-uk",
                "restore_clipboard": true
            },
            "history": []
        }"#;
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("state.json");
        std::fs::write(&path, legacy).unwrap();

        let loaded = AppStore::load_from_path(&path);
        assert_eq!(loaded.settings.shortcut, "RightCmd");
        assert_eq!(loaded.settings.idle_unload_minutes, 10);
    }
}
