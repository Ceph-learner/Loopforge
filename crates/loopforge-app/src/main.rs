#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use loopforge_app::cli;
use loopforge_app::error_display::{format_audio_error, format_dsp_error};
use loopforge_app::prefs::UserPreferences;
use loopforge_app::worker::{AppWorker, DownloadEvent, DownloadWorker, WorkerEvent, WorkerJob};
use loopforge_audio::{
    AudioBuffer, CaptureHandle, CaptureTarget, list_capturable_processes, write_wav_f32,
};
use loopforge_dsp::{
    BassNote, DrumHit, SeparatedStems, SeparationModelKind, write_bass_midi, write_drums_midi,
};
use loopforge_inference::probe_runtime;
use loopforge_models::{
    DownloadProgress, ModelStatus, ModelStore, migrate_legacy_appdata_data,
    resolve_default_data_dir, resolve_default_export_dir,
};
use loopforge_ui::{
    ActionBanner, BannerKind, Language, LoopforgeUiState, SourceMode, UiCommand,
    load_system_cjk_fonts, model_manager_viewport_id, render_root,
};

const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/brand/loopforge_256.png");
const LIVE_WAVEFORM_MAX_POINTS: usize = 140;
const LIVE_WAVEFORM_SAMPLE_INTERVAL: Duration = Duration::from_millis(100);

struct LoopforgeApp {
    ui: LoopforgeUiState,
    store: ModelStore,
    default_data_dir: PathBuf,
    custom_models_dir: Option<PathBuf>,
    prefs_path: PathBuf,
    worker: AppWorker,
    downloader: DownloadWorker,
    capture: Option<CaptureHandle>,
    last_live_waveform_push: Instant,
    current_audio_path: Option<PathBuf>,
    current_audio: Option<AudioBuffer>,
    separated_stems: Option<SeparatedStems>,
    drum_hits: Vec<DrumHit>,
    bass_notes: Vec<BassNote>,
}

