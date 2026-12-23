use loopforge_app::error_display::{
    format_dsp_error, format_inference_error, format_model_error, sanitize_technical_detail,
};
use loopforge_dsp::DspError;
use loopforge_inference::{InferenceError, format_tensor_shape};
use loopforge_models::ModelError;
use loopforge_ui::Language;

#[test]
fn shape_error_never_exposes_rust_debug_brackets_and_is_localized() {
    let err = InferenceError::invalid_shape(
        "drone-v2 key logits",
        "1 × 24",
        format_tensor_shape(&[1, 12]),
    );
    let formatted = format_inference_error(&err);
    assert!(formatted.detail(Language::ZhCn).contains("1 × 24"));
    assert!(formatted.detail(Language::ZhCn).contains("1 × 12"));
    assert!(!formatted.detail(Language::ZhCn).contains("[1, 12]"));
    assert!(formatted.detail(Language::ZhCn).contains("模型管理"));
    assert!(formatted.detail(Language::En).contains("Model Manager"));
}

#[test]
fn execution_and_dsp_short_audio_errors_are_actionable_and_sanitized() {
    let long_raw = format!("ort stack line 1\nort line 2  {}", "x".repeat(300));
    let sanitized = sanitize_technical_detail(&long_raw);
    assert!(!sanitized.contains('\n'));
    assert!(sanitized.ends_with('…'));

    let exec = format_inference_error(&InferenceError::execution_failed("ADTOF", &long_raw));
    assert!(exec.detail(Language::ZhCn).contains("模型管理"));
    assert!(!exec.detail(Language::ZhCn).contains('\n'));

    let short = format_dsp_error(&DspError::AudioTooShort {
        task: "drum transcription".to_string(),
        actual_ms: 1.2,
        min_ms: 46.4,
    });
    assert!(short.title(Language::ZhCn).contains("过短"));
    assert!(short.detail(Language::ZhCn).contains("46.4 ms"));
    assert!(short.detail(Language::En).contains("46.4 ms"));

    let mismatch = format_model_error(&ModelError::ChecksumMismatch {
        model: "adtof-drums".to_string(),
        path: "/tmp/a.onnx".to_string(),
        expected: "189ca3c2bc7339a5f0fdc0bb".to_string(),
        actual: "deadbeef0000111122223333".to_string(),
    });
    assert!(mismatch.detail(Language::ZhCn).contains("SHA-256"));
    assert!(mismatch.detail(Language::En).contains("SHA-256"));

    let no_partial = format_model_error(&ModelError::DownloadFailed {
        model: "mdx-net-2stem".to_string(),
        url: "https://example.invalid/model.onnx".to_string(),
        detail: "error sending request".to_string(),
        has_partial: false,
    });
    assert!(!no_partial.detail(Language::ZhCn).contains("已保留 .part"));
    assert!(no_partial.detail(Language::ZhCn).contains("代理"));
    assert!(no_partial.detail(Language::ZhCn).contains("复制链接"));
    assert!(no_partial.detail(Language::ZhCn).contains("手动导入"));

    let with_partial = format_model_error(&ModelError::DownloadFailed {
        model: "mdx-net-2stem".to_string(),
        url: "https://example.invalid/model.onnx".to_string(),
        detail: "transfer interrupted".to_string(),
        has_partial: true,
    });
    assert!(with_partial.detail(Language::ZhCn).contains("已保留 .part"));

    let paused = format_model_error(&ModelError::DownloadPaused {
        model: "htdemucs-6s".to_string(),
        downloaded_bytes: 29 * 1024 * 1024,
    });
    assert!(paused.title(Language::ZhCn).contains("暂停"));
    assert!(paused.detail(Language::ZhCn).contains("29.0 MB"));
    assert!(paused.title(Language::En).contains("paused"));
    assert!(paused.detail(Language::En).contains("29.0 MB"));
}
