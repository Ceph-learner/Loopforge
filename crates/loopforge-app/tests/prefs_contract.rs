use std::fs;
use std::path::PathBuf;

use loopforge_app::prefs::UserPreferences;
use loopforge_dsp::{KeyDetectorKind, SeparationModelKind};
use loopforge_models::DownloadSourcePolicy;
use loopforge_ui::{Language, ThemeMode};

#[test]
fn user_preferences_roundtrip_and_corrupt_json_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let path = UserPreferences::path_for_data_dir(dir.path());

    // Missing file returns defaults.
    assert_eq!(
        UserPreferences::load_or_default(&path),
        UserPreferences::default()
    );

    let custom = UserPreferences {
        theme: ThemeMode::Light,
        language: Language::En,
        offline_mode: true,
        key_detector_kind: KeyDetectorKind::SheetSage2Refined,
        separation_model: SeparationModelKind::HtDemucs6s,
        bpm: 138.5,
        download_source_policy: DownloadSourcePolicy::OfficialFirst,
        custom_models_dir: Some(PathBuf::from("/custom/models")),
    };
    custom.save_atomic(&path).unwrap();
    assert_eq!(UserPreferences::load_or_default(&path), custom);

    // Legacy v0.1.3 JSON lacking new fields deserializes cleanly via `#[serde(default)]`.
    fs::write(
        &path,
        r#"{"theme":"Dark","language":"ZhCn","offline_mode":false,"key_detector_kind":"DroneV2","separation_model":"MdxNet2Stem","bpm":128.0}"#,
    )
    .unwrap();
    let legacy = UserPreferences::load_or_default(&path);
    assert_eq!(legacy.bpm, 128.0);
    assert_eq!(legacy.download_source_policy, DownloadSourcePolicy::Auto);
    assert_eq!(legacy.custom_models_dir, None);

    // Corrupt JSON falls back gracefully instead of panicking or blocking launch.
    fs::write(&path, "{not valid json").unwrap();
    assert_eq!(
        UserPreferences::load_or_default(&path),
        UserPreferences::default()
    );

    // Out-of-range BPM is clamped cleanly.
    fs::write(&path, r#"{"bpm": 999.0}"#).unwrap();
    assert_eq!(UserPreferences::load_or_default(&path).bpm, 240.0);
}
