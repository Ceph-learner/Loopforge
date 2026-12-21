use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};

use loopforge_audio::{AudioBuffer, decode_file};
use loopforge_dsp::{
    AdtofDrumTranscriber, AdtofPeakConfig, BassNote, BassTranscriber, DroneV2KeyDetector, DrumHit,
    DrumTranscriber, KeyDetectionResult, KeyDetector, KeyDetectorKind, MdxConfig,
    MdxNet2StemSeparator, SeparatedStems, SheetSage2UpgradeDescriptor, StemSeparator,
};
use loopforge_inference::{ProviderPreference, ensure_ort_initialized};
use loopforge_models::{DownloadProgress, ModelId, ModelStatus, ModelStore, model_spec};

/// Bounded jobs dispatched from the UI thread to the single background worker thread.
pub enum WorkerJob {
    DecodeFile(PathBuf),
    DetectKey {
        audio: AudioBuffer,
        kind: KeyDetectorKind,
    },
    SeparateStems(AudioBuffer),
    TranscribeDrums(AudioBuffer),
    TranscribeBass(AudioBuffer),
    DownloadModel {
        id: ModelId,
        offline_mode: bool,
    },
    ImportModel {
        id: ModelId,
        src: PathBuf,
    },
    Shutdown,
}

/// Completion and progress events sent from the single background worker thread to the UI.
pub enum WorkerEvent {
    AudioLoaded {
        label: String,
        audio: AudioBuffer,
    },
    KeyDetected(KeyDetectionResult),
    StemsSeparated(SeparatedStems),
    DrumsTranscribed(Vec<DrumHit>),
    BassTranscribed(Vec<BassNote>),
    DownloadProgress {
        id: ModelId,
        progress: DownloadProgress,
    },
    ModelUpdated {
        id: ModelId,
        status: ModelStatus,
    },
    Error {
        title: String,
        detail: String,
    },
}

/// Single-owner background worker ensuring `ort::Session` instances never cross threads.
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

