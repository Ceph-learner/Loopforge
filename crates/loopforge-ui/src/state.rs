use std::collections::HashSet;
use std::path::PathBuf;

use loopforge_audio::AudioProcessInfo;
use loopforge_dsp::{KeyDetectionResult, KeyDetectorKind, SeparationModelKind, StemKind};
use loopforge_models::{
    DownloadProgress, DownloadSourcePolicy, ModelId, ModelStatus, all_model_specs,
};

use crate::i18n::Language;
use crate::theme::ThemeMode;

/// Active audio input source selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SourceMode {
    #[default]
    OfflineFile,
    SystemDefaultLoopback,
    ProcessLoopback,
    SimulatedTestTone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
pub struct ActionBanner {
    pub kind: BannerKind,
    pub title: String,
    pub detail: String,
}

/// UI snapshot of one registered model slot.
#[derive(Debug, Clone)]
pub struct ModelRowState {
    pub id: ModelId,
    pub display_name: String,
    pub role: String,
    pub license_name: String,
    pub commercial_use_allowed: bool,
    pub expected_sha256_prefix: Option<String>,
    pub has_download_url: bool,
    pub has_multiple_sources: bool,
    pub download_url: Option<String>,
    pub is_downloading: bool,
    pub status: ModelStatus,
    pub active_progress: Option<DownloadProgress>,
}

/// Pure UI state owned by the presentation layer and driven cleanly by background events.
#[derive(Debug, Clone)]
pub struct LoopforgeUiState {
    pub language: Language,
    pub theme: ThemeMode,
    pub applied_theme: Option<ThemeMode>,
    pub offline_mode: bool,
    pub source_mode: SourceMode,
    pub processes: Vec<AudioProcessInfo>,
    pub process_search: String,
    pub show_system_processes: bool,
    pub selected_pid: Option<u32>,
    pub is_capturing: bool,
    pub live_peak: f32,
    pub capture_wall_secs: f32,
    pub capture_audio_secs: f32,
    pub capture_sample_rate: u32,
    pub capture_peaks_live: Vec<(f32, f32)>,
    pub capture_max_peak: f32,
    pub busy_label: Option<String>,

    // Loaded audio metadata & waveform envelope
    pub audio_label: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    pub duration_secs: f32,
    pub audio_peak: f32,
    pub waveform_peaks: Vec<(f32, f32)>,

    // Key detection
    pub key_detector_kind: KeyDetectorKind,
    pub key_result: Option<KeyDetectionResult>,

    // Stem separation (2-stem MDX-Net or 6-stem HT-Demucs)
    pub separation_model: SeparationModelKind,
    pub last_stem_kinds: Vec<StemKind>,
    pub export_selected: HashSet<StemKind>,
    pub separation_progress: Option<(usize, usize)>,
    pub has_stems: bool,

    // Drums & bass MIDI
    pub bpm: f32,
    pub drum_hit_count: Option<usize>,
    pub bass_note_count: Option<usize>,

    // Model manager window
    pub models_dir: PathBuf,
    pub using_custom_models_dir: bool,
    pub download_source_policy: DownloadSourcePolicy,
    pub show_model_manager: bool,
    pub model_modal_banner: Option<ActionBanner>,
    pub model_rows: Vec<ModelRowState>,

    // Runtime diagnostics
    pub runtime_available: bool,
    pub runtime_summary: String,
    pub banner: Option<ActionBanner>,
}

impl Default for LoopforgeUiState {
    fn default() -> Self {
        let model_rows = all_model_specs()
            .iter()
            .map(|spec| ModelRowState {
                id: spec.id,
                display_name: spec.display_name.to_string(),
                role: spec.role.to_string(),
                license_name: spec.license.name.to_string(),
                commercial_use_allowed: spec.license.commercial_use_allowed,
                expected_sha256_prefix: match spec.hash_policy {
                    loopforge_models::HashPolicy::VerifiedSha256(h) => Some(h[..12].to_string()),
                    loopforge_models::HashPolicy::PendingVerification => None,
                },
                has_download_url: !spec.default_urls.is_empty() || !spec.mirror_urls.is_empty(),
                has_multiple_sources: spec.has_multiple_sources(),
                download_url: spec.default_urls.first().map(|u| (*u).to_string()),
                is_downloading: false,
                status: ModelStatus::NotInstalled,
                active_progress: None,
            })
            .collect();

        Self {
            language: Language::ZhCn,
            theme: ThemeMode::Dark,
            applied_theme: None,
            offline_mode: false,
            source_mode: SourceMode::OfflineFile,
            processes: Vec::new(),
            process_search: String::new(),
            show_system_processes: false,
            selected_pid: None,
            is_capturing: false,
            live_peak: 0.0,
            capture_wall_secs: 0.0,
            capture_audio_secs: 0.0,
            capture_sample_rate: 48_000,
            capture_peaks_live: Vec::new(),
            capture_max_peak: 0.0,
            busy_label: None,
            audio_label: None,
            sample_rate: None,
            channels: None,
            duration_secs: 0.0,
            audio_peak: 0.0,
            waveform_peaks: Vec::new(),
            key_detector_kind: KeyDetectorKind::DroneV2,
            key_result: None,
            separation_model: SeparationModelKind::MdxNet2Stem,
            last_stem_kinds: SeparationModelKind::MdxNet2Stem.stem_kinds().to_vec(),
            export_selected: SeparationModelKind::MdxNet2Stem
                .stem_kinds()
                .iter()
                .copied()
                .collect(),
            separation_progress: None,
            has_stems: false,
            bpm: 120.0,
            drum_hit_count: None,
            bass_note_count: None,
            models_dir: PathBuf::from("<unresolved>"),
            using_custom_models_dir: false,
            download_source_policy: DownloadSourcePolicy::Auto,
            show_model_manager: false,
            model_modal_banner: None,
            model_rows,
            runtime_available: false,
            runtime_summary: "ONNX Runtime not checked yet".to_string(),
            banner: None,
        }
    }
}

/// Commands emitted by the pure `egui` view layer to the desktop application controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiCommand {
    ToggleLanguage,
    ToggleTheme,
    ToggleOfflineMode,
    OpenModelManager,
    RefreshProcesses,
    OpenAudioFile,
    StartCapture,
    StopCapture,
    ExportRawWav,
    RunKeyDetection,
    SelectSeparationModel(SeparationModelKind),
    RunStemSeparation,
    ExportSelectedStems,
    ExportMixedStems,
    RunDrumTranscription,
    ExportDrumsMidi,
    RunBassTranscription,
    ExportBassMidi,
    DownloadModel(ModelId),
    PauseModelDownload(ModelId),
    SwitchModelSource(ModelId),
    SetDownloadSourcePolicy(DownloadSourcePolicy),
    OpenModelsDir,
    ChangeModelsDir,
    ResetModelsDir,
    ImportModelFile(ModelId),
    DismissBanner,
    DismissModelBanner,
}
