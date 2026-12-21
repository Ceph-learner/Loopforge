use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::buffer::AudioBuffer;
use crate::error::AudioError;

/// Source selection for live audio capture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CaptureTarget {
    /// Capture the Windows default render endpoint in loopback mode.
    SystemDefaultLoopback,
    /// Capture audio from a specific process (and optionally its child process tree)
    /// using Windows Process Loopback (`ActivateAudioInterfaceAsync`).
    ProcessLoopback { pid: u32, include_tree: bool },
    /// Deterministic sine generator for headless smoke tests and pipeline checks.
    SimulatedSine { freq_hz: f32, sample_rate: u32 },
}

/// Basic metadata for a running process that can be targeted by Process Loopback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioProcessInfo {
    pub pid: u32,
    pub name: String,
}

/// Enumerate candidate processes for Windows Process Loopback capture.
/// Returns an empty list on non-Windows platforms.
pub fn list_capturable_processes() -> Vec<AudioProcessInfo> {
    #[cfg(target_os = "windows")]
    {
        use sysinfo::{ProcessRefreshKind, RefreshKind, System};
        let refreshes = RefreshKind::nothing().with_processes(ProcessRefreshKind::nothing());
        let system = System::new_with_specifics(refreshes);
        let mut list: Vec<AudioProcessInfo> = system
            .processes()
            .iter()
            .map(|(pid, proc_info)| AudioProcessInfo {
                pid: pid.as_u32(),
                name: proc_info.name().to_string_lossy().into_owned(),
            })
            .filter(|p| p.pid > 0 && !p.name.is_empty())
            .collect();
        list.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.pid.cmp(&b.pid))
        });
        list
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

/// Owns a single dedicated capture thread.
///
/// Ownership invariant: any OS audio handle (including Windows COM MTA state,
/// `wasapi::AudioClient`, `AudioCaptureClient`, and event handles) is created,
/// polled, stopped, and dropped strictly inside the capture thread.
pub struct CaptureHandle {
    stop_flag: Arc<AtomicBool>,
    peak_bits: Arc<AtomicU32>,
    worker: Option<JoinHandle<Result<AudioBuffer, AudioError>>>,
}

impl CaptureHandle {
    /// Start capturing from `target` on a dedicated worker thread.
    pub fn start(target: CaptureTarget) -> Result<Self, AudioError> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let peak_bits = Arc::new(AtomicU32::new(0.0_f32.to_bits()));

        let thread_stop = Arc::clone(&stop_flag);
        let thread_peak = Arc::clone(&peak_bits);

        let worker = thread::Builder::new()
            .name("loopforge-capture".to_string())
            .spawn(move || run_capture_thread(target, thread_stop, thread_peak))
            .map_err(|err| AudioError::CaptureFailed {
                detail: format!("failed to spawn capture thread: {err}"),
            })?;

        Ok(Self {
            stop_flag,
            peak_bits,
            worker: Some(worker),
        })
    }

    /// Most recent instantaneous peak amplitude in `[0.0, 1.0+]`.
    pub fn live_peak(&self) -> f32 {
        f32::from_bits(self.peak_bits.load(Ordering::Relaxed))
    }

    /// Returns `true` if the background capture thread has finished.
    pub fn is_finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Request capture stop and deterministically join the capture thread, returning captured audio.
    pub fn stop(mut self) -> Result<AudioBuffer, AudioError> {
        self.stop_flag.store(true, Ordering::SeqCst);
        let Some(handle) = self.worker.take() else {
            return Err(AudioError::CaptureFailed {
                detail: "capture session was already stopped".to_string(),
            });
        };
        handle.join().map_err(|_| AudioError::CaptureFailed {
            detail: "capture thread panicked unexpectedly".to_string(),
        })?
    }
}

