use std::fs::{self, File};
use std::path::Path;

use loopforge_audio::{AudioBuffer, resample_mono};
use loopforge_inference::{
    InferenceError, ManagedSession, ProviderPreference, format_tensor_shape,
};
use midly::num::{u4, u7, u15, u24, u28};
use midly::{
    Format, Header, MetaMessage, MidiMessage, Smf, Timing, Track, TrackEvent, TrackEventKind,
};
use ndarray::Array2;
use serde::{Deserialize, Serialize};

use crate::error::DspError;

/// Canonical 5-class ADTOF drum taxonomy mapped to General MIDI channel 9.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DrumClass {
    Kick = 0,
    Snare = 1,
    Tom = 2,
    HiHat = 3,
    Cymbal = 4,
}

impl DrumClass {
    pub const ALL: [DrumClass; 5] = [
        DrumClass::Kick,
        DrumClass::Snare,
        DrumClass::Tom,
        DrumClass::HiHat,
        DrumClass::Cymbal,
    ];

    pub fn gm_midi_note(self) -> u8 {
        match self {
            DrumClass::Kick => 36,   // Bass Drum 1
            DrumClass::Snare => 38,  // Acoustic Snare
            DrumClass::Tom => 45,    // Low Tom
            DrumClass::HiHat => 42,  // Closed Hi-Hat
            DrumClass::Cymbal => 49, // Crash Cymbal 1
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            DrumClass::Kick => "Kick",
            DrumClass::Snare => "Snare",
            DrumClass::Tom => "Tom",
            DrumClass::HiHat => "Hi-Hat",
            DrumClass::Cymbal => "Cymbal",
        }
    }
}

/// Detected drum onset event.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DrumHit {
    pub time_secs: f32,
    pub class: DrumClass,
    pub velocity: u8,
    pub confidence: f32,
}

/// Author-calibrated peak-picking thresholds for ADTOF 5-class frame probabilities.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct AdtofPeakConfig {
    pub thresholds: [f32; 5],
    pub frame_rate_hz: f32,
    pub min_ioi_secs: f32,
}

impl Default for AdtofPeakConfig {
    fn default() -> Self {
        Self {
            thresholds: [0.22, 0.24, 0.32, 0.22, 0.30],
            frame_rate_hz: 100.0,
            min_ioi_secs: 0.05,
        }
    }
}

/// Pick local-maximum peaks per drum class with minimum inter-onset-interval suppression.
pub fn pick_drum_peaks(probs_frames_x_5: &[[f32; 5]], cfg: &AdtofPeakConfig) -> Vec<DrumHit> {
    let n = probs_frames_x_5.len();
    if n == 0 || cfg.frame_rate_hz <= 0.0 {
        return Vec::new();
    }
    let min_gap_frames = (cfg.min_ioi_secs * cfg.frame_rate_hz).round().max(1.0) as usize;
    let mut hits = Vec::new();

    for (cls_idx, &drum_class) in DrumClass::ALL.iter().enumerate() {
        let thresh = cfg.thresholds[cls_idx];
        let mut last_kept: Option<usize> = None;
        for frame in 0..n {
            let p = probs_frames_x_5[frame][cls_idx];
            if p < thresh {
                continue;
            }
            let prev = if frame > 0 {
                probs_frames_x_5[frame - 1][cls_idx]
            } else {
                0.0
            };
            let next = if frame + 1 < n {
                probs_frames_x_5[frame + 1][cls_idx]
            } else {
                0.0
            };
            if p >= prev && p > next {
                if let Some(last) = last_kept
                    && frame - last < min_gap_frames
                {
                    if p > probs_frames_x_5[last][cls_idx] {
                        last_kept = Some(frame);
                        if let Some(prev_hit) = hits
                            .iter_mut()
                            .rev()
                            .find(|h: &&mut DrumHit| h.class == drum_class)
                        {
                            prev_hit.time_secs = frame as f32 / cfg.frame_rate_hz;
                            prev_hit.confidence = p;
                            prev_hit.velocity = confidence_to_velocity(p);
                        }
                    }
                    continue;
                }
                last_kept = Some(frame);
                hits.push(DrumHit {
                    time_secs: frame as f32 / cfg.frame_rate_hz,
                    class: drum_class,
                    velocity: confidence_to_velocity(p),
                    confidence: p,
                });
            }
        }
    }

    hits.sort_by(|a, b| a.time_secs.total_cmp(&b.time_secs));
    hits
}

