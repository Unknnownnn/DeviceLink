use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::paths::settings_path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeckShortcut {
    pub id: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_icon: Option<String>,
    #[serde(flatten, default)]
    pub extra: BTreeMap<String, Value>,
}

impl DeckShortcut {
    pub fn new(id: impl Into<String>, label: impl Into<String>, kind: impl Into<String>, target: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: kind.into(),
            target: target.into(),
            custom_icon: None,
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub openrouter_api_key: String,
    #[serde(default = "default_model")]
    pub openrouter_model: String,
    #[serde(default = "default_allowed_dirs")]
    pub allowed_launch_dirs: Vec<String>,
    #[serde(default = "default_approved_apps")]
    pub approved_apps: BTreeMap<String, String>,
    #[serde(default = "default_deck_shortcuts")]
    pub deck_shortcuts: Vec<DeckShortcut>,
    #[serde(default)]
    pub start_minimized_on_launch: bool,
    #[serde(flatten, default)]
    pub extra: BTreeMap<String, Value>,
}

fn default_model() -> String {
    "google/gemini-2.5-flash".to_string()
}

fn default_allowed_dirs() -> Vec<String> {
    vec!["C:\\Games".to_string(), "D:\\".to_string(), "E:\\".to_string()]
}

fn default_approved_apps() -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    map.insert("notepad".to_string(), "notepad.exe".to_string());
    map.insert("calculator".to_string(), "calc.exe".to_string());
    map.insert("explorer".to_string(), "explorer.exe".to_string());
    map
}

fn default_deck_shortcuts() -> Vec<DeckShortcut> {
    vec![
        DeckShortcut::new("notepad", "Notepad", "app", "notepad.exe"),
        DeckShortcut::new("calculator", "Calculator", "app", "calc.exe"),
        DeckShortcut::new("steam", "Steam (CS2)", "steam", "730"),
    ]
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            openrouter_api_key: String::new(),
            openrouter_model: default_model(),
            allowed_launch_dirs: default_allowed_dirs(),
            approved_apps: default_approved_apps(),
            deck_shortcuts: default_deck_shortcuts(),
            start_minimized_on_launch: false,
            extra: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        Self::load_from(&settings_path())
    }

    pub fn load_from(path: &Path) -> Self {
        if !path.exists() {
            let settings = Self::default();
            if let Err(err) = settings.save_to(path) {
                log::warn!("[Settings] Could not create {}: {}", path.display(), err);
            }
            return settings;
        }
        match fs::read_to_string(path) {
            Ok(raw) => match serde_json::from_str::<Settings>(&raw) {
                Ok(settings) => settings,
                Err(err) => {
                    log::error!("[Settings] Invalid {}: {}", path.display(), err);
                    Self::default()
                }
            },
            Err(err) => {
                log::error!("[Settings] Could not read {}: {}", path.display(), err);
                Self::default()
            }
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&settings_path())
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let mut file = fs::File::create(path)?;
        file.write_all(json.as_bytes())?;
        file.write_all(b"\n")?;
        Ok(())
    }

    pub fn get_deck_shortcuts(&self) -> &[DeckShortcut] {
        &self.deck_shortcuts
    }

    pub fn get_approved_apps(&self) -> &BTreeMap<String, String> {
        &self.approved_apps
    }

    pub fn add_shortcut(&mut self, shortcut: DeckShortcut) {
        self.deck_shortcuts.push(shortcut);
    }

    pub fn remove_shortcut(&mut self, id: &str) {
        self.deck_shortcuts.retain(|s| s.id != id);
    }

    pub fn update_shortcut(
        &mut self,
        old_id: &str,
        new_label: &str,
        new_type: &str,
        new_target: &str,
        custom_icon: Option<String>,
    ) -> bool {
        if let Some(shortcut) = self.deck_shortcuts.iter_mut().find(|s| s.id == old_id) {
            shortcut.label = new_label.to_string();
            shortcut.kind = new_type.to_string();
            shortcut.target = new_target.to_string();
            shortcut.custom_icon = custom_icon;
            shortcut.id = new_label.to_lowercase().replace(' ', "_");
            true
        } else {
            false
        }
    }

    pub fn add_app(&mut self, name: &str, exe: &str) {
        self.approved_apps.insert(name.to_lowercase(), exe.to_string());
    }

    pub fn remove_app(&mut self, name: &str) {
        self.approved_apps.remove(&name.to_lowercase());
    }

    pub fn update_app(&mut self, old_name: &str, new_name: &str, new_exe: &str) -> bool {
        let old_lower = old_name.to_lowercase();
        if self.approved_apps.contains_key(&old_lower) {
            if old_lower != new_name.to_lowercase() {
                self.approved_apps.remove(&old_lower);
            }
            self.approved_apps
                .insert(new_name.to_lowercase(), new_exe.to_string());
            true
        } else {
            false
        }
    }

    pub fn openrouter_api_key(&self) -> &str {
        &self.openrouter_api_key
    }

    pub fn openrouter_model(&self) -> &str {
        &self.openrouter_model
    }

    pub fn update_openrouter_settings(&mut self, api_key: &str, model: &str) {
        self.openrouter_api_key = api_key.trim().to_string();
        self.openrouter_model = model.trim().to_string();
    }

    pub fn path() -> PathBuf {
        settings_path()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_python() {
        let s = Settings::default();
        assert_eq!(s.openrouter_model, "google/gemini-2.5-flash");
        assert_eq!(s.deck_shortcuts.len(), 3);
        assert_eq!(s.deck_shortcuts[2].kind, "steam");
        assert_eq!(s.approved_apps["notepad"], "notepad.exe");
    }

    #[test]
    fn unknown_keys_survive_round_trip() {
        let raw = r#"{"openrouter_model":"x","future_key":{"a":1},"deck_shortcuts":[]}"#;
        let s: Settings = serde_json::from_str(raw).unwrap();
        assert!(s.extra.contains_key("future_key"));
        let out = serde_json::to_string(&s).unwrap();
        assert!(out.contains("future_key"));
    }
}
