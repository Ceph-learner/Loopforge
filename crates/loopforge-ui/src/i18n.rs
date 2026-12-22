use serde::{Deserialize, Serialize};

/// Supported UI display languages (Simplified Chinese is the default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    #[default]
    ZhCn,
    En,
}

impl Language {
    pub fn toggled(self) -> Self {
        match self {
            Self::ZhCn => Self::En,
            Self::En => Self::ZhCn,
        }
    }

    pub fn toggle_label(self) -> &'static str {
        match self {
            Self::ZhCn => "EN",
            Self::En => "中文",
        }
    }
}

/// Complete localized copy table for Loopforge UI controls.
#[derive(Debug, Clone, Copy)]
pub struct UiText {
    pub app_subtitle: &'static str,
    pub toggle_theme_tip: &'static str,
    /// Intentionally displays the *target* language name (`ZhCn` -> `"Switch to English"`,
    /// `En` -> `"切换为简体中文"`) so users recognize the switch even if they cannot read the
    /// currently active UI language.
    pub toggle_lang_tip: &'static str,
    pub models_btn: &'static str,
    pub offline_on: &'static str,
    pub offline_off: &'static str,
    pub offline_tip: &'static str,

    pub source_label: &'static str,
    pub src_offline_file: &'static str,
    pub src_default_loopback: &'static str,
    pub src_process_loopback: &'static str,
    pub src_simulated: &'static str,
    pub select_process: &'static str,
    pub refresh_process_tip: &'static str,
    pub import_audio_btn: &'static str,
    pub start_capture_btn: &'static str,
    pub stop_capture_btn: &'static str,

    pub waveform_title: &'static str,
    pub export_wav_btn: &'static str,
    pub no_audio_meta: &'static str,
    pub capturing_hint: &'static str,
    pub waveform_empty_hint: &'static str,

    pub key_title: &'static str,
    pub detect_key_btn: &'static str,
    pub model_label: &'static str,
    pub key_model_drone: &'static str,
    pub key_model_sheetsage: &'static str,
    pub relative_label: &'static str,
    pub confidence_prefix: &'static str,
    pub key_empty_hint: &'static str,

    pub stems_title: &'static str,
    pub stems_desc_2: &'static str,
    pub stems_desc_6: &'static str,
    pub sep_model_2stem: &'static str,
    pub sep_model_6stem: &'static str,
    pub sep_progress_prefix: &'static str,
    pub separate_stems_btn: &'static str,
    pub export_selected_wav_btn: &'static str,
    pub export_mixed_wav_btn: &'static str,
    pub stems_ready_badge: &'static str,

    pub midi_title: &'static str,
    pub tempo_label: &'static str,
    pub tempo_tip: &'static str,
    pub midi_desc: &'static str,
    pub transcribe_drums_btn: &'static str,
    pub export_drums_btn: &'static str,
    pub transcribe_bass_btn: &'static str,
    pub export_bass_btn: &'static str,
    pub hits_unit: &'static str,
    pub notes_unit: &'static str,

    pub modal_title: &'static str,
    pub modal_dir_prefix: &'static str,
    pub modal_hash_note: &'static str,
    pub lic_commercial_ok: &'static str,
    pub lic_non_commercial: &'static str,
    pub status_ready: &'static str,
    pub status_partial: &'static str,
    pub status_corrupted: &'static str,
    pub status_not_installed: &'static str,
    pub status_optional: &'static str,
    pub hash_pending: &'static str,
    pub import_local_btn: &'static str,
    pub download_btn: &'static str,
    pub download_disabled_offline: &'static str,
    pub download_disabled_unconfigured: &'static str,

    pub idle_local_only: &'static str,
    pub runtime_missing_label: &'static str,
}

