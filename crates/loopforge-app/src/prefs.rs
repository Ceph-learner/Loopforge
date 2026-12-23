use std::fs;
use std::path::{Path, PathBuf};

use loopforge_dsp::{KeyDetectorKind, SeparationModelKind};
use loopforge_models::DownloadSourcePolicy;
use loopforge_ui::{Language, ThemeMode};
use serde::{Deserialize, Serialize};

/// Persisted lightweight user preferences stored beside the model store directory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserPreferences {
    pub theme: ThemeMode,
    pub language: Language,
    pub offline_mode: bool,
    pub key_detector_kind: KeyDetectorKind,
    pub separation_model: SeparationModelKind,
    pub bpm: f32,
    pub download_source_policy: DownloadSourcePolicy,
    pub custom_models_dir: Option<PathBuf>,
}

impl Default for UserPreferences {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            language: Language::ZhCn,
            offline_mode: false,
            key_detector_kind: KeyDetectorKind::DroneV2,
            separation_model: SeparationModelKind::MdxNet2Stem,
            bpm: 120.0,
            download_source_policy: DownloadSourcePolicy::Auto,
            custom_models_dir: None,
        }
    }
}

impl UserPreferences {
    /// Resolve `preferences.json` inside `data_dir` (e.g. `<exe_dir>/data/preferences.json`).
    pub fn path_for_data_dir(data_dir: &Path) -> PathBuf {
        data_dir.join("preferences.json")
    }

    /// Resolve `preferences.json` under the parent of `models_dir`.
    pub fn path_for_models_dir(models_dir: &Path) -> PathBuf {
        models_dir
            .parent()
            .unwrap_or(models_dir)
            .join("preferences.json")
    }

    /// Load preferences from disk, falling back cleanly to defaults if absent or corrupted.
    pub fn load_or_default(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut prefs: Self = serde_json::from_str(&raw).unwrap_or_default();
        if !prefs.bpm.is_finite() {
            prefs.bpm = 120.0;
        } else {
            prefs.bpm = prefs.bpm.clamp(40.0, 240.0);
        }
        prefs
    }

    /// Save preferences atomically via a `.tmp` file + rename so crashes never corrupt JSON.
    pub fn save_atomic(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
        let tmp = path.with_extension("json.tmp");
        if let Err(err) = fs::write(&tmp, json) {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        if let Err(err) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        Ok(())
    }
}