fn run_worker_loop(mut store: ModelStore, rx: Receiver<WorkerJob>, tx: SyncSender<WorkerEvent>) {
    // Keep loaded ONNX sessions strictly confined to this single worker thread.
    let mut cached_drone: Option<DroneV2KeyDetector> = None;
    let mut cached_mdx: Option<MdxNet2StemSeparator> = None;
    let mut cached_adtof: Option<AdtofDrumTranscriber> = None;

    while let Ok(job) = rx.recv() {
        match job {
            WorkerJob::Shutdown => break,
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
                    let _ = tx.send(WorkerEvent::Error {
                        title: "音频导入失败 / Audio import failed".to_string(),
                        detail: err.to_string(),
                    });
                }
            },
            WorkerJob::DetectKey { audio, kind } => match kind {
                KeyDetectorKind::SheetSage2Refined => {
                    let mut upgrade = SheetSage2UpgradeDescriptor;
                    if let Err(err) = upgrade.detect(&audio) {
                        let _ = tx.send(WorkerEvent::Error {
                            title: "可选调性大模型未安装 / Optional key model not installed"
                                .to_string(),
                            detail: err.to_string(),
                        });
                    }
                }
                KeyDetectorKind::DroneV2 => {
                    if cached_drone.is_none() {
                        if let Err(err) = ensure_ort_initialized(None, Some(store.root())) {
                            let _ = tx.send(WorkerEvent::Error {
                                title: "ONNX Runtime 不可用 / Runtime unavailable".to_string(),
                                detail: err.to_string(),
                            });
                            continue;
                        }
                        let model_path = store.model_path(ModelId::DroneV2Key);
                        match DroneV2KeyDetector::load(&model_path, ProviderPreference::Auto, 1) {
                            Ok(det) => cached_drone = Some(det),
                            Err(err) => {
                                let _ = tx.send(WorkerEvent::Error {
                                    title: "加载 drone-v2 失败 / Failed to load drone-v2"
                                        .to_string(),
                                    detail: err.to_string(),
                                });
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
                                let _ = tx.send(WorkerEvent::Error {
                                    title: "调性检测失败 / Key detection failed".to_string(),
                                    detail: err.to_string(),
                                });
                            }
                        }
                    }
                }
            },
            WorkerJob::SeparateStems(audio) => {
                if cached_mdx.is_none() {
                    let ModelStatus::Ready { path, .. } = store.status(ModelId::MdxNet2Stem) else {
                        let _ = tx.send(WorkerEvent::Error {
                            title: "分轨模型未安装 / 2-stem model missing".to_string(),
                            detail: "请先打开“模型管理”，下载或手动导入已校验的 UVR-MDX-NET-Inst_HQ_3.onnx。 / Open Model Manager to download or import UVR-MDX-NET-Inst_HQ_3.onnx."
                                .to_string(),
                        });
                        continue;
                    };
                    if let Err(err) = ensure_ort_initialized(None, Some(store.root())) {
                        let _ = tx.send(WorkerEvent::Error {
                            title: "ONNX Runtime 不可用 / Runtime unavailable".to_string(),
                            detail: err.to_string(),
                        });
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
                            let _ = tx.send(WorkerEvent::Error {
                                title: "加载 MDX-Net 模型失败 / Failed to load MDX-Net".to_string(),
                                detail: err.to_string(),
                            });
                            continue;
                        }
                    }
                }
                if let Some(sep) = cached_mdx.as_mut() {
                    match sep.separate(&audio) {
                        Ok(stems) => {
                            let _ = tx.send(WorkerEvent::StemsSeparated(stems));
                        }
                        Err(err) => {
                            let _ = tx.send(WorkerEvent::Error {
                                title: "分轨处理失败 / Separation failed".to_string(),
                                detail: err.to_string(),
                            });
                        }
                    }
                }
            }
            WorkerJob::TranscribeDrums(audio) => {
                if cached_adtof.is_none() {
                    let ModelStatus::Ready { path, .. } = store.status(ModelId::AdtofDrums) else {
                        let _ = tx.send(WorkerEvent::Error {
                            title: "鼓组转录模型未安装 / Drum model missing".to_string(),
                            detail: "请先打开“模型管理”，下载或手动导入 adtof_frame_rnn.onnx（CC BY-NC-SA 4.0，仅限非商用）。 / Open Model Manager to install adtof_frame_rnn.onnx."
                                .to_string(),
                        });
                        continue;
                    };
                    if let Err(err) = ensure_ort_initialized(None, Some(store.root())) {
                        let _ = tx.send(WorkerEvent::Error {
                            title: "ONNX Runtime 不可用 / Runtime unavailable".to_string(),
                            detail: err.to_string(),
                        });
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
                            let _ = tx.send(WorkerEvent::Error {
                                title: "加载 ADTOF 模型失败 / Failed to load ADTOF".to_string(),
                                detail: err.to_string(),
                            });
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
                            let _ = tx.send(WorkerEvent::Error {
                                title: "鼓组转写失败 / Drum transcription failed".to_string(),
                                detail: err.to_string(),
                            });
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
                    let _ = tx.send(WorkerEvent::Error {
                        title: "贝斯转写失败 / Bass transcription failed".to_string(),
                        detail: err.to_string(),
                    });
                }
            },
            WorkerJob::DownloadModel { id, offline_mode } => {
                store.set_offline_mode(offline_mode);
                let Some(url) = model_spec(id).default_urls.first().copied() else {
                    let _ = tx.send(WorkerEvent::Error {
                        title: "暂无自动下载地址 / Automatic download unavailable".to_string(),
                        detail: "该模型槽位暂未固定下载链接，请使用“手动导入本地文件”。"
                            .to_string(),
                    });
                    continue;
                };
                let tx_prog = tx.clone();
                match store.download_with_resume(id, url, |progress| {
                    let _ = tx_prog.send(WorkerEvent::DownloadProgress { id, progress });
                }) {
                    Ok(_) => {
                        invalidate_cached_model(
                            id,
                            &mut cached_drone,
                            &mut cached_mdx,
                            &mut cached_adtof,
                        );
                        let _ = tx.send(WorkerEvent::ModelUpdated {
                            id,
                            status: store.status(id),
                        });
                    }
                    Err(err) => {
                        let _ = tx.send(WorkerEvent::ModelUpdated {
                            id,
                            status: store.status(id),
                        });
                        let _ = tx.send(WorkerEvent::Error {
                            title: "模型下载失败 / Model download failed".to_string(),
                            detail: err.to_string(),
                        });
                    }
                }
            }
            WorkerJob::ImportModel { id, src } => match store.import_local_file(id, &src) {
                Ok(_) => {
                    invalidate_cached_model(
                        id,
                        &mut cached_drone,
                        &mut cached_mdx,
                        &mut cached_adtof,
                    );
                    let _ = tx.send(WorkerEvent::ModelUpdated {
                        id,
                        status: store.status(id),
                    });
                }
                Err(err) => {
                    let _ = tx.send(WorkerEvent::Error {
                        title: "模型导入被拒绝 / Model import rejected".to_string(),
                        detail: err.to_string(),
                    });
                }
            },
        }
    }
}

fn invalidate_cached_model(
    id: ModelId,
    drone: &mut Option<DroneV2KeyDetector>,
    mdx: &mut Option<MdxNet2StemSeparator>,
    adtof: &mut Option<AdtofDrumTranscriber>,
) {
    match id {
        ModelId::DroneV2Key => *drone = None,
        ModelId::MdxNet2Stem => *mdx = None,
        ModelId::AdtofDrums => *adtof = None,
        ModelId::SheetSage2RefinedKey => {}
    }
}
