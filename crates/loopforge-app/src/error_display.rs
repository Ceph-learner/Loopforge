use loopforge_audio::AudioError;
use loopforge_dsp::DspError;
use loopforge_inference::InferenceError;
use loopforge_models::ModelError;
use loopforge_ui::Language;

/// Actionable, localized error payload rendered inside the GUI banner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalizedError {
    pub title_zh: String,
    pub title_en: String,
    pub detail_zh: String,
    pub detail_en: String,
}

impl LocalizedError {
    pub fn new(
        title_zh: impl Into<String>,
        title_en: impl Into<String>,
        detail_zh: impl Into<String>,
        detail_en: impl Into<String>,
    ) -> Self {
        Self {
            title_zh: title_zh.into(),
            title_en: title_en.into(),
            detail_zh: detail_zh.into(),
            detail_en: detail_en.into(),
        }
    }

    pub fn title(&self, lang: Language) -> &str {
        match lang {
            Language::ZhCn => &self.title_zh,
            Language::En => &self.title_en,
        }
    }

    pub fn detail(&self, lang: Language) -> &str {
        match lang {
            Language::ZhCn => &self.detail_zh,
            Language::En => &self.detail_en,
        }
    }
}

/// Collapse whitespace/newlines and cap length so low-level stack dumps never flood the UI.
pub fn sanitize_technical_detail(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    const MAX_CHARS: usize = 180;
    if collapsed.chars().count() <= MAX_CHARS {
        collapsed
    } else {
        let mut truncated: String = collapsed.chars().take(MAX_CHARS).collect();
        truncated.push('…');
        truncated
    }
}

pub fn format_audio_error(err: &AudioError) -> LocalizedError {
    match err {
        AudioError::FileNotFound { path } => LocalizedError::new(
            "找不到音频文件",
            "Audio file not found",
            format!("路径不存在：{path}。请确认文件未被移动或删除后重试。"),
            format!("File does not exist: {path}. Check that it has not been moved or deleted."),
        ),
        AudioError::UnsupportedFormat { format, detail } => {
            let short = sanitize_technical_detail(detail);
            LocalizedError::new(
                "不支持的音频格式",
                "Unsupported audio format",
                format!(
                    "当前格式 {format} 无法解码（{short}）。支持 WAV / MP3 / FLAC / OGG / AAC / ALAC / AIFF / MKV 音轨；不支持 WMA 或视频混流。"
                ),
                format!(
                    "Format {format} is unsupported ({short}). Supported: WAV, MP3, FLAC, OGG, AAC/M4A, ALAC, AIFF, MKV audio; WMA and video muxing are unsupported."
                ),
            )
        }
        AudioError::DecodeFailed { path, detail } => {
            let short = sanitize_technical_detail(detail);
            LocalizedError::new(
                "音频解码失败",
                "Audio decoding failed",
                format!("无法读取 {path}（{short}）。建议先转为 WAV 或 FLAC 后再导入。"),
                format!("Failed to decode {path} ({short}). Try re-exporting as WAV or FLAC."),
            )
        }
        AudioError::InvalidInput(msg) => {
            let short = sanitize_technical_detail(msg);
            LocalizedError::new(
                "音频参数无效",
                "Invalid audio parameters",
                format!("输入音频参数异常（{short}）。请确认采样率与声道数正常。"),
                format!("Invalid audio parameters ({short}). Check sample rate and channel count."),
            )
        }
        AudioError::ResampleFailed {
            from_hz,
            to_hz,
            detail,
        } => {
            let short = sanitize_technical_detail(detail);
            LocalizedError::new(
                "音频重采样失败",
                "Audio resampling failed",
                format!(
                    "从 {from_hz} Hz 转换至 {to_hz} Hz 失败（{short}）。请尝试导入更长或标准采样率的音频。"
                ),
                format!(
                    "Failed to resample from {from_hz} Hz to {to_hz} Hz ({short}). Try a longer clip or standard sample rate."
                ),
            )
        }
        AudioError::WavIo { path, detail } => {
            let short = sanitize_technical_detail(detail);
            LocalizedError::new(
                "WAV 文件读写失败",
                "WAV file I/O failed",
                format!("无法写入或读取 {path}（{short}）。请检查磁盘空间与目录写入权限。"),
                format!(
                    "Could not read or write {path} ({short}). Check free disk space and folder permissions."
                ),
            )
        }
        AudioError::CaptureFailed { detail } => {
            let short = sanitize_technical_detail(detail);
            LocalizedError::new(
                "音频捕获失败",
                "Audio capture failed",
                format!(
                    "捕获未能启动或已中断（{short}）。请确认目标进程正在播放声音，或改用系统默认环回重试。"
                ),
                format!(
                    "Capture could not start or stopped unexpectedly ({short}). Ensure the target process is playing audio or try system default loopback."
                ),
            )
        }
    }
}