impl LoopforgeApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        load_system_cjk_fonts(&cc.egui_ctx);

        let default_data_dir =
            resolve_default_data_dir().expect("failed to resolve Loopforge data directory");
        let migration = migrate_legacy_appdata_data(&default_data_dir);

        let prefs_path = UserPreferences::path_for_data_dir(&default_data_dir);
        let prefs = UserPreferences::load_or_default(&prefs_path);

        let (mut store, custom_models_dir) = if let Some(custom) = prefs.custom_models_dir.clone() {
            match ModelStore::with_root(custom.clone()) {
                Ok(s) => (s, Some(custom)),
                Err(err) => {
                    tracing::warn!(
                        "Could not open custom models dir {:?}: {err}; falling back to default",
                        custom
                    );
                    (
                        ModelStore::with_root(default_data_dir.join("models"))
                            .expect("failed to initialize default Loopforge model store"),
                        None,
                    )
                }
            }
        } else {
            (
                ModelStore::with_root(default_data_dir.join("models"))
                    .expect("failed to initialize Loopforge model store"),
                None,
            )
        };
        cli::ensure_bundled_models(&store);
        store.set_offline_mode(prefs.offline_mode);

        let initial_stems = prefs.separation_model.stem_kinds().to_vec();
        let mut ui = LoopforgeUiState {
            language: prefs.language,
            theme: prefs.theme,
            offline_mode: prefs.offline_mode,
            download_source_policy: prefs.download_source_policy,
            key_detector_kind: prefs.key_detector_kind,
            separation_model: prefs.separation_model,
            export_selected: initial_stems.iter().copied().collect(),
            last_stem_kinds: initial_stems,
            bpm: prefs.bpm,
            models_dir: store.root().to_path_buf(),
            using_custom_models_dir: custom_models_dir.is_some(),
            ..Default::default()
        };
        for row in &mut ui.model_rows {
            row.status = store.status(row.id);
        }

        let probe = probe_runtime(None, Some(store.root()));
        ui.runtime_available = probe.runtime_library_path.is_some();
        ui.runtime_summary = if let Some(path) = probe.runtime_library_path {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("onnxruntime");
            format!("ONNX Runtime: {name}")
        } else if ui.language == Language::ZhCn {
            "ONNX Runtime：未检测到".to_string()
        } else {
            "ONNX Runtime: missing".to_string()
        };
        if let Some(guidance) = probe.guidance {
            ui.banner = Some(ActionBanner {
                kind: BannerKind::Warning,
                title: pick_lang(
                    ui.language,
                    "未检测到 ONNX Runtime 动态库",
                    "ONNX Runtime library missing",
                )
                .to_string(),
                detail: if ui.language == Language::ZhCn {
                    "请将对应平台的 onnxruntime 动态库放在 Loopforge.exe 同级目录，或设置环境变量 ORT_DYLIB_PATH。".to_string()
                } else {
                    guidance
                },
            });
        } else if migration.moved_models > 0 || migration.removed_duplicates > 0 {
            ui.banner = Some(ActionBanner {
                kind: BannerKind::Info,
                title: pick_lang(
                    ui.language,
                    "已迁移旧版模型文件",
                    "Migrated legacy model files",
                )
                .to_string(),
                detail: if ui.language == Language::ZhCn {
                    format!(
                        "已将原系统盘目录中的 {} 个模型/缓存迁入 {}（清理重复 {} 个）。",
                        migration.moved_models,
                        store.root().display(),
                        migration.removed_duplicates
                    )
                } else {
                    format!(
                        "Moved {} legacy model/cache files to {} (cleaned {} duplicates).",
                        migration.moved_models,
                        store.root().display(),
                        migration.removed_duplicates
                    )
                },
            });
        }

        let worker = AppWorker::spawn(store.clone());
        let downloader = DownloadWorker::spawn(store.clone());
        Self {
            ui,
            store,
            default_data_dir,
            custom_models_dir,
            prefs_path,
            worker,
            downloader,
            capture: None,
            last_live_waveform_push: Instant::now(),
            current_audio_path: None,
            current_audio: None,
            separated_stems: None,
            drum_hits: Vec::new(),
            bass_notes: Vec::new(),
        }
    }

    fn save_prefs(&self) {
        let prefs = UserPreferences {
            theme: self.ui.theme,
            language: self.ui.language,
            offline_mode: self.ui.offline_mode,
            key_detector_kind: self.ui.key_detector_kind,
            separation_model: self.ui.separation_model,
            bpm: self.ui.bpm,
            download_source_policy: self.ui.download_source_policy,
            custom_models_dir: self.custom_models_dir.clone(),
        };
        if let Err(err) = prefs.save_atomic(&self.prefs_path) {
            tracing::warn!("Could not save preferences to {:?}: {err}", self.prefs_path);
        }
    }

    fn default_export_dir(&self) -> PathBuf {
        let dir =
            resolve_default_export_dir(self.current_audio_path.as_deref(), &self.default_data_dir);
        if self.current_audio_path.is_none() {
            let _ = std::fs::create_dir_all(&dir);
        }
        dir
    }

    fn refresh_model_statuses(&mut self) {
        for row in &mut self.ui.model_rows {
            row.status = self.store.status(row.id);
        }
    }

    fn apply_models_dir(&mut self, next_dir: PathBuf, custom: Option<PathBuf>) {
        match ModelStore::with_root(next_dir.clone()) {
            Ok(mut new_store) => {
                new_store.set_offline_mode(self.ui.offline_mode);
                cli::ensure_bundled_models(&new_store);
                self.store = new_store.clone();
                self.custom_models_dir = custom;
                self.ui.models_dir = new_store.root().to_path_buf();
                self.ui.using_custom_models_dir = self.custom_models_dir.is_some();
                self.downloader.update_store(new_store.clone());
                let _ = self.worker.submit(WorkerJob::UpdateModelStore(new_store));
                self.refresh_model_statuses();
                self.save_prefs();
                self.ui.model_modal_banner = Some(ActionBanner {
                    kind: BannerKind::Success,
                    title: pick_lang(
                        self.ui.language,
                        "已切换模型目录",
                        "Model storage folder updated",
                    )
                    .to_string(),
                    detail: self.ui.models_dir.display().to_string(),
                });
            }
            Err(err) => {
                self.ui.model_modal_banner = Some(ActionBanner {
                    kind: BannerKind::Error,
                    title: pick_lang(
                        self.ui.language,
                        "无法使用该目录",
                        "Cannot use selected folder",
                    )
                    .to_string(),
                    detail: err.to_string(),
                });
            }
        }
    }

    fn set_audio(&mut self, label: String, source_path: Option<PathBuf>, audio: AudioBuffer) {
        self.current_audio_path = source_path;
        self.ui.audio_label = Some(label);
        self.ui.sample_rate = Some(audio.sample_rate);
        self.ui.channels = Some(audio.channels);
        self.ui.duration_secs = audio.duration_secs();
        self.ui.waveform_peaks = audio.waveform_peaks(LIVE_WAVEFORM_MAX_POINTS);
        let peak = audio.peak_rms_levels().0;
        self.ui.audio_peak = peak;
        self.ui.live_peak = peak;
        self.ui.key_result = None;
        self.ui.has_stems = false;
        self.ui.separation_progress = None;
        self.ui.drum_hit_count = None;
        self.ui.bass_note_count = None;
        self.separated_stems = None;
        self.drum_hits.clear();
        self.bass_notes.clear();
        self.current_audio = Some(audio);
    }

    fn poll_worker(&mut self) {
        while let Some(evt) = self.worker.try_recv() {
            match evt {
                WorkerEvent::AudioLoaded {
                    label,
                    source_path,
                    audio,
                } => {
                    self.ui.busy_label = None;
                    self.set_audio(label, Some(source_path), audio);
                }
                WorkerEvent::KeyDetected(res) => {
                    self.ui.busy_label = None;
                    self.ui.key_result = Some(res);
                }
                WorkerEvent::SeparationProgress {
                    model,
                    completed_chunks,
                    total_chunks,
                } => {
                    self.ui.separation_progress = Some((completed_chunks, total_chunks));
                    let name = match model {
                        SeparationModelKind::MdxNet2Stem => {
                            pick_lang(self.ui.language, "2 轨分轨", "2-stem separation")
                        }
                        SeparationModelKind::HtDemucs6s => {
                            pick_lang(self.ui.language, "6 轨分轨", "6-stem separation")
                        }
                    };
                    self.ui.busy_label =
                        Some(format!("{name} ({completed_chunks}/{total_chunks})"));
                }
                WorkerEvent::StemsSeparated(stems) => {
                    let kinds = stems.kinds();
                    let count = kinds.len();
                    self.ui.busy_label = None;
                    self.ui.separation_progress = None;
                    self.ui.has_stems = true;
                    self.ui.last_stem_kinds = kinds.clone();
                    self.ui.export_selected = kinds.into_iter().collect();
                    self.separated_stems = Some(stems);
                    self.ui.banner = Some(ActionBanner {
                        kind: BannerKind::Success,
                        title: if self.ui.language == Language::ZhCn {
                            format!("{count} 轨分轨完成")
                        } else {
                            format!("{count}-stem separation complete")
                        },
                        detail: pick_lang(
                            self.ui.language,
                            "已生成音轨，可勾选后导出单轨 WAV，或合并导出为一条伴奏 WAV。",
                            "Stems are ready. Export checked stems individually or combine them into a single backing WAV.",
                        )
                        .to_string(),
                    });
                }
                WorkerEvent::DrumsTranscribed(hits) => {
                    self.ui.busy_label = None;
                    self.ui.drum_hit_count = Some(hits.len());
                    self.drum_hits = hits;
                }
                WorkerEvent::BassTranscribed(notes) => {
                    self.ui.busy_label = None;
                    self.ui.bass_note_count = Some(notes.len());
                    self.bass_notes = notes;
                }
                WorkerEvent::Error(err) => {
                    self.ui.busy_label = None;
                    self.ui.separation_progress = None;
                    self.ui.banner = Some(ActionBanner {
                        kind: BannerKind::Error,
                        title: err.title(self.ui.language).to_string(),
                        detail: err.detail(self.ui.language).to_string(),
                    });
                }
            }
        }
    }

    fn poll_downloader(&mut self) {
        while let Some(evt) = self.downloader.try_recv() {
            match evt {
                DownloadEvent::Progress { id, progress } => {
                    if let Some(row) = self.ui.model_rows.iter_mut().find(|r| r.id == id) {
                        row.is_downloading = true;
                        row.active_progress = Some(progress);
                    }
                }
                DownloadEvent::Paused {
                    id,
                    status,
                    downloaded_bytes,
                } => {
                    if let Some(row) = self.ui.model_rows.iter_mut().find(|r| r.id == id) {
                        row.is_downloading = false;
                        row.status = status;
                        row.active_progress = None;
                    }
                    let mb = downloaded_bytes as f64 / (1024.0 * 1024.0);
                    self.ui.model_modal_banner = Some(ActionBanner {
                        kind: BannerKind::Warning,
                        title: pick_lang(self.ui.language, "已暂停下载", "Download paused")
                            .to_string(),
                        detail: if self.ui.language == Language::ZhCn {
                            format!(
                                "{} 已暂停并保留断点缓存（{mb:.1} MB），可随时点击“继续下载”或切换下载源。",
                                id.as_str()
                            )
                        } else {
                            format!(
                                "{} paused with {mb:.1} MB kept in .part cache. Click Resume anytime.",
                                id.as_str()
                            )
                        },
                    });
                }
                DownloadEvent::Finished { id, status } => {
                    let is_ready = matches!(status, ModelStatus::Ready { .. });
                    if let Some(row) = self.ui.model_rows.iter_mut().find(|r| r.id == id) {
                        row.is_downloading = false;
                        row.status = status;
                        row.active_progress = None;
                    }
                    if is_ready {
                        let _ = self.worker.submit(WorkerJob::InvalidateModel(id));
                        let banner = ActionBanner {
                            kind: BannerKind::Success,
                            title: pick_lang(self.ui.language, "模型校验通过", "Model verified")
                                .to_string(),
                            detail: if self.ui.language == Language::ZhCn {
                                format!("{} 已通过 SHA-256 校验并就绪。", id.as_str())
                            } else {
                                format!("{} passed SHA-256 verification and is ready.", id.as_str())
                            },
                        };
                        self.ui.model_modal_banner = Some(banner.clone());
                        self.ui.banner = Some(banner);
                    }
                }
                DownloadEvent::Error { id, status, error } => {
                    if let Some(row) = self.ui.model_rows.iter_mut().find(|r| r.id == id) {
                        row.is_downloading = false;
                        row.status = status;
                        row.active_progress = None;
                    }
                    let banner = ActionBanner {
                        kind: BannerKind::Error,
                        title: error.title(self.ui.language).to_string(),
                        detail: error.detail(self.ui.language).to_string(),
                    };
                    self.ui.model_modal_banner = Some(banner.clone());
                    if !self.ui.show_model_manager {
                        self.ui.banner = Some(banner);
                    }
                }
            }
        }
    }

    fn handle_command(&mut self, cmd: UiCommand) {
        match cmd {
            UiCommand::ToggleLanguage => {
                self.ui.language = self.ui.language.toggled();
                self.save_prefs();
            }
            UiCommand::ToggleTheme => {
                self.ui.theme = self.ui.theme.toggled();
                self.save_prefs();
            }
            UiCommand::ToggleOfflineMode => {
                self.ui.offline_mode = !self.ui.offline_mode;
                self.store.set_offline_mode(self.ui.offline_mode);
                self.save_prefs();
            }
            UiCommand::OpenModelManager => {
                self.ui.show_model_manager = true;
            }
            UiCommand::RefreshProcesses => {
                self.ui.processes = list_capturable_processes();
            }
            UiCommand::OpenAudioFile => {
                let mut dialog = rfd::FileDialog::new().add_filter(
                    "Audio",
                    &["wav", "mp3", "flac", "ogg", "m4a", "aac", "aiff"],
                );
                if let Some(parent) = self.current_audio_path.as_deref().and_then(|p| p.parent()) {
                    dialog = dialog.set_directory(parent);
                }
                if let Some(path) = dialog.pick_file() {
                    self.ui.busy_label = Some(
                        pick_lang(self.ui.language, "正在解码音频...", "Decoding audio...")
                            .to_string(),
                    );
                    if let Err(msg) = self.worker.submit(WorkerJob::DecodeFile(path)) {
                        self.ui.busy_label = None;
                        self.ui.banner = Some(ActionBanner {
                            kind: BannerKind::Warning,
                            title: pick_lang(self.ui.language, "任务队列繁忙", "Worker busy")
                                .to_string(),
                            detail: msg,
                        });
                    }
                }
            }
            UiCommand::StartCapture => {
                let target = match self.ui.source_mode {
                    SourceMode::SystemDefaultLoopback => CaptureTarget::SystemDefaultLoopback,
                    SourceMode::ProcessLoopback => {
                        let Some(pid) = self.ui.selected_pid else {
                            self.ui.banner = Some(ActionBanner {
                                kind: BannerKind::Warning,
                                title: pick_lang(
                                    self.ui.language,
                                    "未选择目标进程",
                                    "No process selected",
                                )
                                .to_string(),
                                detail: pick_lang(
                                    self.ui.language,
                                    "请先刷新并选择一个正在发声的 Windows 进程（优先选标记“正在发声”的项），再开始捕获。",
                                    "Refresh and pick an active Windows process (look for 'active audio') before starting capture.",
                                )
                                .to_string(),
                            });
                            return;
                        };
                        CaptureTarget::ProcessLoopback {
                            pid,
                            include_tree: true,
                        }
                    }
                    _ => CaptureTarget::SimulatedSine {
                        freq_hz: 261.63,
                        sample_rate: 48_000,
                    },
                };
                match CaptureHandle::start(target) {
                    Ok(handle) => {
                        self.ui.capture_sample_rate = handle.sample_rate();
                        self.ui.capture_wall_secs = 0.0;
                        self.ui.capture_audio_secs = 0.0;
                        self.ui.capture_max_peak = 0.0;
                        self.ui.capture_peaks_live.clear();
                        self.last_live_waveform_push = Instant::now();
                        self.capture = Some(handle);
                        self.ui.is_capturing = true;
                    }
                    Err(err) => {
                        let loc = format_audio_error(&err);
                        self.ui.banner = Some(ActionBanner {
                            kind: BannerKind::Error,
                            title: loc.title(self.ui.language).to_string(),
                            detail: loc.detail(self.ui.language).to_string(),
                        });
                    }
                }
            }
            UiCommand::StopCapture => {
                if let Some(handle) = self.capture.take() {
                    self.ui.is_capturing = false;
                    self.ui.capture_wall_secs = 0.0;
                    self.ui.capture_audio_secs = 0.0;
                    self.ui.capture_max_peak = 0.0;
                    self.ui.capture_peaks_live.clear();
                    match handle.stop() {
                        Ok(audio) => self.set_audio("live_capture".to_string(), None, audio),
                        Err(err) => {
                            let loc = format_audio_error(&err);
                            self.ui.banner = Some(ActionBanner {
                                kind: BannerKind::Error,
                                title: loc.title(self.ui.language).to_string(),
                                detail: loc.detail(self.ui.language).to_string(),
                            });
                        }
                    }
                }
            }
            UiCommand::ExportRawWav => {
                if let Some(audio) = self.current_audio.clone() {
                    let base = self.current_file_base().to_string();
                    let dir = self.default_export_dir();
                    if let Some(path) = rfd::FileDialog::new()
                        .set_directory(&dir)
                        .set_file_name(format!("{base}.wav"))
                        .add_filter("WAV Audio", &["wav"])
                        .save_file()
                    {
                        match write_wav_f32(&path, &audio) {
                            Ok(()) => {
                                self.ui.banner = Some(ActionBanner {
                                    kind: BannerKind::Success,
                                    title: pick_lang(
                                        self.ui.language,
                                        "WAV 导出成功",
                                        "WAV exported",
                                    )
                                    .to_string(),
                                    detail: path.display().to_string(),
                                });
                            }
                            Err(err) => {
                                let loc = format_audio_error(&err);
                                self.ui.banner = Some(ActionBanner {
                                    kind: BannerKind::Error,
                                    title: loc.title(self.ui.language).to_string(),
                                    detail: loc.detail(self.ui.language).to_string(),
                                });
                            }
                        }
                    }
                }
            }
            UiCommand::RunKeyDetection => {
                if let Some(audio) = self.current_audio.clone() {
                    self.ui.busy_label = Some(
                        pick_lang(self.ui.language, "正在检测调性...", "Detecting key...")
                            .to_string(),
                    );
                    if let Err(msg) = self.worker.submit(WorkerJob::DetectKey {
                        audio,
                        kind: self.ui.key_detector_kind,
                    }) {
                        self.ui.busy_label = None;
                        self.ui.banner = Some(ActionBanner {
                            kind: BannerKind::Warning,
                            title: pick_lang(self.ui.language, "任务队列繁忙", "Worker busy")
                                .to_string(),
                            detail: msg,
                        });
                    }
                }
            }
            UiCommand::SelectSeparationModel(next_model) => {
                let had_results = self.separated_stems.is_some();
                self.ui.separation_model = next_model;
                self.ui.separation_progress = None;
                self.ui.has_stems = false;
                self.separated_stems = None;
                let kinds = next_model.stem_kinds().to_vec();
                self.ui.export_selected = kinds.iter().copied().collect();
                self.ui.last_stem_kinds = kinds;
                if had_results {
                    self.ui.banner = Some(ActionBanner {
                        kind: BannerKind::Info,
                        title: pick_lang(
                            self.ui.language,
                            "已切换分轨模型，旧结果已清除",
                            "Separation model switched; previous stems cleared",
                        )
                        .to_string(),
                        detail: pick_lang(
                            self.ui.language,
                            "请点击“开始分轨”使用当前选定模型重新处理。",
                            "Click Separate Stems to re-run separation with the newly selected model.",
                        )
                        .to_string(),
                    });
                }
                self.save_prefs();
            }
            UiCommand::RunStemSeparation => {
                if let Some(audio) = self.current_audio.clone() {
                    self.ui.separation_progress = Some((0, 0));
                    let (busy_zh, busy_en, job) = match self.ui.separation_model {
                        SeparationModelKind::MdxNet2Stem => (
                            "正在运行 2 轨分轨（约 6 秒分块）...",
                            "Separating 2 stems...",
                            WorkerJob::SeparateStems(audio),
                        ),
                        SeparationModelKind::HtDemucs6s => (
                            "正在运行 6 轨分轨（约 7.8 秒分段，较慢）...",
                            "Separating 6 stems (slower)...",
                            WorkerJob::SeparateStemsHtDemucs6s(audio),
                        ),
                    };
                    self.ui.busy_label =
                        Some(pick_lang(self.ui.language, busy_zh, busy_en).to_string());
                    if let Err(msg) = self.worker.submit(job) {
                        self.ui.busy_label = None;
                        self.ui.separation_progress = None;
                        self.ui.banner = Some(ActionBanner {
                            kind: BannerKind::Warning,
                            title: pick_lang(self.ui.language, "任务队列繁忙", "Worker busy")
                                .to_string(),
                            detail: msg,
                        });
                    }
                }
            }
            UiCommand::ExportSelectedStems => {
                if self.separated_stems.is_some() {
                    let default_dir = self.default_export_dir();
                    if let Some(dir) = rfd::FileDialog::new()
                        .set_directory(&default_dir)
                        .pick_folder()
                        && let Some(stems) = &self.separated_stems
                    {
                        let base = self.current_file_base();
                        let mut saved = Vec::new();
                        let mut err_banner = None;
                        for (kind, buf) in stems.iter() {
                            if !self.ui.export_selected.contains(&kind) {
                                continue;
                            }
                            let p = dir.join(format!("{base}_{}.wav", kind.file_suffix()));
                            match write_wav_f32(&p, buf) {
                                Ok(()) => saved.push(p.display().to_string()),
                                Err(err) => {
                                    err_banner = Some(format_audio_error(&err));
                                    break;
                                }
                            }
                        }
                        if let Some(loc) = err_banner {
                            self.ui.banner = Some(ActionBanner {
                                kind: BannerKind::Error,
                                title: loc.title(self.ui.language).to_string(),
                                detail: loc.detail(self.ui.language).to_string(),
                            });
                        } else if !saved.is_empty() {
                            self.ui.banner = Some(ActionBanner {
                                kind: BannerKind::Success,
                                title: pick_lang(
                                    self.ui.language,
                                    "已导出所选分轨 WAV",
                                    "Exported selected stem WAVs",
                                )
                                .to_string(),
                                detail: saved.join("  |  "),
                            });
                        }
                    }
                }
            }
            UiCommand::ExportMixedStems => {
                let selected: Vec<_> = self
                    .ui
                    .last_stem_kinds
                    .iter()
                    .copied()
                    .filter(|k| self.ui.export_selected.contains(k))
                    .collect();
                if let Some(mix_res) = self
                    .separated_stems
                    .as_ref()
                    .map(|stems| stems.mix_selected(&selected))
                {
                    let base = self.current_file_base().to_string();
                    let default_dir = self.default_export_dir();
                    match mix_res {
                        Ok(mixed) => {
                            if let Some(path) = rfd::FileDialog::new()
                                .set_directory(&default_dir)
                                .set_file_name(format!("{base}_mix.wav"))
                                .add_filter("WAV Audio", &["wav"])
                                .save_file()
                            {
                                match write_wav_f32(&path, &mixed) {
                                    Ok(()) => {
                                        self.ui.banner = Some(ActionBanner {
                                            kind: BannerKind::Success,
                                            title: pick_lang(
                                                self.ui.language,
                                                "已合并导出伴奏 WAV",
                                                "Exported combined mix WAV",
                                            )
                                            .to_string(),
                                            detail: path.display().to_string(),
                                        });
                                    }
                                    Err(err) => {
                                        let loc = format_audio_error(&err);
                                        self.ui.banner = Some(ActionBanner {
                                            kind: BannerKind::Error,
                                            title: loc.title(self.ui.language).to_string(),
                                            detail: loc.detail(self.ui.language).to_string(),
                                        });
                                    }
                                }
                            }
                        }
                        Err(err) => {
                            let loc = format_dsp_error(&err);
                            self.ui.banner = Some(ActionBanner {
                                kind: BannerKind::Error,
                                title: loc.title(self.ui.language).to_string(),
                                detail: loc.detail(self.ui.language).to_string(),
                            });
                        }
                    }
                }
            }
            UiCommand::RunDrumTranscription => {
                if let Some(audio) = self.current_audio.clone() {
                    self.ui.busy_label = Some(
                        pick_lang(
                            self.ui.language,
                            "正在转写鼓组（ADTOF）...",
                            "Transcribing drums (ADTOF)...",
                        )
                        .to_string(),
                    );
                    if let Err(msg) = self.worker.submit(WorkerJob::TranscribeDrums(audio)) {
                        self.ui.busy_label = None;
                        self.ui.banner = Some(ActionBanner {
                            kind: BannerKind::Warning,
                            title: pick_lang(self.ui.language, "任务队列繁忙", "Worker busy")
                                .to_string(),
                            detail: msg,
                        });
                    }
                }
            }
            UiCommand::ExportDrumsMidi => {
                let base = self.current_file_base().to_string();
                let dir = self.default_export_dir();
                if let Some(path) = rfd::FileDialog::new()
                    .set_directory(&dir)
                    .set_file_name(format!("{base}_drums.mid"))
                    .add_filter("MIDI File", &["mid"])
                    .save_file()
                {
                    match write_drums_midi(&self.drum_hits, self.ui.bpm, &path) {
                        Ok(()) => {
                            self.ui.banner = Some(ActionBanner {
                                kind: BannerKind::Success,
                                title: pick_lang(
                                    self.ui.language,
                                    "鼓组 MIDI 导出成功",
                                    "Drums MIDI exported",
                                )
                                .to_string(),
                                detail: path.display().to_string(),
                            });
                        }
                        Err(err) => {
                            let loc = format_dsp_error(&err);
                            self.ui.banner = Some(ActionBanner {
                                kind: BannerKind::Error,
                                title: loc.title(self.ui.language).to_string(),
                                detail: loc.detail(self.ui.language).to_string(),
                            });
                        }
                    }
                }
            }
            UiCommand::RunBassTranscription => {
                if let Some(audio) = self.current_audio.clone() {
                    self.ui.busy_label = Some(
                        pick_lang(
                            self.ui.language,
                            "正在转写贝斯（pYIN + Viterbi）...",
                            "Transcribing bass (pYIN + Viterbi)...",
                        )
                        .to_string(),
                    );
                    if let Err(msg) = self.worker.submit(WorkerJob::TranscribeBass(audio)) {
                        self.ui.busy_label = None;
                        self.ui.banner = Some(ActionBanner {
                            kind: BannerKind::Warning,
                            title: pick_lang(self.ui.language, "任务队列繁忙", "Worker busy")
                                .to_string(),
                            detail: msg,
                        });
                    }
                }
            }
            UiCommand::ExportBassMidi => {
                let base = self.current_file_base().to_string();
                let dir = self.default_export_dir();
                if let Some(path) = rfd::FileDialog::new()
                    .set_directory(&dir)
                    .set_file_name(format!("{base}_bass.mid"))
                    .add_filter("MIDI File", &["mid"])
                    .save_file()
                {
                    match write_bass_midi(&self.bass_notes, self.ui.bpm, &path) {
                        Ok(()) => {
                            self.ui.banner = Some(ActionBanner {
                                kind: BannerKind::Success,
                                title: pick_lang(
                                    self.ui.language,
                                    "贝斯 MIDI 导出成功",
                                    "Bass MIDI exported",
                                )
                                .to_string(),
                                detail: path.display().to_string(),
                            });
                        }
                        Err(err) => {
                            let loc = format_dsp_error(&err);
                            self.ui.banner = Some(ActionBanner {
                                kind: BannerKind::Error,
                                title: loc.title(self.ui.language).to_string(),
                                detail: loc.detail(self.ui.language).to_string(),
                            });
                        }
                    }
                }
            }
            UiCommand::DownloadModel(id) => {
                let existing_bytes = match self.store.status(id) {
                    ModelStatus::PartialDownload { downloaded_bytes } => downloaded_bytes,
                    _ => 0,
                };
                if let Some(row) = self.ui.model_rows.iter_mut().find(|r| r.id == id) {
                    row.is_downloading = true;
                    row.active_progress = Some(DownloadProgress {
                        downloaded_bytes: existing_bytes,
                        total_bytes: None,
                        bytes_per_sec: None,
                        active_host: None,
                    });
                }
                if let Err(msg) = self.downloader.start_download(
                    id,
                    self.ui.offline_mode,
                    self.ui.download_source_policy,
                ) {
                    if let Some(row) = self.ui.model_rows.iter_mut().find(|r| r.id == id) {
                        row.is_downloading = false;
                        row.active_progress = None;
                    }
                    self.ui.model_modal_banner = Some(ActionBanner {
                        kind: BannerKind::Warning,
                        title: pick_lang(self.ui.language, "无法开始下载", "Cannot start download")
                            .to_string(),
                        detail: msg,
                    });
                }
            }
            UiCommand::PauseModelDownload(id) => {
                self.downloader.pause_download(id);
            }
            UiCommand::SwitchModelSource(id) => {
                self.downloader.switch_source(id);
            }
            UiCommand::SetDownloadSourcePolicy(policy) => {
                self.ui.download_source_policy = policy;
                self.save_prefs();
            }
            UiCommand::OpenModelsDir => {
                open_directory_in_shell(self.store.root());
            }
            UiCommand::ChangeModelsDir => {
                if self.downloader.has_active_downloads() {
                    self.ui.model_modal_banner = Some(ActionBanner {
                        kind: BannerKind::Warning,
                        title: pick_lang(
                            self.ui.language,
                            "请先暂停下载",
                            "Pause downloads first",
                        )
                        .to_string(),
                        detail: pick_lang(
                            self.ui.language,
                            "存在正在进行的模型下载或导入任务，暂停后再更换目录。",
                            "Pause active model downloads/imports before changing the storage folder.",
                        )
                        .to_string(),
                    });
                } else if let Some(dir) = rfd::FileDialog::new()
                    .set_directory(self.store.root())
                    .pick_folder()
                {
                    self.apply_models_dir(dir.clone(), Some(dir));
                }
            }
            UiCommand::ResetModelsDir => {
                if !self.downloader.has_active_downloads() {
                    let default_models = self.default_data_dir.join("models");
                    self.apply_models_dir(default_models, None);
                }
            }
            UiCommand::ImportModelFile(id) => {
                let mut dialog = rfd::FileDialog::new().add_filter("ONNX Model", &["onnx"]);
                dialog = dialog.set_directory(self.store.root());
                if let Some(src) = dialog.pick_file()
                    && let Err(msg) = self.downloader.import_model(id, src)
                {
                    self.ui.model_modal_banner = Some(ActionBanner {
                        kind: BannerKind::Warning,
                        title: pick_lang(self.ui.language, "无法导入模型", "Cannot import model")
                            .to_string(),
                        detail: msg,
                    });
                }
            }
            UiCommand::DismissBanner => {
                self.ui.banner = None;
            }
            UiCommand::DismissModelBanner => {
                self.ui.model_modal_banner = None;
            }
        }
    }

    fn current_file_base(&self) -> &str {
        self.ui
            .audio_label
            .as_deref()
            .and_then(|s| std::path::Path::new(s).file_stem()?.to_str())
            .unwrap_or("loopforge")
    }
}

