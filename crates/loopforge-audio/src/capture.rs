use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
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
    #[serde(default)]
    pub has_audio_session: bool,
    #[serde(default)]
    pub is_active_audio: bool,
    #[serde(default)]
    pub child_count: usize,
    #[serde(default)]
    pub is_system: bool,
}

const SYSTEM_PROCESS_NAMES: &[&str] = &[
    "svchost.exe",
    "conhost.exe",
    "csrss.exe",
    "smss.exe",
    "services.exe",
    "lsass.exe",
    "wininit.exe",
    "winlogon.exe",
    "dwm.exe",
    "fontdrvhost.exe",
    "dllhost.exe",
    "sihost.exe",
    "taskhostw.exe",
    "ctfmon.exe",
    "wmiprvse.exe",
    "spoolsv.exe",
    "runtimebroker.exe",
    "searchhost.exe",
    "searchindexer.exe",
    "searchapp.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "textinputhost.exe",
    "securityhealthservice.exe",
    "securityhealthsystray.exe",
    "msmpeng.exe",
    "nissrv.exe",
    "audiodg.exe",
    "system",
    "registry",
    "idle",
    "memory compression",
    "nvcontainer.exe",
    "nvdisplay.container.exe",
    "widgetservice.exe",
    "widgets.exe",
    "smartscreen.exe",
    "applicationframehost.exe",
    "backgroundtaskhost.exe",
    "lockapp.exe",
    "useroobebroker.exe",
    "aggregatorhost.exe",
    "dashost.exe",
    "msedgewebview2.exe",
];

const KNOWN_MEDIA_TOKENS: &[&str] = &[
    "qqmusic",
    "cloudmusic",
    "kugou",
    "kwmusic",
    "spotify",
    "applemusic",
    "foobar2000",
    "potplayer",
    "vlc",
    "mpv",
    "chrome",
    "msedge",
    "firefox",
    "bilibili",
    "obs64",
    "discord",
    "steam",
];

fn is_system_process_name(name_lower: &str) -> bool {
    SYSTEM_PROCESS_NAMES.contains(&name_lower)
}

fn is_known_media_app(name_lower: &str) -> bool {
    if name_lower == "msedgewebview2.exe" {
        return false;
    }
    KNOWN_MEDIA_TOKENS
        .iter()
        .any(|tok| name_lower.contains(tok))
}

/// Rank and group raw OS processes using Windows WASAPI audio-session PIDs.
///
/// - PIDs owning an active or inactive audio session are always preserved verbatim.
/// - Other processes sharing the same executable name in a parent-child tree collapse to their
///   root PID so multi-process apps (browsers, Electron players) do not flood the picker.
/// - Results are ordered: active audio sessions -> inactive audio sessions -> known media/browser
///   apps -> other user apps -> system daemons.
pub fn rank_and_group_processes(
    raw: &[(u32, Option<u32>, String)],
    active_audio_pids: &HashSet<u32>,
    inactive_audio_pids: &HashSet<u32>,
) -> Vec<AudioProcessInfo> {
    let mut by_pid: HashMap<u32, (Option<u32>, String, String)> = HashMap::new();
    for (pid, parent, name) in raw {
        if *pid == 0 || name.is_empty() {
            continue;
        }
        by_pid.insert(*pid, (*parent, name.clone(), name.to_lowercase()));
    }

    let mut entries: HashMap<u32, AudioProcessInfo> = HashMap::new();

    // Always emit exact audio-session PIDs so Process Loopback hits the real rendering process.
    for (&pid, (_, name, name_lower)) in &by_pid {
        let is_active = active_audio_pids.contains(&pid);
        let is_inactive = inactive_audio_pids.contains(&pid);
        if is_active || is_inactive {
            entries.insert(
                pid,
                AudioProcessInfo {
                    pid,
                    name: name.clone(),
                    has_audio_session: true,
                    is_active_audio: is_active,
                    child_count: 0,
                    is_system: is_system_process_name(name_lower),
                },
            );
        }
    }

    // Collapse remaining processes onto their highest same-name ancestor.
    for (&pid, (_, _, name_lower)) in &by_pid {
        if entries.contains_key(&pid) {
            continue;
        }
        let mut root = pid;
        let mut visited = HashSet::new();
        visited.insert(pid);
        while let Some((Some(parent_pid), _, _)) = by_pid.get(&root) {
            if !visited.insert(*parent_pid) {
                break;
            }
            match by_pid.get(parent_pid) {
                Some((_, _, parent_name_lower)) if parent_name_lower == name_lower => {
                    root = *parent_pid;
                }
                _ => break,
            }
        }
        if root == pid {
            let (_, name, nl) = &by_pid[&pid];
            entries.entry(pid).or_insert_with(|| AudioProcessInfo {
                pid,
                name: name.clone(),
                has_audio_session: false,
                is_active_audio: false,
                child_count: 0,
                is_system: is_system_process_name(nl),
            });
        } else {
            let (_, root_name, root_nl) = &by_pid[&root];
            let entry = entries.entry(root).or_insert_with(|| AudioProcessInfo {
                pid: root,
                name: root_name.clone(),
                has_audio_session: false,
                is_active_audio: false,
                child_count: 0,
                is_system: is_system_process_name(root_nl),
            });
            entry.child_count += 1;
        }
    }

    let mut list: Vec<AudioProcessInfo> = entries.into_values().collect();
    list.sort_by(|a, b| {
        let a_lower = a.name.to_lowercase();
        let b_lower = b.name.to_lowercase();
        (
            !a.is_active_audio,
            !a.has_audio_session,
            !is_known_media_app(&a_lower),
            a.is_system,
            a_lower,
            a.pid,
        )
            .cmp(&(
                !b.is_active_audio,
                !b.has_audio_session,
                !is_known_media_app(&b_lower),
                b.is_system,
                b_lower,
                b.pid,
            ))
    });
    list
}

