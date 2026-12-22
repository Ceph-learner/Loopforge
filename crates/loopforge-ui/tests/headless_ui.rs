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
        // 2-stem mode
        state.separation_model = loopforge_dsp::SeparationModelKind::MdxNet2Stem;
        state.last_stem_kinds = state.separation_model.stem_kinds().to_vec();
        state.export_selected = state.last_stem_kinds.iter().copied().collect();
        state.separation_progress = None;
        let mut out = ctx.run_ui(input.clone(), |ui| {
            let cmds = render_root(ui, &mut state);
            assert!(cmds.is_empty());
        });
        out.textures_delta.clear();
        assert_eq!(state.applied_theme, Some(theme));

        // 6-stem mode with active chunk progress bar
        state.separation_model = loopforge_dsp::SeparationModelKind::HtDemucs6s;
        state.last_stem_kinds = state.separation_model.stem_kinds().to_vec();
        state.export_selected = state.last_stem_kinds.iter().copied().collect();
        state.separation_progress = Some((2, 4));
        state.has_stems = true;
        let mut out = ctx.run_ui(input.clone(), |ui| {
            let cmds = render_root(ui, &mut state);
            assert!(cmds.is_empty());
        });
        out.textures_delta.clear();

        // Active process-loopback capture with search query and downloading model modal banner
        state.source_mode = loopforge_ui::SourceMode::ProcessLoopback;
        state.processes = vec![loopforge_audio::AudioProcessInfo {
            pid: 8042,
            name: "QQMusic.exe".to_string(),
            has_audio_session: true,
            is_active_audio: true,
            child_count: 3,
            is_system: false,
        }];
        state.process_search = "qq".to_string();
        state.is_capturing = true;
        state.capture_wall_secs = 12.4;
        state.capture_sample_rate = 48_000;
        state.capture_peaks_live = vec![(-0.2, 0.2), (-0.5, 0.5), (0.0, 0.0)];
        state.model_modal_banner = Some(ActionBanner {
            kind: BannerKind::Info,
            title: "Info".to_string(),
            detail: "Modal status message".to_string(),
        });
        if let Some(row) = state.model_rows.get_mut(1) {
            row.is_downloading = true;
            row.active_progress = Some(loopforge_models::DownloadProgress {
                downloaded_bytes: 12 * 1024 * 1024,
                total_bytes: Some(64 * 1024 * 1024),
            });
        }
        let mut out = ctx.run_ui(input.clone(), |ui| {
            let cmds = render_root(ui, &mut state);
            assert!(cmds.is_empty());
        });
        out.textures_delta.clear();
        state.is_capturing = false;
        state.source_mode = loopforge_ui::SourceMode::OfflineFile;
        state.model_modal_banner = None;
        if let Some(row) = state.model_rows.get_mut(1) {
            row.is_downloading = false;
            row.active_progress = None;
        }
    }
}

#[test]
fn icon_svg_assets_use_white_stroke_for_multiplicative_tinting() {
    let icons_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons");
    let mut count = 0_usize;
    for entry in std::fs::read_dir(&icons_dir).expect("read assets/icons") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("svg") {
            continue;
        }
        let svg = std::fs::read_to_string(&path).expect("read svg");
        assert!(
            svg.contains("stroke=\"#FFFFFF\""),
            "{} must use stroke=\"#FFFFFF\" so egui multiplicative tint works",
            path.display()
        );
        assert!(
            !svg.contains("stroke=\"currentColor\""),
            "{} must not use stroke=\"currentColor\" (resvg rasterizes it to black)",
            path.display()
        );
        count += 1;
    }
    assert_eq!(count, 11, "expected all 11 Lucide SVG icons");
}

#[test]
fn button_styles_differentiate_disabled_state_and_keep_dark_icon_contrast() {
    use loopforge_ui::DesignTokens;
    use loopforge_ui::widgets::{icon_button_style, primary_button_style, secondary_button_style};

    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let t = DesignTokens::for_mode(mode);
        let sec_on = secondary_button_style(&t, true);
        let sec_off = secondary_button_style(&t, false);
        assert_ne!(sec_on.fill, sec_off.fill);
        assert_ne!(sec_on.stroke, sec_off.stroke);
        assert_ne!(sec_on.fg, sec_off.fg);

        let pri_on = primary_button_style(&t, true);
        let pri_off = primary_button_style(&t, false);
        assert_ne!(pri_on.fill, pri_off.fill);
        assert_ne!(pri_on.fg, pri_off.fg);

        let icon_on = icon_button_style(&t, true);
        let icon_off = icon_button_style(&t, false);
        assert_ne!(icon_on.fg, icon_off.fg);
        assert_ne!(icon_on.fill, t.bg_panel);
    }
}