pub fn text_for(lang: Language) -> UiText {
    match lang {
        Language::ZhCn => UiText {
            app_subtitle: "离线音频练习工作台",
            toggle_theme_tip: "切换深色 / 浅色主题",
            toggle_lang_tip: "Switch to English",
            models_btn: "模型管理",
            offline_on: "离线模式：开",
            offline_off: "离线模式：关",
            offline_tip: "开启后阻止一切自动下载请求，本地手动导入与 SHA-256 校验仍可正常使用",

            source_label: "音源",
            src_offline_file: "本地音频文件",
            src_default_loopback: "Windows 系统默认环回",
            src_process_loopback: "Windows 指定进程环回",
            src_simulated: "模拟正弦测试音",
            select_process: "选择进程...",
            refresh_process_tip: "刷新正在运行的进程列表",
            import_audio_btn: "导入音频文件...",
            start_capture_btn: "开始捕获",
            stop_capture_btn: "停止捕获",

            waveform_title: "音频与波形",
            export_wav_btn: "导出 WAV",
            no_audio_meta: "尚未加载音频（支持 WAV / MP3 / FLAC / OGG / AAC；不支持 WMA）",
            capturing_hint: "正在捕获实时音频...",
            waveform_empty_hint: "导入本地音频文件或点击“开始捕获”以预览波形",

            key_title: "调性与主音（练耳）",
            detect_key_btn: "检测调性",
            model_label: "模型",
            key_model_drone: "drone-v2（内置，MIT）",
            key_model_sheetsage: "SheetSage2-Refined（可选大模型升级，CC BY-NC 4.0）",
            relative_label: "关系调",
            confidence_prefix: "置信度",
            key_empty_hint: "加载音频后点击“检测调性”，识别主音、大小调、Camelot 编号与关系调。",

            stems_title: "AI 分轨（2 轨 / 6 轨）",
            stems_desc_2: "UVR-MDX-NET-Inst_HQ_3（约 6 秒分块重叠相加，仅导出 WAV）。",
            stems_desc_6: "htdemucs_6s（约 7.8 秒分段，含独立吉他/钢琴轨，内存峰值约 1.1 GB 且速度较慢）。",
            sep_model_2stem: "2 轨快速 · MDX-Net（人声 / 伴奏）",
            sep_model_6stem: "6 轨精细 · HT-Demucs（含吉他 / 钢琴，较慢）",
            sep_progress_prefix: "分段进度",
            separate_stems_btn: "开始分轨",
            export_selected_wav_btn: "导出所选 WAV",
            export_mixed_wav_btn: "合并导出伴奏 WAV",
            stems_ready_badge: "分轨已完成",

            midi_title: "鼓组与贝斯转 MIDI",
            tempo_label: "速度",
            tempo_tip: "左右拖动或双击输入目标曲速（40–240 BPM），用于生成 MIDI 速度事件",
            midi_desc: "鼓组：ADTOF 5 分类（CC BY-NC-SA 4.0 非商用） · 贝斯：纯 Rust pYIN + Viterbi",
            transcribe_drums_btn: "转写鼓组",
            export_drums_btn: "导出鼓组 .mid",
            transcribe_bass_btn: "转写贝斯",
            export_bass_btn: "导出贝斯 .mid",
            hits_unit: "次敲击",
            notes_unit: "个音符",

            modal_title: "模型管理",
            modal_dir_prefix: "固定存储目录：",
            modal_hash_note: "所有模型仅以 SHA-256 校验值为准，不限制来源渠道；可自动断点续传下载或手动导入本地文件。",
            lic_commercial_ok: "允许商用",
            lic_non_commercial: "仅限非商用",
            status_ready: "已校验就绪",
            status_partial: "断点缓存 (.part)",
            status_corrupted: "校验失败",
            status_not_installed: "未安装",
            status_optional: "可选升级槽位",
            hash_pending: "SHA-256：待固定",
            import_local_btn: "手动导入本地文件...",
            download_btn: "下载",
            download_disabled_offline: "离线模式已开启，已阻止自动下载",
            download_disabled_unconfigured: "该槽位暂未配置自动下载地址，请使用手动导入",

            idle_local_only: "空闲 · 纯本地运行",
            runtime_missing_label: "ONNX Runtime：未检测到",
        },
        Language::En => UiText {
            app_subtitle: "Practice Audio Studio",
            toggle_theme_tip: "Toggle Dark / Light theme",
            toggle_lang_tip: "切换为简体中文",
            models_btn: "Models",
            offline_on: "Offline: ON",
            offline_off: "Offline: OFF",
            offline_tip: "Block all outbound model downloads while keeping local import active",

            source_label: "Source",
            src_offline_file: "Local Audio File",
            src_default_loopback: "Windows Default Loopback",
            src_process_loopback: "Windows Process Loopback",
            src_simulated: "Simulated Sine Tone",
            select_process: "Select process...",
            refresh_process_tip: "Refresh running processes",
            import_audio_btn: "Import Audio File...",
            start_capture_btn: "Start Capture",
            stop_capture_btn: "Stop Capture",

            waveform_title: "Audio & Waveform",
            export_wav_btn: "Export WAV",
            no_audio_meta: "No audio loaded yet (WAV, MP3, FLAC, OGG, AAC supported; WMA unsupported)",
            capturing_hint: "Capturing live audio...",
            waveform_empty_hint: "Import an audio file or start capture to preview waveform",

            key_title: "Key & Tonic",
            detect_key_btn: "Detect Key",
            model_label: "Model",
            key_model_drone: "drone-v2 (Built-in, MIT)",
            key_model_sheetsage: "SheetSage2-Refined (Optional Upgrade, CC BY-NC 4.0)",
            relative_label: "Relative",
            confidence_prefix: "Score",
            key_empty_hint: "Load audio and click Detect Key to identify the tonic and relative major/minor.",

            stems_title: "AI Stem Separation (2 / 6 Stems)",
            stems_desc_2: "UVR-MDX-NET-Inst_HQ_3 (~6 s chunked overlap-add, WAV export only).",
            stems_desc_6: "htdemucs_6s (~7.8 s segments, isolates guitar & piano; ~1.1 GB peak RAM, slower).",
            sep_model_2stem: "2-Stem Fast · MDX-Net (Vocals / Instrumental)",
            sep_model_6stem: "6-Stem Detailed · HT-Demucs (Guitar / Piano, slower)",
            sep_progress_prefix: "Chunk",
            separate_stems_btn: "Separate Stems",
            export_selected_wav_btn: "Export Selected WAV",
            export_mixed_wav_btn: "Export Combined Mix WAV",
            stems_ready_badge: "Stems Ready",

            midi_title: "Drums & Bass MIDI",
            tempo_label: "Tempo",
            tempo_tip: "Drag horizontally or double-click to edit tempo (40–240 BPM) for exported MIDI",
            midi_desc: "Drums: ADTOF 5-class (CC BY-NC-SA 4.0) · Bass: pure-Rust pYIN + Viterbi",
            transcribe_drums_btn: "Transcribe Drums",
            export_drums_btn: "Export Drums .mid",
            transcribe_bass_btn: "Transcribe Bass",
            export_bass_btn: "Export Bass .mid",
            hits_unit: "hits",
            notes_unit: "notes",

            modal_title: "Model Manager",
            modal_dir_prefix: "Fixed storage directory: ",
            modal_hash_note: "All models are validated strictly by SHA-256 regardless of download source or manual file import.",
            lic_commercial_ok: "Commercial OK",
            lic_non_commercial: "Non-Commercial",
            status_ready: "Verified Ready",
            status_partial: "Partial (.part saved)",
            status_corrupted: "Checksum Failed",
            status_not_installed: "Not Installed",
            status_optional: "Optional Slot",
            hash_pending: "SHA-256: pending checkpoint pin",
            import_local_btn: "Import Local File...",
            download_btn: "Download",
            download_disabled_offline: "Offline Mode is enabled",
            download_disabled_unconfigured: "No automatic download URL configured yet",

            idle_local_only: "Idle · Local Only",
            runtime_missing_label: "ONNX Runtime: missing",
        },
    }
}