fn pick_lang<'a>(lang: Language, zh: &'a str, en: &'a str) -> &'a str {
    match lang {
        Language::ZhCn => zh,
        Language::En => en,
    }
}

impl eframe::App for LoopforgeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_worker();
        self.poll_downloader();

        let any_downloading = self.ui.model_rows.iter().any(|r| r.is_downloading);
        if let Some(cap) = &self.capture {
            let peak = cap.live_peak();
            self.ui.live_peak = peak;
            self.ui.capture_wall_secs = cap.wall_elapsed_secs();
            self.ui.capture_audio_secs = cap.captured_secs();
            self.ui.capture_sample_rate = cap.sample_rate();
            self.ui.capture_max_peak = self.ui.capture_max_peak.max(peak);
            if self.last_live_waveform_push.elapsed() >= LIVE_WAVEFORM_SAMPLE_INTERVAL {
                self.last_live_waveform_push = Instant::now();
                let amp = peak.clamp(0.0, 1.0);
                self.ui.capture_peaks_live.push((-amp, amp));
                if self.ui.capture_peaks_live.len() > LIVE_WAVEFORM_MAX_POINTS {
                    let excess = self.ui.capture_peaks_live.len() - LIVE_WAVEFORM_MAX_POINTS;
                    self.ui.capture_peaks_live.drain(0..excess);
                }
            }
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        } else if self.ui.busy_label.is_some() || any_downloading {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
            if any_downloading && self.ui.show_model_manager {
                ui.ctx().request_repaint_after_for(
                    Duration::from_millis(80),
                    model_manager_viewport_id(),
                );
            }
        }

        let cmds = render_root(ui, &mut self.ui);
        for cmd in cmds {
            self.handle_command(cmd);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save_prefs();
        if let Some(cap) = self.capture.take() {
            let _ = cap.stop();
        }
        self.worker.shutdown();
        self.downloader.shutdown();
    }
}

fn open_directory_in_shell(dir: &std::path::Path) {
    #[cfg(target_os = "windows")]
    let mut cmd = std::process::Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    if let Err(err) = cmd.arg(dir).spawn() {
        tracing::warn!("Could not open folder {:?}: {err}", dir);
    }
}

fn load_app_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Loopforge")
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size([920.0, 620.0]);
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Loopforge",
        options,
        Box::new(|cc| Ok(Box::new(LoopforgeApp::new(cc)))),
    )
}
