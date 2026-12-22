use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::error_display::{
    LocalizedError, format_audio_error, format_dsp_error, format_inference_error,
    format_model_error,
};
use loopforge_audio::{AudioBuffer, decode_file};
use loopforge_dsp::{
    AdtofDrumTranscriber, AdtofPeakConfig, BassNote, BassTranscriber, DroneV2KeyDetector, DrumHit,
    DrumTranscriber, HtDemucs6sSeparator, KeyDetectionResult, KeyDetector, KeyDetectorKind,
    MdxConfig, MdxNet2StemSeparator, SeparatedStems, SeparationModelKind,
    SheetSage2UpgradeDescriptor, StemSeparator,
};
use loopforge_inference::{ProviderPreference, ensure_ort_initialized};
use loopforge_models::{DownloadProgress, ModelId, ModelStatus, ModelStore, model_spec};

/// Bounded jobs dispatched from the UI thread to the single inference worker thread.
pub enum WorkerJob {
    DecodeFile(PathBuf),
    DetectKey {
        audio: AudioBuffer,
        kind: KeyDetectorKind,
    },
    SeparateStems(AudioBuffer),
    SeparateStemsHtDemucs6s(AudioBuffer),
    TranscribeDrums(AudioBuffer),
    TranscribeBass(AudioBuffer),
    InvalidateModel(ModelId),
    Shutdown,
}

/// Completion and progress events sent from the inference worker thread to the UI.
pub enum WorkerEvent {
    AudioLoaded {
        label: String,
        audio: AudioBuffer,
    },
    KeyDetected(KeyDetectionResult),
    SeparationProgress {
        model: SeparationModelKind,
        completed_chunks: usize,
        total_chunks: usize,
    },
    StemsSeparated(SeparatedStems),
    DrumsTranscribed(Vec<DrumHit>),
    BassTranscribed(Vec<BassNote>),
    Error(LocalizedError),
}

/// Single-owner background inference worker ensuring `ort::Session` instances never cross threads.
pub struct AppWorker {
    tx: SyncSender<WorkerJob>,
    rx: Receiver<WorkerEvent>,
    join: Option<JoinHandle<()>>,
}

impl AppWorker {
    pub fn spawn(store: ModelStore) -> Self {
        let (job_tx, job_rx) = mpsc::sync_channel::<WorkerJob>(8);
        let (evt_tx, evt_rx) = mpsc::sync_channel::<WorkerEvent>(32);

        let join = thread::Builder::new()
            .name("loopforge-worker".to_string())
            .spawn(move || run_worker_loop(store, job_rx, evt_tx))
            .expect("failed to spawn background worker thread");

        Self {
            tx: job_tx,
            rx: evt_rx,
            join: Some(join),
        }
    }

    pub fn submit(&self, job: WorkerJob) -> Result<(), String> {
        self.tx
            .try_send(job)
            .map_err(|_| "后台任务队列繁忙，请等待当前任务完成 / Worker queue is busy.".to_string())
    }

    pub fn try_recv(&self) -> Option<WorkerEvent> {
        self.rx.try_recv().ok()
    }