impl Drop for CaptureHandle {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn run_capture_thread(
    target: CaptureTarget,
    stop_flag: Arc<AtomicBool>,
    peak_bits: Arc<AtomicU32>,
) -> Result<AudioBuffer, AudioError> {
    match target {
        CaptureTarget::SimulatedSine {
            freq_hz,
            sample_rate,
        } => run_simulated_sine(freq_hz, sample_rate, stop_flag, peak_bits),
        #[cfg(target_os = "windows")]
        CaptureTarget::SystemDefaultLoopback => {
            windows_wasapi::run_system_loopback(stop_flag, peak_bits)
        }
        #[cfg(target_os = "windows")]
        CaptureTarget::ProcessLoopback { pid, include_tree } => {
            windows_wasapi::run_process_loopback(pid, include_tree, stop_flag, peak_bits)
        }
        #[cfg(not(target_os = "windows"))]
        CaptureTarget::SystemDefaultLoopback | CaptureTarget::ProcessLoopback { .. } => {
            Err(AudioError::CaptureFailed {
                detail: "WASAPI loopback capture is only available on Windows 11 (or Win10 20348+); use offline file import or SimulatedSine on Linux.".to_string(),
            })
        }
    }
}

fn run_simulated_sine(
    freq_hz: f32,
    sample_rate: u32,
    stop_flag: Arc<AtomicBool>,
    peak_bits: Arc<AtomicU32>,
) -> Result<AudioBuffer, AudioError> {
    if sample_rate == 0 {
        return Err(AudioError::InvalidInput(
            "simulated capture sample rate must be greater than zero".to_string(),
        ));
    }
    let channels = 2_u16;
    let chunk_frames = (sample_rate / 50).max(64) as usize;
    let chunk_dur = Duration::from_secs_f32(chunk_frames as f32 / sample_rate as f32);
    let mut samples = Vec::new();
    let mut phase = 0.0_f32;
    let phase_inc = std::f32::consts::TAU * freq_hz / sample_rate as f32;

    while !stop_flag.load(Ordering::Relaxed) {
        let start = Instant::now();
        let mut peak = 0.0_f32;
        for _ in 0..chunk_frames {
            let s = phase.sin() * 0.4;
            phase = (phase + phase_inc) % std::f32::consts::TAU;
            peak = peak.max(s.abs());
            samples.push(s);
            samples.push(s);
        }
        peak_bits.store(peak.to_bits(), Ordering::Relaxed);
        let elapsed = start.elapsed();
        if elapsed < chunk_dur {
            thread::sleep(chunk_dur - elapsed);
        }
    }

    Ok(AudioBuffer::new(samples, sample_rate, channels))
}

#[cfg(target_os = "windows")]
mod windows_wasapi {
    use std::collections::VecDeque;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    use wasapi::{
        AudioClient, DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat,
        initialize_mta,
    };

    use crate::buffer::AudioBuffer;
    use crate::error::AudioError;

    const CAPTURE_RATE: usize = 48_000;
    const CAPTURE_CHANNELS: usize = 2;

    pub fn run_system_loopback(
        stop_flag: Arc<AtomicBool>,
        peak_bits: Arc<AtomicU32>,
    ) -> Result<AudioBuffer, AudioError> {
        initialize_mta()
            .ok()
            .map_err(|err| AudioError::CaptureFailed {
                detail: format!("failed to initialize Windows COM audio subsystem (MTA): {err}"),
            })?;

        let enumerator = DeviceEnumerator::new().map_err(|err| AudioError::CaptureFailed {
            detail: format!("failed to access Windows audio devices: {err}"),
        })?;
        let device = enumerator
            .get_default_device(Direction::Render)
            .map_err(|err| AudioError::CaptureFailed {
                detail: format!(
                    "no default Windows playback device found (verify audio output is active): {err}"
                ),
            })?;
        let mut audio_client =
            device
                .get_iaudioclient()
                .map_err(|err| AudioError::CaptureFailed {
                    detail: format!("failed to open WASAPI audio client: {err}"),
                })?;

        let desired_format = WaveFormat::new(
            32,
            32,
            SampleType::Float,
            CAPTURE_RATE,
            CAPTURE_CHANNELS,
            None,
        );
        let mode = StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: 0,
        };
        audio_client
            .initialize_client(&desired_format, Direction::Capture, mode, None)
            .map_err(|err| AudioError::CaptureFailed {
                detail: format!(
                    "failed to initialize default loopback stream (ensure playback device supports shared mode): {err}"
                ),
            })?;

        drain_client(audio_client, desired_format, stop_flag, peak_bits)
    }

