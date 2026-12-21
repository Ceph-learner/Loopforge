use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};

use loopforge_audio::{AudioBuffer, decode_file};
use loopforge_dsp::{
    BassNote, BassTranscriber, DroneV2KeyDetector, KeyDetectionResult, KeyDetector,
    KeyDetectorKind, SheetSage2UpgradeDescriptor,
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
            .map_err(|_| "Worker queue is busy; wait for the current task to finish.".to_string())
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
    // Keep the loaded drone-v2 detector confined to this single thread.
    let mut cached_drone: Option<DroneV2KeyDetector> = None;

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
                        title: "Audio import failed".to_string(),
                        detail: err.to_string(),
                    });
                }
            },
            WorkerJob::DetectKey { audio, kind } => match kind {
                KeyDetectorKind::SheetSage2Refined => {
                    let mut upgrade = SheetSage2UpgradeDescriptor;
                    if let Err(err) = upgrade.detect(&audio) {
                        let _ = tx.send(WorkerEvent::Error {
                            title: "Key upgrade model not installed".to_string(),
                            detail: err.to_string(),
                        });
                    }
                }
                KeyDetectorKind::DroneV2 => {
                    if cached_drone.is_none() {
                        if let Err(err) = ensure_ort_initialized(None, Some(store.root())) {
                            let _ = tx.send(WorkerEvent::Error {
                                title: "ONNX Runtime unavailable".to_string(),
                                detail: err.to_string(),
                            });
                            continue;
                        }
                        let model_path = store.model_path(ModelId::DroneV2Key);
                        match DroneV2KeyDetector::load(&model_path, ProviderPreference::Auto, 1) {
                            Ok(det) => cached_drone = Some(det),
                            Err(err) => {
                                let _ = tx.send(WorkerEvent::Error {
                                    title: "Failed to load drone-v2 model".to_string(),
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
                                    title: "Key detection failed".to_string(),
                                    detail: err.to_string(),
                                });
                            }
                        }
                    }
                }
            },
            WorkerJob::TranscribeBass(audio) => match BassTranscriber::default().transcribe(&audio)
            {
                Ok(notes) => {
                    let _ = tx.send(WorkerEvent::BassTranscribed(notes));
                }
                Err(err) => {
                    let _ = tx.send(WorkerEvent::Error {
                        title: "Bass transcription failed".to_string(),
                        detail: err.to_string(),
                    });
                }
            },
            WorkerJob::DownloadModel { id, offline_mode } => {
                store.set_offline_mode(offline_mode);
                let Some(url) = model_spec(id).default_urls.first().copied() else {
                    let _ = tx.send(WorkerEvent::Error {
                        title: "Automatic download unavailable".to_string(),
                        detail: "No verified URL is pinned for this model slot yet. Use Import Local File once you have a verified checkpoint.".to_string(),
                    });
                    continue;
                };
                let tx_prog = tx.clone();
                match store.download_with_resume(id, url, |progress| {
                    let _ = tx_prog.send(WorkerEvent::DownloadProgress { id, progress });
                }) {
                    Ok(_) => {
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
                            title: "Model download failed".to_string(),
                            detail: err.to_string(),
                        });
                    }
                }
            }
            WorkerJob::ImportModel { id, src } => match store.import_local_file(id, &src) {
                Ok(_) => {
                    let _ = tx.send(WorkerEvent::ModelUpdated {
                        id,
                        status: store.status(id),
                    });
                }
                Err(err) => {
                    let _ = tx.send(WorkerEvent::Error {
                        title: "Model import rejected".to_string(),
                        detail: err.to_string(),
                    });
                }
            },
        }
    }
}
