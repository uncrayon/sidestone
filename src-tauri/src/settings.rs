//! What the person chose, in `settings.json` in the config folder.
use serde::{Deserialize, Serialize};
use sidestone_ai::Choice;
use sidestone_core::coach::CoachMode;
use sidestone_core::facts::Thresholds;
use sidestone_engine::EngineSettings;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// `Settings` in src/lib/types.ts. A field that is missing or new gets its default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub theme: Theme,
    pub coach: CoachMode,
    pub mistake_points: f64,
    pub blunder_points: f64,
    pub offer_take_back: bool,
    pub layers: Layers,
    pub layers_while_playing: WhenLayers,
    pub phase_notices: bool,
    pub pause_while_typing: bool,
    pub replay_seconds: f64,
    pub stop_at_key_moves: bool,
    pub level: String,
    /// Ask github.com once a day whether there is a newer version.
    pub look_for_updates: bool,
    pub engine: EngineSettings,
    pub ai: AiSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme { System, Dark, Light }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WhenLayers { Hint, Always }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Layers {
    pub territory: bool,
    pub opportunities: bool,
    pub danger: bool,
    pub best_moves: bool,
    pub mistakes: bool,
    pub move_numbers: bool,
    pub coordinates: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AiSettings {
    /// "none" until the person picks a model: nothing is sent to one before that.
    pub provider: String,
    pub model: Option<String>,
    pub explain_notes: bool,
    pub local_url: Option<String>,
}

impl Default for Layers {
    fn default() -> Self {
        Layers { territory: true, opportunities: true, danger: true, best_moves: false, mistakes: true, move_numbers: false, coordinates: true }
    }
}

impl Default for AiSettings {
    fn default() -> Self {
        AiSettings { provider: "none".into(), model: None, explain_notes: true, local_url: None }
    }
}

impl Default for Settings {
    fn default() -> Self {
        // One core stays free for the window.
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).saturating_sub(1).clamp(1, 16);
        Settings {
            theme: Theme::System,
            coach: CoachMode::Mistakes,
            mistake_points: 6.0,
            blunder_points: 12.0,
            offer_take_back: true,
            layers: Layers::default(),
            layers_while_playing: WhenLayers::Hint,
            phase_notices: true,
            pause_while_typing: true,
            replay_seconds: 3.0,
            stop_at_key_moves: true,
            level: "12k".into(),
            look_for_updates: true,
            engine: EngineSettings { threads, ..Default::default() },
            ai: AiSettings::default(),
        }
    }
}

impl Settings {
    /// Brings numbers from a file or the interface into a range the app can work with.
    fn tidy(mut self) -> Self {
        let within = |v: f64, low: f64, high: f64, or: f64| if v.is_finite() { v.clamp(low, high) } else { or };
        self.mistake_points = within(self.mistake_points, 1.0, 100.0, 6.0);
        self.blunder_points = within(self.blunder_points, self.mistake_points, 200.0, 12.0);
        self.replay_seconds = within(self.replay_seconds, 0.3, 60.0, 3.0);
        self.engine.checked_visits = self.engine.checked_visits.clamp(2, 100_000);
        self
    }

    pub fn thresholds(&self) -> Thresholds {
        Thresholds::new(self.mistake_points, self.blunder_points)
    }

    /// The model to ask, or None when the person wants none.
    pub fn model(&self) -> Option<Choice> {
        let AiSettings { provider, model, local_url, .. } = &self.ai;
        (!provider.is_empty() && provider != "none").then(|| Choice { provider: provider.clone(), model: model.clone(), local_url: local_url.clone() })
    }
}

pub struct Store {
    path: PathBuf,
    now: Mutex<Settings>,
}

impl Store {
    pub fn open(config_dir: &Path) -> Store {
        let path = config_dir.join("settings.json");
        let now = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Settings>(&bytes).unwrap_or_else(|_| {
                // Kept for the person to look at, rather than written over.
                let _ = fs::rename(&path, path.with_extension("damaged"));
                Settings::default()
            }),
            Err(_) => Settings::default(),
        };
        Store { path, now: Mutex::new(now.tidy()) }
    }

    pub fn get(&self) -> Settings {
        self.now.lock().unwrap().clone()
    }

    pub fn set(&self, settings: Settings) -> Result<Settings, String> {
        let settings = settings.tidy();
        // The lock is held while writing, so that two changes end up in the file in their order.
        let mut now = self.now.lock().unwrap();
        write(&self.path, &settings).map_err(|e| format!("Could not save the settings: {e}"))?;
        *now = settings.clone();
        Ok(settings)
    }
}

fn write(path: &Path, settings: &Settings) -> std::io::Result<()> {
    let folder = path.parent().ok_or(ErrorKind::NotFound)?;
    fs::create_dir_all(folder)?;
    let part = path.with_extension("part");
    let mut file = fs::File::create(&part)?;
    file.write_all(&serde_json::to_vec_pretty(settings)?)?;
    file.sync_all()?;
    fs::rename(&part, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_restart_and_old_or_damaged_files() {
        let dir = std::env::temp_dir().join(format!("sidestone-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = Store::open(&dir);
        assert_eq!(store.get().model(), None, "no model is asked before one is chosen");
        let mut s = store.get();
        s.mistake_points = 9.0;
        s.blunder_points = 4.0;
        s.engine.path = Some("/opt/katago".into());
        s.ai.local_url = Some("http://localhost:1".into());
        let saved = store.set(s).unwrap();
        assert_eq!(saved.blunder_points, 9.0, "a blunder never costs less than a mistake");
        assert_eq!(Store::open(&dir).get(), saved);
        // Written by an older version: the rest gets its default.
        fs::write(dir.join("settings.json"), r#"{"level":"3k","engine":{"threads":2},"gone":1}"#).unwrap();
        let old = Store::open(&dir).get();
        assert_eq!((old.level.as_str(), old.engine.threads, old.engine.checked_visits, old.layers.coordinates), ("3k", 2, 40, true));
        fs::write(dir.join("settings.json"), "{oops").unwrap();
        assert_eq!(Store::open(&dir).get(), Settings::default());
        assert!(dir.join("settings.damaged").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
