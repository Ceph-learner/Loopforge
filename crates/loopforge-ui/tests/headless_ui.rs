use loopforge_dsp::{KeyDetectionResult, KeyDetectorKind, Mode, MusicalKey, Tonic};
use loopforge_ui::{ActionBanner, BannerKind, LoopforgeUiState, ThemeMode, render_root};

#[test]
fn headless_egui_renders_dark_and_light_themes_and_modal_without_panic() {
    let ctx = egui::Context::default();
    egui_extras::install_image_loaders(&ctx);

    let mut state = LoopforgeUiState {
        theme: ThemeMode::Dark,
        audio_label: Some("demo_track.wav".to_string()),
        sample_rate: Some(44_100),
        channels: Some(2),
        duration_secs: 12.5,
        waveform_peaks: vec![(-0.4, 0.5), (-0.7, 0.8), (-0.2, 0.3)],
        key_detector_kind: KeyDetectorKind::DroneV2,
        key_result: Some(KeyDetectionResult {
            primary: MusicalKey {
                tonic: Tonic::A,
                mode: Mode::Minor,
            },
            confidence: 0.82,
            top_candidates: vec![
                (
                    MusicalKey {
                        tonic: Tonic::A,
                        mode: Mode::Minor,
                    },
                    0.82,
                ),
                (
                    MusicalKey {
                        tonic: Tonic::C,
                        mode: Mode::Major,
                    },
                    0.12,
                ),
            ],
            model_id: "drone-v2".to_string(),
            elapsed_ms: 48.0,
        }),
        show_model_manager: true,
        banner: Some(ActionBanner {
            kind: BannerKind::Warning,
            title: "ONNX Runtime not found".to_string(),
            detail: "Set ORT_DYLIB_PATH or place onnxruntime.dll beside the executable."
                .to_string(),
        }),
        ..Default::default()
    };

    // Dark theme pass
    let input = egui::RawInput::default();
    let mut dark_out = ctx.run_ui(input.clone(), |ui| {
        let cmds = render_root(ui, &mut state);
        assert!(cmds.is_empty());
    });
    dark_out.textures_delta.clear();
    assert_eq!(state.applied_theme, Some(ThemeMode::Dark));

    // Light theme pass
    state.theme = ThemeMode::Light;
    let mut light_out = ctx.run_ui(input, |ui| {
        let cmds = render_root(ui, &mut state);
        assert!(cmds.is_empty());
    });
    light_out.textures_delta.clear();
    assert_eq!(state.applied_theme, Some(ThemeMode::Light));
}
