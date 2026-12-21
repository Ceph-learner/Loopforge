use loopforge_dsp::{KeyDetectionResult, KeyDetectorKind, Mode, MusicalKey, Tonic};
use loopforge_ui::{ActionBanner, BannerKind, Language, LoopforgeUiState, ThemeMode, render_root};

#[test]
fn headless_egui_renders_bilingual_dark_and_light_themes_without_panic() {
    let ctx = egui::Context::default();
    egui_extras::install_image_loaders(&ctx);

    let mut state = LoopforgeUiState {
        language: Language::ZhCn,
        theme: ThemeMode::Dark,
        audio_label: Some("demo_track.wav".to_string()),
        sample_rate: Some(44_100),
        channels: Some(2),
        duration_secs: 12.5,
        waveform_peaks: vec![(-0.4, 0.5), (-0.7, 0.8), (-0.2, 0.3)],
        key_detector_kind: KeyDetectorKind::DroneV2,
        key_result: Some(KeyDetectionResult {
            primary: MusicalKey {
                tonic: Tonic::FSharp,
                mode: Mode::Minor,
            },
            confidence: 0.82,
            top_candidates: vec![
                (
                    MusicalKey {
                        tonic: Tonic::FSharp,
                        mode: Mode::Minor,
                    },
                    0.82,
                ),
                (
                    MusicalKey {
                        tonic: Tonic::A,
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
            title: "未检测到 ONNX Runtime".to_string(),
            detail: "请将 onnxruntime.dll 放在程序同级目录或设置 ORT_DYLIB_PATH。".to_string(),
        }),
        ..Default::default()
    };

    let input = egui::RawInput::default();
    for (lang, theme) in [
        (Language::ZhCn, ThemeMode::Dark),
        (Language::ZhCn, ThemeMode::Light),
        (Language::En, ThemeMode::Dark),
        (Language::En, ThemeMode::Light),
    ] {
        state.language = lang;
        state.theme = theme;
        let mut out = ctx.run_ui(input.clone(), |ui| {
            let cmds = render_root(ui, &mut state);
            assert!(cmds.is_empty());
        });
        out.textures_delta.clear();
        assert_eq!(state.applied_theme, Some(theme));
    }
}