pub fn format_inference_error(err: &InferenceError) -> LocalizedError {
    match err {
        InferenceError::RuntimeLibraryNotFound {
            expected_name,
            guidance,
            ..
        } => LocalizedError::new(
            "未检测到 ONNX Runtime 运行库",
            "ONNX Runtime library missing",
            format!(
                "未找到 {expected_name}。请将对应版本的动态库放在 Loopforge.exe 同级目录，或设置环境变量 ORT_DYLIB_PATH。"
            ),
            format!("Could not locate {expected_name}. {guidance}"),
        ),
        InferenceError::RuntimeInitFailed { path, detail } => {
            let short = sanitize_technical_detail(detail);
            LocalizedError::new(
                "ONNX Runtime 初始化失败",
                "ONNX Runtime initialization failed",
                format!(
                    "无法加载运行库 {path}（{short}）。请确认运行库与当前系统架构匹配，或重新解压发行包内的 onnxruntime.dll。"
                ),
                format!(
                    "Failed to initialize runtime at {path} ({short}). Verify platform architecture and reinstall the bundled onnxruntime.dll."
                ),
            )
        }
        InferenceError::ModelLoadFailed { path, detail } => {
            let short = sanitize_technical_detail(detail);
            LocalizedError::new(
                "模型加载失败",
                "Failed to load model",
                format!(
                    "无法加载模型文件 {path}（{short}）。请在“模型管理”中重新校验完整性，或重新下载/导入对应模型。"
                ),
                format!(
                    "Could not load model at {path} ({short}). Re-verify or re-import the model in Model Manager."
                ),
            )
        }
        InferenceError::ExecutionFailed { context, detail } => {
            let short = sanitize_technical_detail(detail);
            LocalizedError::new(
                "模型推理执行失败",
                "Model inference failed",
                format!(
                    "在执行“{context}”时出错（{short}）。请更换较短的标准音频重试；若持续失败，请在“模型管理”中核对模型与运行库版本。"
                ),
                format!(
                    "Inference failed during {context} ({short}). Retry with another clip, or verify the model and runtime library in Model Manager."
                ),
            )
        }
        InferenceError::InvalidShape {
            context,
            expected,
            actual,
        } => LocalizedError::new(
            "模型输出格式不匹配",
            "Unexpected model output shape",
            format!(
                "“{context}”的输出维度异常：预期 {expected}，实际 {actual}。请在“模型管理”中确认已导入正确的模型文件。"
            ),
            format!(
                "Unexpected tensor dimensions during {context}: expected {expected}, got {actual}. Verify the installed model file in Model Manager."
            ),
        ),
    }
}

pub fn format_model_error(err: &ModelError) -> LocalizedError {
    match err {
        ModelError::OfflineModeEnabled { model } => LocalizedError::new(
            "离线模式已阻止下载",
            "Download blocked by Offline Mode",
            format!(
                "已开启离线模式，无法自动下载“{model}”。可关闭离线模式后重试，或点击“手动导入本地文件...”。"
            ),
            format!(
                "Offline Mode blocked downloading '{model}'. Disable Offline Mode or use 'Import Local File...'."
            ),
        ),
        ModelError::ChecksumMismatch {
            model,
            expected,
            actual,
            ..
        } => {
            let exp_short = expected.chars().take(12).collect::<String>();
            let act_short = actual.chars().take(12).collect::<String>();
            LocalizedError::new(
                "模型校验失败",
                "Model checksum mismatch",
                format!(
                    "“{model}”的 SHA-256 不一致（预期 {exp_short}…，实际 {act_short}…）。文件可能已损坏或不是预期版本，未启用该文件。"
                ),
                format!(
                    "SHA-256 mismatch for '{model}' (expected {exp_short}…, got {act_short}…). The file is corrupted or does not match the expected model and was rejected."
                ),
            )
        }
        ModelError::NotFound { model, path } => LocalizedError::new(
            "模型尚未安装",
            "Model not installed",
            format!("未在 {path} 找到“{model}”。请先在“模型管理”中下载或手动导入。"),
            format!(
                "Model '{model}' was not found at {path}. Download or import it in Model Manager."
            ),
        ),
        ModelError::HashNotPinned { model } => LocalizedError::new(
            "模型校验信息未配置",
            "Model hash not pinned",
            format!("模型槽位“{model}”尚未固定 SHA-256，当前不可自动下载或直接启用。"),
            format!(
                "Model slot '{model}' does not have a pinned SHA-256 digest yet and cannot be installed."
            ),
        ),
        ModelError::DownloadFailed {
            model,
            detail,
            has_partial,
            ..
        } => {
            let short = sanitize_technical_detail(detail);
            if *has_partial {
                LocalizedError::new(
                    "模型下载中断",
                    "Model download interrupted",
                    format!(
                        "下载“{model}”中断（{short}）。已保留 .part 断点文件，恢复网络后点击下载可继续，也可点击“复制链接”用浏览器下载后手动导入。"
                    ),
                    format!(
                        "Downloading '{model}' was interrupted ({short}). A partial .part file was kept for resume, or use 'Copy URL' and 'Import Local File...'."
                    ),
                )
            } else {
                LocalizedError::new(
                    "模型下载失败",
                    "Model download failed",
                    format!(
                        "连接“{model}”失败（{short}）。请检查网络或 Windows 系统代理设置，也可切换下载源、点击“复制链接”用浏览器 / 网盘下载后点击“手动导入本地文件...”。"
                    ),
                    format!(
                        "Failed to connect for '{model}' ({short}). Check your network or system proxy settings, switch download source, or click 'Copy URL' to download via browser and use 'Import Local File...'."
                    ),
                )
            }
        }
        ModelError::DownloadPaused {
            model,
            downloaded_bytes,
        } => {
            let mb = *downloaded_bytes as f64 / (1024.0 * 1024.0);
            LocalizedError::new(
                "已暂停下载",
                "Download paused",
                format!(
                    "“{model}”已暂停并保留断点缓存（{mb:.1} MB）。点击“继续下载”可从断点续传，也可切换下载源。"
                ),
                format!(
                    "'{model}' paused with {mb:.1} MB saved in .part cache. Click Resume anytime to continue."
                ),
            )
        }
        ModelError::InvalidModelId(id) => LocalizedError::new(
            "未知的模型标识",
            "Unknown model identifier",
            format!("无法识别模型“{id}”。请检查输入或更新到最新版本。"),
            format!("Unrecognized model identifier '{id}'."),
        ),
        ModelError::NoDataDirectory => LocalizedError::new(
            "无法定位模型目录",
            "Cannot locate model directory",
            "无法获取当前用户的本地应用数据目录（如 %LOCALAPPDATA%）。请检查系统账户环境变量。",
            "Could not resolve the per-user local data directory for Loopforge.",
        ),
        ModelError::Io { path, detail } => {
            let short = sanitize_technical_detail(detail);
            LocalizedError::new(
                "模型目录读写失败",
                "Model storage I/O error",
                format!("访问 {path} 失败（{short}）。请检查磁盘空间和目录读写权限。"),
                format!("Failed accessing {path} ({short}). Check disk space and permissions."),
            )
        }
    }
}

