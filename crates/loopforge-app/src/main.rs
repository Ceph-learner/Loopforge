mod cli;
mod worker;

use loopforge_audio::{
    AudioBuffer, CaptureHandle, CaptureTarget, list_capturable_processes, write_wav_f32,
};
use loopforge_dsp::{BassNote, DrumHit, write_bass_midi, write_drums_midi};
use loopforge_inference::probe_runtime;
use loopforge_models::ModelStore;
use loopforge_ui::{
    ActionBanner, BannerKind, LoopforgeUiState, SourceMode, UiCommand, render_root,
};

use crate::worker::{AppWorker, WorkerEvent, WorkerJob};

struct LoopforgeApp {
    ui: LoopforgeUiState,
    store: ModelStore,
    worker: AppWorker,
    capture: Option<CaptureHandle>,
    current_audio: Option<AudioBuffer>,
    drum_hits: Vec<DrumHit>,
    bass_notes: Vec<BassNote>,
}

impl LoopforgeApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let store =
            ModelStore::default_store().expect("failed to initialize Loopforge model store");
        cli::ensure_bundled_models(&store);

        let mut ui = LoopforgeUiState {
            models_dir: store.root().to_path_buf(),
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
        } else {
            "ONNX Runtime: missing".to_string()
        };
        if let Some(guidance) = probe.guidance {
            ui.banner = Some(ActionBanner {
                kind: BannerKind::Warning,
                title: "ONNX Runtime library not found".to_string(),
                detail: guidance,
            });
        }

        let worker = AppWorker::spawn(store.clone());
        Self {
            ui,
            store,
            worker,
            capture: None,
            current_audio: None,
            drum_hits: Vec::new(),
            bass_notes: Vec::new(),
        }
    }

    fn set_audio(&mut self, label: String, audio: AudioBuffer) {
        self.ui.audio_label = Some(label);
        self.ui.sample_rate = Some(audio.sample_rate);
        self.ui.channels = Some(audio.channels);
        self.ui.duration_secs = audio.duration_secs();
        self.ui.waveform_peaks = audio.waveform_peaks(140);
        self.ui.live_peak = audio.peak_rms_levels().0;
        self.ui.key_result = None;
        self.ui.has_stems = false;
        self.ui.drum_hit_count = None;
        self.ui.bass_note_count = None;
        self.drum_hits.clear();
        self.bass_notes.clear();
        self.current_audio = Some(audio);
    }

    fn poll_worker(&mut self) {
        while let Some(evt) = self.worker.try_recv() {
            match evt {
                WorkerEvent::AudioLoaded { label, audio } => {
                    self.ui.busy_label = None;
                    self.set_audio(label, audio);
                }
                WorkerEvent::KeyDetected(res) => {
                    self.ui.busy_label = None;
                    self.ui.key_result = Some(res);
                }
                WorkerEvent::BassTranscribed(notes) => {
                    self.ui.busy_label = None;
                    self.ui.bass_note_count = Some(notes.len());
                    self.bass_notes = notes;
                }
                WorkerEvent::DownloadProgress { id, progress } => {
                    if let Some(row) = self.ui.model_rows.iter_mut().find(|r| r.id == id) {
                        row.active_progress = Some(progress);
                    }
                }
                WorkerEvent::ModelUpdated { id, status } => {
                    if let Some(row) = self.ui.model_rows.iter_mut().find(|r| r.id == id) {
                        row.status = status;
                        row.active_progress = None;
                    }
                    self.ui.banner = Some(ActionBanner {
                        kind: BannerKind::Success,
                        title: "Model verified".to_string(),
                        detail: format!("Model '{}' passed SHA-256 verification.", id.as_str()),
                    });
                }
                WorkerEvent::Error { title, detail } => {
                    self.ui.busy_label = None;
                    self.ui.banner = Some(ActionBanner {
                        kind: BannerKind::Error,
                        title,
                        detail,
                    });
                }
            }
        }
    }

    fn handle_command(&mut self, cmd: UiCommand) {
        match cmd {
            UiCommand::ToggleTheme => {
                self.ui.theme = self.ui.theme.toggled();
            }
            UiCommand::ToggleOfflineMode => {
                self.ui.offline_mode = !self.ui.offline_mode;
                self.store.set_offline_mode(self.ui.offline_mode);
            }
            UiCommand::RefreshProcesses => {
                self.ui.processes = list_capturable_processes();
            }
            UiCommand::OpenAudioFile => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter(
                        "Audio",
                        &["wav", "mp3", "flac", "ogg", "m4a", "aac", "aiff"],
                    )
                    .pick_file()
                {
                    self.ui.busy_label = Some("Decoding audio...".to_string());
                    let _ = self.worker.submit(WorkerJob::DecodeFile(path));
                }
            }
            UiCommand::StartCapture => {
                let target = match self.ui.source_mode {
                    SourceMode::SystemDefaultLoopback => CaptureTarget::SystemDefaultLoopback,
                    SourceMode::ProcessLoopback => {
                        let Some(pid) = self.ui.selected_pid else {
                            self.ui.banner = Some(ActionBanner {
                                kind: BannerKind::Warning,
                                title: "No process selected".to_string(),
                                detail: "Refresh and select a running Windows process before starting Process Loopback capture.".to_string(),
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
                        self.capture = Some(handle);
                        self.ui.is_capturing = true;
                    }
                    Err(err) => {
                        self.ui.banner = Some(ActionBanner {
                            kind: BannerKind::Error,
                            title: "Capture failed to start".to_string(),
                            detail: err.to_string(),
                        });
                    }
                }
            }
            UiCommand::StopCapture => {
                if let Some(handle) = self.capture.take() {
                    self.ui.is_capturing = false;
                    match handle.stop() {
                        Ok(audio) => self.set_audio("live_capture".to_string(), audio),
                        Err(err) => {
                            self.ui.banner = Some(ActionBanner {
                                kind: BannerKind::Error,
                                title: "Capture stopped with error".to_string(),
                                detail: err.to_string(),
                            });
                        }
                    }
                }
            }
            UiCommand::ExportRawWav => {
                if let Some(audio) = &self.current_audio
                    && let Some(path) = rfd::FileDialog::new()
                        .set_file_name("loopforge_export.wav")
                        .add_filter("WAV Audio", &["wav"])
                        .save_file()
                {
                    match write_wav_f32(&path, audio) {
                        Ok(()) => {
                            self.ui.banner = Some(ActionBanner {
                                kind: BannerKind::Success,
                                title: "WAV exported".to_string(),
                                detail: format!("Saved to {}", path.display()),
                            });
                        }
                        Err(err) => {
                            self.ui.banner = Some(ActionBanner {
                                kind: BannerKind::Error,
                                title: "WAV export failed".to_string(),
                                detail: err.to_string(),
                            });
                        }
                    }
                }
            }
            UiCommand::RunKeyDetection => {
                if let Some(audio) = self.current_audio.clone() {
                    self.ui.busy_label = Some("Detecting key...".to_string());
                    let _ = self.worker.submit(WorkerJob::DetectKey {
                        audio,
                        kind: self.ui.key_detector_kind,
                    });
                }
            }
            UiCommand::RunStemSeparation => {
                self.ui.banner = Some(ActionBanner {
                    kind: BannerKind::Info,
                    title: "2-stem checkpoint not pinned yet".to_string(),
                    detail: "Pin a verified MDX-Net ONNX checkpoint in Model Manager before running live stem separation.".to_string(),
                });
            }
            UiCommand::ExportSelectedStems => {}
            UiCommand::RunDrumTranscription => {
                self.ui.banner = Some(ActionBanner {
                    kind: BannerKind::Info,
                    title: "ADTOF drum checkpoint not installed".to_string(),
                    detail: "Pin and import adtof-drums.onnx (CC BY-NC-SA 4.0, non-commercial only) to run drum transcription.".to_string(),
                });
            }
            UiCommand::ExportDrumsMidi => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("drums.mid")
                    .add_filter("MIDI File", &["mid"])
                    .save_file()
                    && let Err(err) = write_drums_midi(&self.drum_hits, self.ui.bpm, &path)
                {
                    self.ui.banner = Some(ActionBanner {
                        kind: BannerKind::Error,
                        title: "Drum MIDI export failed".to_string(),
                        detail: err.to_string(),
                    });
                }
            }
            UiCommand::RunBassTranscription => {
                if let Some(audio) = self.current_audio.clone() {
                    self.ui.busy_label = Some("Transcribing bass (pYIN + Viterbi)...".to_string());
                    let _ = self.worker.submit(WorkerJob::TranscribeBass(audio));
                }
            }
            UiCommand::ExportBassMidi => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name("bass.mid")
                    .add_filter("MIDI File", &["mid"])
                    .save_file()
                    && let Err(err) = write_bass_midi(&self.bass_notes, self.ui.bpm, &path)
                {
                    self.ui.banner = Some(ActionBanner {
                        kind: BannerKind::Error,
                        title: "Bass MIDI export failed".to_string(),
                        detail: err.to_string(),
                    });
                }
            }
            UiCommand::DownloadModel(id) => {
                let _ = self.worker.submit(WorkerJob::DownloadModel {
                    id,
                    offline_mode: self.ui.offline_mode,
                });
            }
            UiCommand::ImportModelFile(id) => {
                if let Some(src) = rfd::FileDialog::new()
                    .add_filter("ONNX Model", &["onnx"])
                    .pick_file()
                {
                    let _ = self.worker.submit(WorkerJob::ImportModel { id, src });
                }
            }
            UiCommand::DismissBanner => {
                self.ui.banner = None;
            }
        }
    }
}

impl eframe::App for LoopforgeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_worker();
        if let Some(cap) = &self.capture {
            self.ui.live_peak = cap.live_peak();
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        } else if self.ui.busy_label.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(80));
        }

        let cmds = render_root(ui, &mut self.ui);
        for cmd in cmds {
            self.handle_command(cmd);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(cap) = self.capture.take() {
            let _ = cap.stop();
        }
        self.worker.shutdown();
    }
}

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = cli::try_run_cli(&args) {
        std::process::exit(code);
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Loopforge")
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([920.0, 620.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Loopforge",
        options,
        Box::new(|cc| Ok(Box::new(LoopforgeApp::new(cc)))),
    )
}