    pub fn run_process_loopback(
        pid: u32,
        include_tree: bool,
        stop_flag: Arc<AtomicBool>,
        peak_bits: Arc<AtomicU32>,
    ) -> Result<AudioBuffer, AudioError> {
        initialize_mta()
            .ok()
            .map_err(|err| AudioError::CaptureFailed {
                detail: format!("failed to initialize Windows COM audio subsystem (MTA): {err}"),
            })?;

        // NOTE: Process loopback AudioClients return E_NOTIMPL for get_mixformat(),
        // get_device_period(), and is_supported(). Always supply an explicit format
        // with autoconvert enabled.
        let mut audio_client = AudioClient::new_application_loopback_client(pid, include_tree)
            .map_err(|err| AudioError::CaptureFailed {
                detail: format!(
                    "failed to open Windows Process Loopback for PID {pid} (requires Windows 11 or Windows 10 Build 20348+, and the target process must be running): {err}"
                ),
            })?;

        let desired_format = WaveFormat::new(
            32,
            32,
            SampleType::Float,
            CAPTURE_RATE,
            CAPTURE_CHANNELS,
            None,
        );
        let mode = StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: 0,
        };
        audio_client
            .initialize_client(&desired_format, Direction::Capture, mode, None)
            .map_err(|err| AudioError::CaptureFailed {
                detail: format!(
                    "failed to initialize process loopback stream for PID {pid}: {err}"
                ),
            })?;

        drain_client(audio_client, desired_format, stop_flag, peak_bits)
    }

    fn drain_client(
        audio_client: AudioClient,
        _format: WaveFormat,
        stop_flag: Arc<AtomicBool>,
        peak_bits: Arc<AtomicU32>,
    ) -> Result<AudioBuffer, AudioError> {
        let h_event =
            audio_client
                .set_get_eventhandle()
                .map_err(|err| AudioError::CaptureFailed {
                    detail: format!("failed to register WASAPI capture event handle: {err}"),
                })?;
        let capture_client =
            audio_client
                .get_audiocaptureclient()
                .map_err(|err| AudioError::CaptureFailed {
                    detail: format!("failed to open WASAPI capture client: {err}"),
                })?;

        audio_client
            .start_stream()
            .map_err(|err| AudioError::CaptureFailed {
                detail: format!("failed to start WASAPI capture stream: {err}"),
            })?;

        let mut byte_queue: VecDeque<u8> = VecDeque::new();
        let mut samples: Vec<f32> = Vec::new();
        let block_align = CAPTURE_CHANNELS * std::mem::size_of::<f32>();

        while !stop_flag.load(Ordering::Relaxed) {
            match capture_client.get_next_packet_size() {
                Ok(Some(frames)) if frames > 0 => {
                    byte_queue.reserve(frames as usize * block_align);
                    if let Err(err) = capture_client.read_from_device_to_deque(&mut byte_queue) {
                        let _ = audio_client.stop_stream();
                        return Err(AudioError::CaptureFailed {
                            detail: format!("WASAPI read failed while capturing audio: {err}"),
                        });
                    }
                    let mut chunk_peak = 0.0_f32;
                    while byte_queue.len() >= 4 {
                        let b = [
                            byte_queue.pop_front().unwrap_or(0),
                            byte_queue.pop_front().unwrap_or(0),
                            byte_queue.pop_front().unwrap_or(0),
                            byte_queue.pop_front().unwrap_or(0),
                        ];
                        let s = f32::from_le_bytes(b);
                        chunk_peak = chunk_peak.max(s.abs());
                        samples.push(s);
                    }
                    peak_bits.store(chunk_peak.to_bits(), Ordering::Relaxed);
                }
                Ok(_) => {
                    let _ = h_event.wait_for_event(50);
                }
                Err(err) => {
                    let _ = audio_client.stop_stream();
                    return Err(AudioError::CaptureFailed {
                        detail: format!(
                            "WASAPI packet query failed (playback device or target process may have closed): {err}"
                        ),
                    });
                }
            }
        }

        let _ = audio_client.stop_stream();
        Ok(AudioBuffer::new(
            samples,
            CAPTURE_RATE as u32,
            CAPTURE_CHANNELS as u16,
        ))
    }
}