pub fn format_dsp_error(err: &DspError) -> LocalizedError {
    match err {
        DspError::Audio(e) => format_audio_error(e),
        DspError::Inference(e) => format_inference_error(e),
        DspError::Model(e) => format_model_error(e),
        DspError::ModelNotInstalled { model, guidance } => {
            let short = sanitize_technical_detail(guidance);
            LocalizedError::new(
                "模型未安装",
                "Model not installed",
                format!(
                    "模型“{model}”尚未安装或未启用。请在“模型管理”中安装或切换回内置模型。（{short}）"
                ),
                format!("Model '{model}' is not installed. {short}"),
            )
        }
        DspError::EmptyAudio { task } => LocalizedError::new(
            "音频为空",
            "Empty audio buffer",
            format!("无法对空音频执行“{task}”。请先导入有效音频文件或完成一次捕获。"),
            format!(
                "Cannot run {task} on an empty audio buffer. Load or capture valid audio first."
            ),
        ),
        DspError::AudioTooShort {
            task,
            actual_ms,
            min_ms,
        } => LocalizedError::new(
            "音频过短",
            "Audio is too short",
            format!(
                "无法执行“{task}”：当前音频仅 {actual_ms:.1} ms，至少需要 {min_ms:.1} ms。请导入或捕获更长的片段。"
            ),
            format!(
                "Cannot run {task}: audio is {actual_ms:.1} ms, minimum required is {min_ms:.1} ms. Use a longer clip."
            ),
        ),
        DspError::InvalidInput(msg) => {
            let short = sanitize_technical_detail(msg);
            LocalizedError::new(
                "处理参数无效",
                "Invalid processing input",
                format!("输入不符合处理要求（{short}）。请检查音频或 BPM 设置后重试。"),
                format!("Invalid processing input ({short}). Check the audio or BPM setting."),
            )
        }
        DspError::MidiIo { path, detail } => {
            let short = sanitize_technical_detail(detail);
            LocalizedError::new(
                "MIDI 导出失败",
                "MIDI export failed",
                format!("无法写入 MIDI 文件 {path}（{short}）。请检查目录权限与磁盘空间。"),
                format!(
                    "Failed to write MIDI file {path} ({short}). Check folder permissions and disk space."
                ),
            )
        }
        DspError::ProcessingFailed(msg) => {
            let short = sanitize_technical_detail(msg);
            LocalizedError::new(
                "音频处理失败",
                "Audio processing failed",
                format!("处理过程中发生错误（{short}）。请更换音频片段或重新启动应用后再试。"),
                format!(
                    "Processing failed ({short}). Retry with a different clip or restart the app."
                ),
            )
        }
    }
}
