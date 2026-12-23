use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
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
use loopforge_models::{
    DownloadControl, DownloadProgress, DownloadSourcePolicy, ModelError, ModelId, ModelStatus,
    ModelStore, SlowSourcePolicy, model_spec,
};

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
    UpdateModelStore(ModelStore),
    Shutdown,
}

/// Completion and progress events sent from the inference worker thread to the UI.
pub enum WorkerEvent {
    AudioLoaded {
        label: String,
        source_path: PathBuf,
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

/// Progress and completion events emitted by `DownloadWorker`.
pub enum DownloadEvent {
    Progress {
        id: ModelId,
        progress: DownloadProgress,
    },
    Paused {
        id: ModelId,
        status: ModelStatus,
        downloaded_bytes: u64,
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

/// Concurrent per-model background downloader supporting pause/resume, manual mirror switching,
/// offline SHA-256 imports, and live storage-root reconfiguration.
pub struct DownloadWorker {
    store: Arc<Mutex<ModelStore>>,
    active: Arc<Mutex<HashMap<ModelId, Arc<DownloadControl>>>>,
    handles: Mutex<Vec<JoinHandle<()>>>,
    evt_tx: SyncSender<DownloadEvent>,
    evt_rx: Receiver<DownloadEvent>,
}

impl DownloadWorker {
    pub fn spawn(store: ModelStore) -> Self {
        let (evt_tx, evt_rx) = mpsc::sync_channel::<DownloadEvent>(128);
        Self {
            store: Arc::new(Mutex::new(store)),
            active: Arc::new(Mutex::new(HashMap::new())),
            handles: Mutex::new(Vec::new()),
            evt_tx,
            evt_rx,
        }
    }

    fn reap_finished_handles(&self) {
        let mut handles = self.handles.lock().unwrap_or_else(|e| e.into_inner());
        let mut remaining = Vec::with_capacity(handles.len());
        for handle in handles.drain(..) {
            if handle.is_finished() {
                let _ = handle.join();
            } else {
                remaining.push(handle);
            }
        }
        *handles = remaining;
    }

    pub fn has_active_downloads(&self) -> bool {
        !self
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    pub fn update_store(&self, new_store: ModelStore) {
        let mut guard = self.store.lock().unwrap_or_else(|e| e.into_inner());
        *guard = new_store;
    }

    pub fn start_download(
        &self,
        id: ModelId,
        offline_mode: bool,
        policy: DownloadSourcePolicy,
    ) -> Result<(), String> {
        self.reap_finished_handles();
        let control = Arc::new(DownloadControl::new());
        {
            let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
            if active.contains_key(&id) {
                return Err(format!(
                    "{} 已在下载或导入中 / already downloading or importing.",
                    id.as_str()
                ));
            }
            active.insert(id, Arc::clone(&control));
        }

        let mut store_snapshot = self.store.lock().unwrap_or_else(|e| e.into_inner()).clone();
        store_snapshot.set_offline_mode(offline_mode);

        let candidates = model_spec(id).candidate_sources(policy);
        let active_ref = Arc::clone(&self.active);
        let tx = self.evt_tx.clone();
        let thread_name = format!("loopforge-dl-{}", id.as_str());

        let join = thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                if candidates.is_empty() {
                    let _ = tx.send(DownloadEvent::Error {
                        id,
                        status: store_snapshot.status(id),
                        error: LocalizedError::new(
                            "暂无自动下载地址",
                            "Automatic download unavailable",
                            "该模型槽位暂未固定下载链接，请使用“手动导入本地文件...”。",
                            "No automatic download URL is configured for this model slot. Use 'Import Local File...'.",
                        ),
                    });
                } else {
                    let tx_prog = tx.clone();
                    match store_snapshot.download_with_candidates(
                        id,
                        &candidates,
                        &control,
                        SlowSourcePolicy::default(),
                        |progress| {
                            let _ = tx_prog.try_send(DownloadEvent::Progress { id, progress });
                        },
                    ) {
                        Ok(_) => {
                            let _ = tx.send(DownloadEvent::Finished {
                                id,
                                status: store_snapshot.status(id),
                            });
                        }
                        Err(ModelError::DownloadPaused {
                            downloaded_bytes, ..
                        }) => {
                            let _ = tx.send(DownloadEvent::Paused {
                                id,
                                status: store_snapshot.status(id),
                                downloaded_bytes,
                            });
                        }
                        Err(err) => {
                            let _ = tx.send(DownloadEvent::Error {
                                id,
                                status: store_snapshot.status(id),
                                error: format_model_error(&err),
                            });
                        }
                    }
                }
                active_ref
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
            });

        match join {
            Ok(handle) => {
                self.handles
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(handle);
                Ok(())
            }
            Err(err) => {
                self.active
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
                Err(format!(
                    "无法启动下载线程 / Failed to spawn download thread: {err}"
                ))
            }
        }
    }

    pub fn pause_download(&self, id: ModelId) {
        if let Some(ctrl) = self
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
        {
            ctrl.request_pause();
        }
    }

    pub fn switch_source(&self, id: ModelId) {
        if let Some(ctrl) = self
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
        {
            ctrl.request_switch_source();
        }
    }

    pub fn import_model(&self, id: ModelId, src: PathBuf) -> Result<(), String> {
        self.reap_finished_handles();
        let control = Arc::new(DownloadControl::new());
        {
            let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
            if active.contains_key(&id) {
                return Err(format!(
                    "{} 正在下载中，请先暂停再导入 / Pause active download before importing.",
                    id.as_str()
                ));
            }
            active.insert(id, control);
        }

        let store_snapshot = self.store.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let active_ref = Arc::clone(&self.active);
        let tx = self.evt_tx.clone();
        let thread_name = format!("loopforge-imp-{}", id.as_str());

        let join = thread::Builder::new().name(thread_name).spawn(move || {
            match store_snapshot.import_local_file(id, &src) {
                Ok(_) => {
                    let _ = tx.send(DownloadEvent::Finished {
                        id,
                        status: store_snapshot.status(id),
                    });
                }
                Err(err) => {
                    let _ = tx.send(DownloadEvent::Error {
                        id,
                        status: store_snapshot.status(id),
                        error: format_model_error(&err),
                    });
                }
            }
            active_ref
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id);
        });

        match join {
            Ok(handle) => {
                self.handles
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(handle);
                Ok(())
            }
            Err(err) => {
                self.active
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
                Err(format!(
                    "无法启动导入线程 / Failed to spawn import thread: {err}"
                ))
            }
        }
    }

    pub fn try_recv(&self) -> Option<DownloadEvent> {
        self.evt_rx.try_recv().ok()
    }

    pub fn shutdown(&mut self) {
        {
            let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
            for ctrl in active.values() {
                ctrl.request_pause();
            }
        }
        let mut handles = self.handles.lock().unwrap_or_else(|e| e.into_inner());
        for handle in handles.drain(..) {
            let _ = handle.join();
        }
    }
}

impl Drop for DownloadWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_worker_loop(mut store: ModelStore, rx: Receiver<WorkerJob>, tx: SyncSender<WorkerEvent>) {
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
            WorkerJob::UpdateModelStore(new_store) => {
                cached_drone = None;
                cached_mdx = None;
                cached_htdemucs = None;
                cached_adtof = None;
                store = new_store;
            }
            WorkerJob::DecodeFile(path) => match decode_file(&path) {
                Ok(audio) => {
                    let label = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("audio")
                        .to_string();
                    let _ = tx.send(WorkerEvent::AudioLoaded {
                        label,
                        source_path: path,
                        audio,
                    });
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