/// Filter ranked processes by search query (name or PID) and whether to display system daemons.
/// Processes owning an active or inactive audio session remain visible even when system daemons
/// are hidden.
pub fn filter_processes<'a>(
    procs: &'a [AudioProcessInfo],
    query: &str,
    include_system: bool,
) -> Vec<&'a AudioProcessInfo> {
    let q = query.trim().to_lowercase();
    procs
        .iter()
        .filter(|p| {
            if !q.is_empty() {
                return p.name.to_lowercase().contains(&q) || p.pid.to_string().contains(&q);
            }
            include_system || !p.is_system || p.has_audio_session
        })
        .collect()
}

/// Enumerate candidate processes for Windows Process Loopback capture, prioritizing active
/// WASAPI audio sessions. Returns an empty list on non-Windows platforms.
pub fn list_capturable_processes() -> Vec<AudioProcessInfo> {
    #[cfg(target_os = "windows")]
    {
        use sysinfo::{ProcessRefreshKind, RefreshKind, System};
        let (active_audio_pids, inactive_audio_pids) =
            windows_wasapi::enumerate_audio_session_pids();
        let refreshes = RefreshKind::nothing().with_processes(ProcessRefreshKind::nothing());
        let system = System::new_with_specifics(refreshes);
        let raw: Vec<(u32, Option<u32>, String)> = system
            .processes()
            .iter()
            .map(|(pid, proc_info)| {
                (
                    pid.as_u32(),
                    proc_info.parent().map(|p| p.as_u32()),
                    proc_info.name().to_string_lossy().into_owned(),
                )
            })
            .collect();
        rank_and_group_processes(&raw, &active_audio_pids, &inactive_audio_pids)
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
    captured_frames: Arc<AtomicU64>,
    sample_rate: Arc<AtomicU32>,
    started_at: Instant,
    worker: Option<JoinHandle<Result<AudioBuffer, AudioError>>>,
}

impl CaptureHandle {
    /// Start capturing from `target` on a dedicated worker thread.
    pub fn start(target: CaptureTarget) -> Result<Self, AudioError> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let peak_bits = Arc::new(AtomicU32::new(0.0_f32.to_bits()));
        let captured_frames = Arc::new(AtomicU64::new(0));
        let initial_sr = match target {
            CaptureTarget::SimulatedSine { sample_rate, .. } => sample_rate,
            CaptureTarget::SystemDefaultLoopback | CaptureTarget::ProcessLoopback { .. } => 48_000,
        };
        let sample_rate = Arc::new(AtomicU32::new(initial_sr));
        let started_at = Instant::now();

        let thread_stop = Arc::clone(&stop_flag);
        let thread_peak = Arc::clone(&peak_bits);
        let thread_frames = Arc::clone(&captured_frames);
        let thread_sr = Arc::clone(&sample_rate);

        let worker = thread::Builder::new()
            .name("loopforge-capture".to_string())
            .spawn(move || {
                run_capture_thread(target, thread_stop, thread_peak, thread_frames, thread_sr)
            })
            .map_err(|err| AudioError::CaptureFailed {
                detail: format!("failed to spawn capture thread: {err}"),
            })?;

        Ok(Self {
            stop_flag,
            peak_bits,
            captured_frames,
            sample_rate,
            started_at,
            worker: Some(worker),
        })
    }

    /// Most recent instantaneous peak amplitude in `[0.0, 1.0+]`.
    pub fn live_peak(&self) -> f32 {
        f32::from_bits(self.peak_bits.load(Ordering::Relaxed))
    }

    /// Actual captured audio duration in seconds based on received PCM frames.
    pub fn captured_secs(&self) -> f32 {
        let sr = self.sample_rate.load(Ordering::Relaxed);
        if sr == 0 {
            return 0.0;
        }
        self.captured_frames.load(Ordering::Relaxed) as f32 / sr as f32
    }

    /// Wall-clock duration elapsed since capture started.
    pub fn wall_elapsed_secs(&self) -> f32 {
        self.started_at.elapsed().as_secs_f32()
    }

    /// Current capture sample rate in Hz.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate.load(Ordering::Relaxed)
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
    captured_frames: Arc<AtomicU64>,
    sample_rate_out: Arc<AtomicU32>,
) -> Result<AudioBuffer, AudioError> {
    match target {
        CaptureTarget::SimulatedSine {
            freq_hz,
            sample_rate,
        } => run_simulated_sine(
            freq_hz,
            sample_rate,
            stop_flag,
            peak_bits,
            captured_frames,
            sample_rate_out,
        ),
        #[cfg(target_os = "windows")]
        CaptureTarget::SystemDefaultLoopback => windows_wasapi::run_system_loopback(
            stop_flag,
            peak_bits,
            captured_frames,
            sample_rate_out,
        ),
        #[cfg(target_os = "windows")]
        CaptureTarget::ProcessLoopback { pid, include_tree } => {
            windows_wasapi::run_process_loopback(
                pid,
                include_tree,
                stop_flag,
                peak_bits,
                captured_frames,
                sample_rate_out,
            )
        }
        #[cfg(not(target_os = "windows"))]
        CaptureTarget::SystemDefaultLoopback | CaptureTarget::ProcessLoopback { .. } => {
            let _ = (captured_frames, sample_rate_out);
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
    captured_frames: Arc<AtomicU64>,
    sample_rate_out: Arc<AtomicU32>,
) -> Result<AudioBuffer, AudioError> {
    if sample_rate == 0 {
        return Err(AudioError::InvalidInput(
            "simulated capture sample rate must be greater than zero".to_string(),
        ));
    }
    sample_rate_out.store(sample_rate, Ordering::Relaxed);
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
        captured_frames.fetch_add(chunk_frames as u64, Ordering::Relaxed);
        let elapsed = start.elapsed();
        if elapsed < chunk_dur {
            thread::sleep(chunk_dur - elapsed);
        }
    }

    Ok(AudioBuffer::new(samples, sample_rate, channels))
}

#[cfg(target_os = "windows")]
mod windows_wasapi {
    use std::collections::{HashSet, VecDeque};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
    use std::thread;

    use wasapi::{
        AudioClient, DeviceEnumerator, Direction, SampleType, SessionState, StreamMode, WaveFormat,
        initialize_mta,
    };

    use crate::buffer::AudioBuffer;
    use crate::error::AudioError;

    const CAPTURE_RATE: usize = 48_000;
    const CAPTURE_CHANNELS: usize = 2;

    /// Query active and inactive WASAPI audio sessions on a short-lived MTA thread so COM state
    /// never conflicts with `eframe`'s STA UI thread.
    pub fn enumerate_audio_session_pids() -> (HashSet<u32>, HashSet<u32>) {
        thread::spawn(|| {
            let mut active = HashSet::new();
            let mut inactive = HashSet::new();
            let _ = initialize_mta();
            let Ok(enumerator) = DeviceEnumerator::new() else {
                return (active, inactive);
            };
            let Ok(device) = enumerator.get_default_device(Direction::Render) else {
                return (active, inactive);
            };
            let Ok(manager) = device.get_iaudiosessionmanager() else {
                return (active, inactive);
            };
            let Ok(sessions) = manager.get_audiosessionenumerator() else {
                return (active, inactive);
            };
            for session in (&sessions).into_iter().flatten() {
                let Ok(pid) = session.get_process_id() else {
                    continue;
                };
                if pid == 0 {
                    continue;
                }
                match session.get_state() {
                    Ok(SessionState::Active) => {
                        active.insert(pid);
                    }
                    Ok(SessionState::Inactive) => {
                        inactive.insert(pid);
                    }
                    _ => {}
                }
            }
            (active, inactive)
        })
        .join()
        .unwrap_or_default()
    }

    pub fn run_system_loopback(
        stop_flag: Arc<AtomicBool>,
        peak_bits: Arc<AtomicU32>,
        captured_frames: Arc<AtomicU64>,
        sample_rate_out: Arc<AtomicU32>,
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

        drain_client(
            audio_client,
            desired_format,
            stop_flag,
            peak_bits,
            captured_frames,
            sample_rate_out,
        )
    }

    pub fn run_process_loopback(
        pid: u32,
        include_tree: bool,
        stop_flag: Arc<AtomicBool>,
        peak_bits: Arc<AtomicU32>,
        captured_frames: Arc<AtomicU64>,
        sample_rate_out: Arc<AtomicU32>,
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

        drain_client(
            audio_client,
            desired_format,
            stop_flag,
            peak_bits,
            captured_frames,
            sample_rate_out,
        )
    }

    fn drain_client(
        audio_client: AudioClient,
        _format: WaveFormat,
        stop_flag: Arc<AtomicBool>,
        peak_bits: Arc<AtomicU32>,
        captured_frames: Arc<AtomicU64>,
        sample_rate_out: Arc<AtomicU32>,
    ) -> Result<AudioBuffer, AudioError> {
        sample_rate_out.store(CAPTURE_RATE as u32, Ordering::Relaxed);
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
                    let mut added_samples = 0_usize;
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
                        added_samples += 1;
                    }
                    peak_bits.store(chunk_peak.to_bits(), Ordering::Relaxed);
                    captured_frames
                        .fetch_add((added_samples / CAPTURE_CHANNELS) as u64, Ordering::Relaxed);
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
