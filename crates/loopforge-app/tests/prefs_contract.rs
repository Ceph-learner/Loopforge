use std::fs;

use loopforge_app::prefs::UserPreferences;
use loopforge_dsp::{KeyDetectorKind, SeparationModelKind};
use loopforge_ui::{Language, ThemeMode};

#[test]
fn user_preferences_roundtrip_and_corrupt_json_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let path = UserPreferences::path_for_models_dir(&dir.path().join("models"));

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
    };
    custom.save_atomic(&path).unwrap();
    assert_eq!(UserPreferences::load_or_default(&path), custom);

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