fn confidence_to_velocity(p: f32) -> u8 {
    (48.0 + p.clamp(0.0, 1.0) * 79.0).round().clamp(1.0, 127.0) as u8
}

/// Pluggable drum transcription trait.
/// Implementations may hold single-thread-affine ONNX sessions and are intentionally not `Send`.
pub trait DrumTranscriber {
    fn id(&self) -> &'static str;
    fn transcribe(&mut self, audio: &AudioBuffer) -> Result<Vec<DrumHit>, DspError>;
}

/// ADTOF Frame_RNN ONNX drum transcriber (`CC BY-NC-SA 4.0` — non-commercial use only).
///
/// Tensor contract (`thebluescreen/adtof-drums-onnx`):
/// - Input `waveform`: `[1, samples]` `f32`, mono, 44.1 kHz, clamped to `[-1, 1]`
/// - Output `activations`: `[1, ceil(samples / 441), 5]` sigmoid probabilities at 100 fps
pub struct AdtofDrumTranscriber {
    session: ManagedSession,
    peak_cfg: AdtofPeakConfig,
}

impl AdtofDrumTranscriber {
    pub const SAMPLE_RATE: u32 = 44_100;

    pub fn load(
        model_path: &Path,
        peak_cfg: AdtofPeakConfig,
        preference: ProviderPreference,
        intra_threads: usize,
    ) -> Result<Self, DspError> {
        let session = ManagedSession::load(model_path, preference, intra_threads)?;
        Ok(Self { session, peak_cfg })
    }

    pub fn peak_config(&self) -> AdtofPeakConfig {
        self.peak_cfg
    }
}

/// Minimum 44.1 kHz mono sample count required by ADTOF (~46.4 ms, one analysis window).
pub const ADTOF_MIN_SAMPLES_44K: usize = 2_048;

/// Resample, validate minimum length, sanitize non-finite samples, and clamp to `[-1, 1]`
/// before passing audio into `ADTOF Frame_RNN`.
pub fn prepare_adtof_waveform(audio: &AudioBuffer) -> Result<Vec<f32>, DspError> {
    if audio.is_empty() {
        return Err(DspError::EmptyAudio {
            task: "drum transcription".to_string(),
        });
    }
    let mono = audio.to_mono();
    let mut mono_44k = resample_mono(&mono, audio.sample_rate, AdtofDrumTranscriber::SAMPLE_RATE)?;
    if mono_44k.len() < ADTOF_MIN_SAMPLES_44K {
        let actual_ms = mono_44k.len() as f32 * 1000.0 / AdtofDrumTranscriber::SAMPLE_RATE as f32;
        let min_ms =
            ADTOF_MIN_SAMPLES_44K as f32 * 1000.0 / AdtofDrumTranscriber::SAMPLE_RATE as f32;
        return Err(DspError::AudioTooShort {
            task: "drum transcription".to_string(),
            actual_ms,
            min_ms,
        });
    }
    for s in &mut mono_44k {
        *s = if s.is_finite() {
            s.clamp(-1.0, 1.0)
        } else {
            0.0
        };
    }
    Ok(mono_44k)
}

impl DrumTranscriber for AdtofDrumTranscriber {
    fn id(&self) -> &'static str {
        "adtof-drums"
    }

    fn transcribe(&mut self, audio: &AudioBuffer) -> Result<Vec<DrumHit>, DspError> {
        let mono_44k = prepare_adtof_waveform(audio)?;

        let input = Array2::from_shape_vec((1, mono_44k.len()), mono_44k)
            .map_err(|err| DspError::ProcessingFailed(err.to_string()))?;
        let probs = {
            let mut retried_cpu = false;
            loop {
                let run_res = (|| -> Result<Vec<[f32; 5]>, InferenceError> {
                    let tensor = ort::value::TensorRef::from_array_view(&input).map_err(|err| {
                        InferenceError::execution_failed("ADTOF input tensor creation", err)
                    })?;
                    let outputs = self
                        .session
                        .session_mut()
                        .run(ort::inputs!["waveform" => tensor])
                        .map_err(|err| {
                            InferenceError::execution_failed("ADTOF drum transcription", err)
                        })?;
                    let (shape, values) = outputs["activations"]
                        .try_extract_tensor::<f32>()
                        .map_err(|err| {
                            InferenceError::execution_failed("ADTOF output extraction", err)
                        })?;
                    if shape.len() != 3 || shape[0] != 1 || shape[2] != 5 {
                        return Err(InferenceError::invalid_shape(
                            "ADTOF drum activations",
                            "1 × frames × 5",
                            format_tensor_shape(shape.as_ref()),
                        ));
                    }
                    let frames = shape[1] as usize;
                    let mut p = Vec::with_capacity(frames);
                    for f in 0..frames {
                        let base = f * 5;
                        p.push([
                            values[base],
                            values[base + 1],
                            values[base + 2],
                            values[base + 3],
                            values[base + 4],
                        ]);
                    }
                    Ok(p)
                })();
                match run_res {
                    Ok(p) => break p,
                    Err(err)
                        if !retried_cpu
                            && matches!(err, InferenceError::ExecutionFailed { .. })
                            && self.session.fallback_to_cpu().unwrap_or(false) =>
                    {
                        retried_cpu = true;
                    }
                    Err(err) => return Err(err.into()),
                }
            }
        };
        Ok(pick_drum_peaks(&probs, &self.peak_cfg))
    }
}