    pub fn shutdown(&mut self) {
        let _ = self.tx.try_send(WorkerJob::Shutdown);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for AppWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Jobs executed on the dedicated model download/import thread so network transfers never block
/// audio decoding or ONNX inference.
pub enum DownloadJob {
    DownloadModel { id: ModelId, offline_mode: bool },
    ImportModel { id: ModelId, src: PathBuf },
    Shutdown,
}

/// Progress and completion events emitted by `DownloadWorker`.
pub enum DownloadEvent {
    Progress {
        id: ModelId,
        progress: DownloadProgress,
    },
    Finished {
        id: ModelId,
        status: ModelStatus,
    },
    Error {
        id: ModelId,
        status: ModelStatus,
        error: LocalizedError,
    },
}

/// Dedicated background worker for model downloads and manual SHA-256-verified imports.
pub struct DownloadWorker {
    tx: SyncSender<DownloadJob>,
    rx: Receiver<DownloadEvent>,
    join: Option<JoinHandle<()>>,
}

impl DownloadWorker {
    pub fn spawn(store: ModelStore) -> Self {
        let (job_tx, job_rx) = mpsc::sync_channel::<DownloadJob>(8);
        let (evt_tx, evt_rx) = mpsc::sync_channel::<DownloadEvent>(64);

        let join = thread::Builder::new()
            .name("loopforge-downloader".to_string())
            .spawn(move || run_download_loop(store, job_rx, evt_tx))
            .expect("failed to spawn model download worker thread");

        Self {
            tx: job_tx,
            rx: evt_rx,
            join: Some(join),
        }
    }

    pub fn submit(&self, job: DownloadJob) -> Result<(), String> {
        self.tx
            .try_send(job)
            .map_err(|_| "下载队列繁忙，请等待当前任务完成 / Download queue is busy.".to_string())
    }

    pub fn try_recv(&self) -> Option<DownloadEvent> {
        self.rx.try_recv().ok()
    }

    pub fn shutdown(&mut self) {
        let _ = self.tx.try_send(DownloadJob::Shutdown);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for DownloadWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_download_loop(
    mut store: ModelStore,
    rx: Receiver<DownloadJob>,
    tx: SyncSender<DownloadEvent>,
) {
    while let Ok(job) = rx.recv() {
        match job {
            DownloadJob::Shutdown => break,
            DownloadJob::DownloadModel { id, offline_mode } => {
                store.set_offline_mode(offline_mode);
                let Some(url) = model_spec(id).default_urls.first().copied() else {
                    let _ = tx.send(DownloadEvent::Error {
                        id,
                        status: store.status(id),
                        error: LocalizedError::new(
                            "暂无自动下载地址",
                            "Automatic download unavailable",
                            "该模型槽位暂未固定下载链接，请使用“手动导入本地文件...”。",
                            "No automatic download URL is configured for this model slot. Use 'Import Local File...'.",
                        ),
                    });
                    continue;
                };
                let tx_prog = tx.clone();
                match store.download_with_resume(id, url, |progress| {
                    let _ = tx_prog.try_send(DownloadEvent::Progress { id, progress });
                }) {
                    Ok(_) => {
                        let _ = tx.send(DownloadEvent::Finished {
                            id,
                            status: store.status(id),
                        });
                    }
                    Err(err) => {
                        let _ = tx.send(DownloadEvent::Error {
                            id,
                            status: store.status(id),
                            error: format_model_error(&err),
                        });
                    }
                }
            }
            DownloadJob::ImportModel { id, src } => match store.import_local_file(id, &src) {
                Ok(_) => {
                    let _ = tx.send(DownloadEvent::Finished {
                        id,
                        status: store.status(id),
                    });
                }
                Err(err) => {
                    let _ = tx.send(DownloadEvent::Error {
                        id,
                        status: store.status(id),
                        error: format_model_error(&err),
                    });
                }
            },
        }
    }
}

fn run_worker_loop(store: ModelStore, rx: Receiver<WorkerJob>, tx: SyncSender<WorkerEvent>) {
    // Keep loaded ONNX sessions strictly confined to this single worker thread.
    // `cached_htdemucs` (~1.1 GB peak RAM) is mutually exclusive with MDX/ADTOF and
    // released lazily after 120 seconds of inactivity.
    let mut cached_drone: Option<DroneV2KeyDetector> = None;
    let mut cached_mdx: Option<MdxNet2StemSeparator> = None;
    let mut cached_htdemucs: Option<HtDemucs6sSeparator> = None;
    let mut cached_adtof: Option<AdtofDrumTranscriber> = None;

    loop {
        let job = match rx.recv_timeout(Duration::from_secs(120)) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                if cached_htdemucs.take().is_some() {
                    tracing::info!("Released idle htdemucs_6s session to free memory");
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match job {
            WorkerJob::Shutdown => break,
            WorkerJob::InvalidateModel(id) => {
                invalidate_cached_model(
                    id,
                    &mut cached_drone,
                    &mut cached_mdx,
                    &mut cached_htdemucs,
                    &mut cached_adtof,
                );
            }
            WorkerJob::DecodeFile(path) => match decode_file(&path) {
                Ok(audio) => {
                    let label = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("audio")
                        .to_string();
                    let _ = tx.send(WorkerEvent::AudioLoaded { label, audio });
                }
                Err(err) => {
                    let _ = tx.send(WorkerEvent::Error(format_audio_error(&err)));
                }
            },
            WorkerJob::DetectKey { audio, kind } => match kind {
                KeyDetectorKind::SheetSage2Refined => {
                    let mut upgrade = SheetSage2UpgradeDescriptor;
                    if let Err(err) = upgrade.detect(&audio) {
                        let _ = tx.send(WorkerEvent::Error(format_dsp_error(&err)));
                    }
                }
                KeyDetectorKind::DroneV2 => {
                    if cached_drone.is_none() {
                        if let Err(err) = ensure_ort_initialized(None, Some(store.root())) {
                            let _ = tx.send(WorkerEvent::Error(format_inference_error(&err)));
                            continue;
                        }
                        let model_path = store.model_path(ModelId::DroneV2Key);
                        // Run the 0.44 MB drone-v2 model on CPU to avoid DirectML dynamic-Reshape errors.
                        match DroneV2KeyDetector::load(&model_path, ProviderPreference::CpuOnly, 1)
                        {
                            Ok(det) => cached_drone = Some(det),
                            Err(err) => {
                                let _ = tx.send(WorkerEvent::Error(format_dsp_error(&err)));
                                continue;
                            }
                        }
                    }
                    if let Some(det) = cached_drone.as_mut() {
                        match det.detect(&audio) {
                            Ok(res) => {
                                let _ = tx.send(WorkerEvent::KeyDetected(res));
                            }
                            Err(err) => {
                                let _ = tx.send(WorkerEvent::Error(format_dsp_error(&err)));
                            }
                        }
                    }
                }
            },
            WorkerJob::SeparateStems(audio) => {
                cached_htdemucs = None;
                if cached_mdx.is_none() {
                    let ModelStatus::Ready { path, .. } = store.status(ModelId::MdxNet2Stem) else {
                        let _ = tx.send(WorkerEvent::Error(LocalizedError::new(
                            "分轨模型未安装",
                            "2-stem model missing",
                            "请先打开“模型管理”，下载或手动导入已校验的 UVR-MDX-NET-Inst_HQ_3.onnx。",
                            "Open Model Manager to download or import verified UVR-MDX-NET-Inst_HQ_3.onnx.",
                        )));
                        continue;
                    };
                    if let Err(err) = ensure_ort_initialized(None, Some(store.root())) {
                        let _ = tx.send(WorkerEvent::Error(format_inference_error(&err)));
                        continue;
                    }
                    match MdxNet2StemSeparator::load(
                        &path,
                        MdxConfig::default(),
                        ProviderPreference::Auto,
                        2,
                    ) {
                        Ok(sep) => cached_mdx = Some(sep),
                        Err(err) => {
                            let _ = tx.send(WorkerEvent::Error(format_dsp_error(&err)));
                            continue;
                        }
                    }
                }
                if let Some(sep) = cached_mdx.as_mut() {
                    let tx_prog = tx.clone();
                    match sep.separate_with_progress(&audio, &mut |done, total| {
                        let _ = tx_prog.send(WorkerEvent::SeparationProgress {
                            model: SeparationModelKind::MdxNet2Stem,
                            completed_chunks: done,
                            total_chunks: total,
                        });
                    }) {
                        Ok(stems) => {
                            let _ = tx.send(WorkerEvent::StemsSeparated(stems));
                        }
                        Err(err) => {
                            let _ = tx.send(WorkerEvent::Error(format_dsp_error(&err)));
                        }
                    }
                }
            }
            WorkerJob::SeparateStemsHtDemucs6s(audio) => {
                // Free other heavy sessions before loading ~1.1 GB peak htdemucs_6s.
                cached_mdx = None;
                cached_adtof = None;
                if cached_htdemucs.is_none() {
                    let ModelStatus::Ready { path, .. } = store.status(ModelId::HtDemucs6s) else {
                        let _ = tx.send(WorkerEvent::Error(LocalizedError::new(
                            "6 轨分轨模型未安装",
                            "6-stem model missing",
                            "请先打开“模型管理”，下载或手动导入已校验的 htdemucs_6s_fp16weights.onnx（约 130 MB）。",
                            "Open Model Manager to download or import verified htdemucs_6s_fp16weights.onnx (~130 MB).",
                        )));
                        continue;
                    };
                    if let Err(err) = ensure_ort_initialized(None, Some(store.root())) {
                        let _ = tx.send(WorkerEvent::Error(format_inference_error(&err)));
                        continue;
                    }
                    match HtDemucs6sSeparator::load(&path, ProviderPreference::Auto, 2) {
                        Ok(sep) => cached_htdemucs = Some(sep),
                        Err(err) => {
                            let _ = tx.send(WorkerEvent::Error(format_dsp_error(&err)));
                            continue;
                        }
                    }
                }
                if let Some(sep) = cached_htdemucs.as_mut() {
                    let tx_prog = tx.clone();
                    match sep.separate_with_progress(&audio, &mut |done, total| {
                        let _ = tx_prog.send(WorkerEvent::SeparationProgress {
                            model: SeparationModelKind::HtDemucs6s,
                            completed_chunks: done,
                            total_chunks: total,
                        });
                    }) {
                        Ok(stems) => {
                            let _ = tx.send(WorkerEvent::StemsSeparated(stems));
                        }
                        Err(err) => {
                            let _ = tx.send(WorkerEvent::Error(format_dsp_error(&err)));
                        }
                    }
                }
            }
            WorkerJob::TranscribeDrums(audio) => {
                if cached_adtof.is_none() {
                    let ModelStatus::Ready { path, .. } = store.status(ModelId::AdtofDrums) else {
                        let _ = tx.send(WorkerEvent::Error(LocalizedError::new(
                            "鼓组转录模型未安装",
                            "Drum model missing",
                            "请先打开“模型管理”，下载或手动导入 adtof_frame_rnn.onnx（CC BY-NC-SA 4.0，仅限非商用）。",
                            "Open Model Manager to download or import adtof_frame_rnn.onnx (CC BY-NC-SA 4.0, non-commercial only).",
                        )));
                        continue;
                    };
                    if let Err(err) = ensure_ort_initialized(None, Some(store.root())) {
                        let _ = tx.send(WorkerEvent::Error(format_inference_error(&err)));
                        continue;
                    }
                    match AdtofDrumTranscriber::load(
                        &path,
                        AdtofPeakConfig::default(),
                        ProviderPreference::Auto,
                        2,
                    ) {
                        Ok(tr) => cached_adtof = Some(tr),
                        Err(err) => {
                            let _ = tx.send(WorkerEvent::Error(format_dsp_error(&err)));
                            continue;
                        }
                    }
                }
                if let Some(tr) = cached_adtof.as_mut() {
                    match tr.transcribe(&audio) {
                        Ok(hits) => {
                            let _ = tx.send(WorkerEvent::DrumsTranscribed(hits));
                        }
                        Err(err) => {
                            let _ = tx.send(WorkerEvent::Error(format_dsp_error(&err)));
                        }
                    }
                }
            }
            WorkerJob::TranscribeBass(audio) => match BassTranscriber::default().transcribe(&audio)
            {
                Ok(notes) => {
                    let _ = tx.send(WorkerEvent::BassTranscribed(notes));
                }
                Err(err) => {
                    let _ = tx.send(WorkerEvent::Error(format_dsp_error(&err)));
                }
            },
        }
    }
}

fn invalidate_cached_model(
    id: ModelId,
    drone: &mut Option<DroneV2KeyDetector>,
    mdx: &mut Option<MdxNet2StemSeparator>,
    htdemucs: &mut Option<HtDemucs6sSeparator>,
    adtof: &mut Option<AdtofDrumTranscriber>,
) {
    match id {
        ModelId::DroneV2Key => *drone = None,
        ModelId::MdxNet2Stem => *mdx = None,
        ModelId::HtDemucs6s => *htdemucs = None,
        ModelId::AdtofDrums => *adtof = None,
        ModelId::SheetSage2RefinedKey => {}
    }
}