/// Export detected drum hits to a Standard MIDI File (Format 0, 480 TPQN, GM channel 9) atomically.
pub fn write_drums_midi(hits: &[DrumHit], bpm: f32, path: &Path) -> Result<(), DspError> {
    if bpm <= 0.0 || !bpm.is_finite() {
        return Err(DspError::InvalidInput(
            "BPM must be a positive finite number".to_string(),
        ));
    }
    let tpqn = 480_u16;
    let ticks_per_sec = tpqn as f32 * (bpm / 60.0);
    let note_len_ticks = (tpqn as f32 * 0.125).round().max(10.0) as u32;
    let tempo_us = (60_000_000.0 / bpm).round().clamp(1.0, 16_777_215.0) as u32;

    let mut abs_events: Vec<(u32, u8, MidiMessage)> = Vec::with_capacity(hits.len() * 2);
    for hit in hits {
        let start_tick = (hit.time_secs.max(0.0) * ticks_per_sec).round() as u32;
        let end_tick = start_tick + note_len_ticks;
        let key = u7::new(hit.class.gm_midi_note().min(127));
        let vel = u7::new(hit.velocity.clamp(1, 127));
        abs_events.push((start_tick, 1, MidiMessage::NoteOn { key, vel }));
        abs_events.push((
            end_tick,
            0,
            MidiMessage::NoteOff {
                key,
                vel: u7::new(0),
            },
        ));
    }
    abs_events.sort_by_key(|(tick, order, _)| (*tick, *order));

    let mut track: Track<'_> = vec![TrackEvent {
        delta: u28::new(0),
        kind: TrackEventKind::Meta(MetaMessage::Tempo(u24::new(tempo_us))),
    }];

    let mut last_tick = 0_u32;
    let drum_channel = u4::new(9); // GM percussion channel 10 (0-indexed = 9)
    for (tick, _, message) in abs_events {
        let delta = tick.saturating_sub(last_tick);
        last_tick = tick;
        track.push(TrackEvent {
            delta: u28::new(delta),
            kind: TrackEventKind::Midi {
                channel: drum_channel,
                message,
            },
        });
    }
    track.push(TrackEvent {
        delta: u28::new(0),
        kind: TrackEventKind::Meta(MetaMessage::EndOfTrack),
    });

    write_smf_atomic(
        Smf {
            header: Header::new(Format::SingleTrack, Timing::Metrical(u15::new(tpqn))),
            tracks: vec![track],
        },
        path,
    )
}

pub(crate) fn write_smf_atomic(smf: Smf<'_>, path: &Path) -> Result<(), DspError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| DspError::MidiIo {
            path: path.display().to_string(),
            detail: err.to_string(),
        })?;
    }
    let tmp = path.with_extension("mid.tmp");
    let res = File::create(&tmp)
        .map_err(|err| err.to_string())
        .and_then(|mut f| smf.write_std(&mut f).map_err(|err| err.to_string()));
    if let Err(detail) = res {
        let _ = fs::remove_file(&tmp);
        return Err(DspError::MidiIo {
            path: path.display().to_string(),
            detail,
        });
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(DspError::MidiIo {
            path: path.display().to_string(),
            detail: format!("failed to finalize MIDI file atomically: {err}"),
        });
    }
    Ok(())
}
