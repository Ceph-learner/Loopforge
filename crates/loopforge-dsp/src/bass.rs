use std::f32::consts::TAU;
use std::path::Path;

use loopforge_audio::{AudioBuffer, resample_mono};
use midly::num::{u4, u7, u15, u24, u28};
use midly::{
    Format, Header, MetaMessage, MidiMessage, Smf, Timing, Track, TrackEvent, TrackEventKind,
};
use rustfft::{FftPlanner, num_complex::Complex};
use serde::{Deserialize, Serialize};

use crate::drums::write_smf_atomic;
use crate::error::DspError;

/// A single frame emitted by the pYIN + Viterbi bass pitch tracker.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PitchFrame {
    pub time_secs: f32,
    /// `None` when unvoiced.
    pub freq_hz: Option<f32>,
    pub voiced_prob: f32,
    pub rms: f32,
}

/// Transcribed discrete bass MIDI note.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BassNote {
    pub start_secs: f32,
    pub duration_secs: f32,
    pub midi_note: u8,
    pub velocity: u8,
    pub confidence: f32,
}

/// Configuration for the clean-room Rust pYIN + Viterbi F0 tracker.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PyinConfig {
    pub sample_rate: u32,
    pub frame_len: usize,
    pub hop_len: usize,
    pub fmin_hz: f32,
    pub fmax_hz: f32,
    pub yin_threshold: f32,
    pub min_rms: f32,
}

impl Default for PyinConfig {
    fn default() -> Self {
        Self {
            sample_rate: 22_050,
            frame_len: 2_048,
            hop_len: 256,
            fmin_hz: 41.203_44, // E1
            fmax_hz: 391.995_4, // G4
            yin_threshold: 0.15,
            min_rms: 0.015,
        }
    }
}

/// Configuration for spectral-flux onset + confidence-gradient note segmentation (no `madmom`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct BassSegmentConfig {
    pub min_note_secs: f32,
    pub onset_flux_thresh: f32,
    pub pitch_change_semitones: f32,
    pub confidence_drop_thresh: f32,
}

impl Default for BassSegmentConfig {
    fn default() -> Self {
        Self {
            min_note_secs: 0.06,
            onset_flux_thresh: 0.35,
            pitch_change_semitones: 0.65,
            confidence_drop_thresh: 0.35,
        }
    }
}

/// Pure-Rust pYIN candidate generation + Viterbi smoothing over a bass pitch lattice.
pub fn track_bass_f0(mono: &[f32], cfg: &PyinConfig) -> Vec<PitchFrame> {
    if mono.len() < cfg.frame_len || cfg.hop_len == 0 || cfg.sample_rate == 0 {
        return Vec::new();
    }
    let min_tau = ((cfg.sample_rate as f32 / cfg.fmax_hz).floor() as usize).max(2);
    let max_tau =
        ((cfg.sample_rate as f32 / cfg.fmin_hz).ceil() as usize).min(cfg.frame_len / 2 - 1);
    if min_tau >= max_tau {
        return Vec::new();
    }

    // State grid: 1 semitone/bin * 3 subdivisions (33 cent resolution) + final unvoiced state.
    let n_bins = ((cfg.fmax_hz / cfg.fmin_hz).log2() * 36.0).ceil() as usize + 1;
    let unvoiced_state = n_bins;
    let n_states = n_bins + 1;

    let n_frames = 1 + (mono.len() - cfg.frame_len) / cfg.hop_len;
    let mut rms_per_frame = Vec::with_capacity(n_frames);
    let mut emission_log = vec![vec![-12.0_f32; n_states]; n_frames];

    // Beta-like threshold distribution approximating pYIN probabilistic dip weighting.
    let thresholds = [0.05_f32, 0.10, 0.15, 0.20, 0.25, 0.35];
    let mut cmnd = vec![0.0_f32; max_tau + 2];

    for (frame_idx, emit) in emission_log.iter_mut().enumerate() {
        let start = frame_idx * cfg.hop_len;
        let frame = &mono[start..start + cfg.frame_len];
        let rms = (frame.iter().map(|&s| s * s).sum::<f32>() / frame.len() as f32).sqrt();
        rms_per_frame.push(rms);

        if rms < cfg.min_rms {
            emit[unvoiced_state] = 0.0;
            continue;
        }

        // Compute YIN cumulative mean normalized difference function (CMNDF).
        cmnd[0] = 1.0;
        let mut running_sum = 0.0_f32;
        let win = cfg.frame_len / 2;
        for (tau, slot) in cmnd.iter_mut().enumerate().take(max_tau + 2).skip(1) {
            let mut diff = 0.0_f32;
            for i in 0..win {
                let d = frame[i] - frame[i + tau];
                diff += d * d;
            }
            running_sum += diff;
            *slot = if running_sum > 1e-12 {
                diff * tau as f32 / running_sum
            } else {
                1.0
            };
        }

        // Collect local minima across the bass lag range and score them probabilistically.
        let mut bin_probs = vec![0.0_f32; n_bins];
        for tau in min_tau..=max_tau {
            if cmnd[tau] < cmnd[tau - 1] && cmnd[tau] <= cmnd[tau + 1] {
                let mut weight = 0.0_f32;
                for &th in &thresholds {
                    if cmnd[tau] < th {
                        weight += 1.0 / thresholds.len() as f32;
                    }
                }
                if cmnd[tau] < cfg.yin_threshold * 1.6 {
                    weight = weight.max((1.0 - cmnd[tau]).clamp(0.0, 1.0) * 0.6);
                }
                if weight <= 0.0 {
                    continue;
                }
                // Parabolic interpolation for sub-sample lag precision.
                let denom = cmnd[tau - 1] - 2.0 * cmnd[tau] + cmnd[tau + 1];
                let delta = if denom.abs() > 1e-6 {
                    (0.5 * (cmnd[tau - 1] - cmnd[tau + 1]) / denom).clamp(-0.5, 0.5)
                } else {
                    0.0
                };
                let refined_tau = tau as f32 + delta;
                let freq = cfg.sample_rate as f32 / refined_tau;
                if freq >= cfg.fmin_hz && freq <= cfg.fmax_hz {
                    let bin = ((freq / cfg.fmin_hz).log2() * 36.0).round() as usize;
                    if bin < n_bins {
                        bin_probs[bin] = bin_probs[bin].max(weight);
                    }
                }
            }
        }

        let max_voiced = bin_probs.iter().copied().fold(0.0_f32, f32::max);
        let unvoiced_prob = (1.0 - max_voiced).clamp(0.01, 0.99);
        emit[unvoiced_state] = unvoiced_prob.ln();
        for (b, &p) in bin_probs.iter().enumerate() {
            emit[b] = p.max(1e-5).ln();
        }
    }

    // Viterbi decoding encouraging pitch smoothness and state persistence.
    let mut prev_dp = emission_log[0].clone();
    let mut backptr = vec![vec![unvoiced_state; n_states]; n_frames];
    let stay_unvoiced = (0.85_f32).ln();
    let enter_voiced = (0.15_f32).ln();
    let leave_voiced = (0.08_f32).ln();

    for t in 1..n_frames {
        let mut curr_dp = vec![f32::NEG_INFINITY; n_states];
        let mut best_voiced_prev = f32::NEG_INFINITY;
        let mut best_voiced_idx = unvoiced_state;
        for (s, &score) in prev_dp.iter().enumerate().take(n_bins) {
            if score > best_voiced_prev {
                best_voiced_prev = score;
                best_voiced_idx = s;
            }
        }

        // Unvoiced target state.
        let from_u = prev_dp[unvoiced_state] + stay_unvoiced;
        let from_v = best_voiced_prev + leave_voiced;
        if from_u >= from_v {
            curr_dp[unvoiced_state] = from_u + emission_log[t][unvoiced_state];
            backptr[t][unvoiced_state] = unvoiced_state;
        } else {
            curr_dp[unvoiced_state] = from_v + emission_log[t][unvoiced_state];
            backptr[t][unvoiced_state] = best_voiced_idx;
        }

        // Voiced pitch target states (search +/- 12 semitones = +/- 36 bins for efficiency).
        for s in 0..n_bins {
            let mut best = prev_dp[unvoiced_state] + enter_voiced;
            let mut best_p = unvoiced_state;
            let lo = s.saturating_sub(36);
            let hi = (s + 36).min(n_bins - 1);
            for (p, &prev_score) in prev_dp.iter().enumerate().take(hi + 1).skip(lo) {
                let dist = s.abs_diff(p) as f32;
                let trans = -0.06 * dist - 0.05;
                let cand = prev_score + trans;
                if cand > best {
                    best = cand;
                    best_p = p;
                }
            }
            curr_dp[s] = best + emission_log[t][s];
            backptr[t][s] = best_p;
        }
        prev_dp = curr_dp;
    }

    // Backtrack optimal path.
    let mut path = vec![unvoiced_state; n_frames];
    let mut best_last = 0;
    for s in 1..n_states {
        if prev_dp[s] > prev_dp[best_last] {
            best_last = s;
        }
    }
    path[n_frames - 1] = best_last;
    for t in (1..n_frames).rev() {
        path[t - 1] = backptr[t][path[t]];
    }

    path.into_iter()
        .enumerate()
        .map(|(t, state)| {
            let time_secs = (t * cfg.hop_len + cfg.frame_len / 2) as f32 / cfg.sample_rate as f32;
            let rms = rms_per_frame[t];
            if state == unvoiced_state {
                PitchFrame {
                    time_secs,
                    freq_hz: None,
                    voiced_prob: 0.0,
                    rms,
                }
            } else {
                let freq = cfg.fmin_hz * 2.0_f32.powf(state as f32 / 36.0);
                let vp = emission_log[t][state].exp().clamp(0.0, 1.0);
                PitchFrame {
                    time_secs,
                    freq_hz: Some(freq),
                    voiced_prob: vp,
                    rms,
                }
            }
        })
        .collect()
}

/// Segment bass pitch frames into discrete MIDI notes using pure-Rust spectral-flux onset
/// detection plus voicing-confidence gradient and pitch-jump boundaries (zero `madmom`).
pub fn segment_bass_notes(
    mono: &[f32],
    frames: &[PitchFrame],
    pyin_cfg: &PyinConfig,
    seg_cfg: &BassSegmentConfig,
) -> Vec<BassNote> {
    if frames.is_empty() {
        return Vec::new();
    }
    let onset_flux = compute_spectral_flux(mono, pyin_cfg.frame_len, pyin_cfg.hop_len);
    let max_flux = onset_flux.iter().copied().fold(0.0_f32, f32::max).max(1e-6);
    let frame_step = pyin_cfg.hop_len as f32 / pyin_cfg.sample_rate as f32;

    let mut notes = Vec::new();
    let mut cur_start: Option<usize> = None;
    let mut cur_midis: Vec<f32> = Vec::new();
    let mut cur_confs: Vec<f32> = Vec::new();
    let mut cur_rms: Vec<f32> = Vec::new();

    let flush = |start_opt: &mut Option<usize>,
                 end_idx: usize,
                 midis: &mut Vec<f32>,
                 confs: &mut Vec<f32>,
                 rms_vals: &mut Vec<f32>,
                 out: &mut Vec<BassNote>| {
        if let Some(start) = start_opt.take()
            && !midis.is_empty()
        {
            let dur = (end_idx.saturating_sub(start)) as f32 * frame_step;
            if dur >= seg_cfg.min_note_secs {
                midis.sort_by(|a, b| a.total_cmp(b));
                let median_midi = midis[midis.len() / 2].round().clamp(24.0, 72.0) as u8;
                let mean_conf = confs.iter().sum::<f32>() / confs.len() as f32;
                let peak_rms = rms_vals.iter().copied().fold(0.0_f32, f32::max);
                let velocity = (40.0 + peak_rms.clamp(0.0, 0.8) * 105.0)
                    .round()
                    .clamp(24.0, 127.0) as u8;
                out.push(BassNote {
                    start_secs: frames[start].time_secs,
                    duration_secs: dur,
                    midi_note: median_midi,
                    velocity,
                    confidence: mean_conf,
                });
            }
        }
        midis.clear();
        confs.clear();
        rms_vals.clear();
    };

    for (i, frame) in frames.iter().enumerate() {
        let Some(freq) = frame.freq_hz else {
            flush(
                &mut cur_start,
                i,
                &mut cur_midis,
                &mut cur_confs,
                &mut cur_rms,
                &mut notes,
            );
            continue;
        };

        let midi = 69.0 + 12.0 * (freq / 440.0).log2();
        let flux_norm = onset_flux.get(i).copied().unwrap_or(0.0) / max_flux;
        let prev_conf = if i > 0 {
            frames[i - 1].voiced_prob
        } else {
            0.0
        };
        let conf_dip = prev_conf - frame.voiced_prob > seg_cfg.confidence_drop_thresh;

        let pitch_jump = if let Some(&last_m) = cur_midis.last() {
            (midi - last_m).abs() >= seg_cfg.pitch_change_semitones
        } else {
            false
        };

        let note_len_so_far = cur_start
            .map(|s| (i - s) as f32 * frame_step)
            .unwrap_or(0.0);
        let re_attack = cur_start.is_some()
            && note_len_so_far >= seg_cfg.min_note_secs
            && flux_norm >= seg_cfg.onset_flux_thresh;

        if cur_start.is_some() && (pitch_jump || re_attack || conf_dip) {
            flush(
                &mut cur_start,
                i,
                &mut cur_midis,
                &mut cur_confs,
                &mut cur_rms,
                &mut notes,
            );
        }

        if cur_start.is_none() {
            cur_start = Some(i);
        }
        cur_midis.push(midi);
        cur_confs.push(frame.voiced_prob);
        cur_rms.push(frame.rms);
    }

    flush(
        &mut cur_start,
        frames.len(),
        &mut cur_midis,
        &mut cur_confs,
        &mut cur_rms,
        &mut notes,
    );
    notes
}

fn compute_spectral_flux(mono: &[f32], frame_len: usize, hop_len: usize) -> Vec<f32> {
    if mono.len() < frame_len || hop_len == 0 {
        return Vec::new();
    }
    let n_frames = 1 + (mono.len() - frame_len) / hop_len;
    let n_bins = frame_len / 2 + 1;
    let window: Vec<f32> = (0..frame_len)
        .map(|n| 0.5 - 0.5 * (TAU * n as f32 / frame_len as f32).cos())
        .collect();
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(frame_len);
    let mut buf = vec![Complex::new(0.0_f32, 0.0_f32); frame_len];
    let mut prev_mag = vec![0.0_f32; n_bins];
    let mut flux = Vec::with_capacity(n_frames);

    for f in 0..n_frames {
        let start = f * hop_len;
        for i in 0..frame_len {
            buf[i] = Complex::new(mono[start + i] * window[i], 0.0);
        }
        fft.process(&mut buf);
        let mut frame_flux = 0.0_f32;
        for (k, prev) in prev_mag.iter_mut().enumerate() {
            let mag = buf[k].norm().ln_1p();
            let diff = mag - *prev;
            if diff > 0.0 {
                frame_flux += diff;
            }
            *prev = mag;
        }
        flux.push(frame_flux);
    }
    flux
}

/// High-level pure-Rust bass transcription runner (no external model or `madmom` required).
#[derive(Debug, Clone, Default)]
pub struct BassTranscriber {
    pub pyin: PyinConfig,
    pub segment: BassSegmentConfig,
}

impl BassTranscriber {
    pub fn transcribe(&self, audio: &AudioBuffer) -> Result<Vec<BassNote>, DspError> {
        if audio.is_empty() {
            return Err(DspError::EmptyAudio {
                task: "bass transcription".to_string(),
            });
        }
        let mono = audio.to_mono();
        let mut mono_22k = resample_mono(&mono, audio.sample_rate, self.pyin.sample_rate)?;
        if mono_22k.len() < self.pyin.frame_len {
            let actual_ms = mono_22k.len() as f32 * 1000.0 / self.pyin.sample_rate as f32;
            let min_ms = self.pyin.frame_len as f32 * 1000.0 / self.pyin.sample_rate as f32;
            return Err(DspError::AudioTooShort {
                task: "bass transcription".to_string(),
                actual_ms,
                min_ms,
            });
        }
        for s in &mut mono_22k {
            if !s.is_finite() {
                *s = 0.0;
            }
        }
        let frames = track_bass_f0(&mono_22k, &self.pyin);
        Ok(segment_bass_notes(
            &mono_22k,
            &frames,
            &self.pyin,
            &self.segment,
        ))
    }
}

/// Export transcribed bass notes to a Standard MIDI File (Format 0, GM Electric Bass Finger #33).
pub fn write_bass_midi(notes: &[BassNote], bpm: f32, path: &Path) -> Result<(), DspError> {
    if bpm <= 0.0 || !bpm.is_finite() {
        return Err(DspError::InvalidInput(
            "BPM must be a positive finite number".to_string(),
        ));
    }
    let tpqn = 480_u16;
    let ticks_per_sec = tpqn as f32 * (bpm / 60.0);
    let tempo_us = (60_000_000.0 / bpm).round().clamp(1.0, 16_777_215.0) as u32;

    let mut abs_events: Vec<(u32, u8, MidiMessage)> = Vec::with_capacity(notes.len() * 2);
    for note in notes {
        let start_tick = (note.start_secs.max(0.0) * ticks_per_sec).round() as u32;
        let dur_ticks = (note.duration_secs.max(0.02) * ticks_per_sec)
            .round()
            .max(1.0) as u32;
        let key = u7::new(note.midi_note.min(127));
        let vel = u7::new(note.velocity.clamp(1, 127));
        abs_events.push((start_tick, 1, MidiMessage::NoteOn { key, vel }));
        abs_events.push((
            start_tick + dur_ticks,
            0,
            MidiMessage::NoteOff {
                key,
                vel: u7::new(0),
            },
        ));
    }
    abs_events.sort_by_key(|(tick, order, _)| (*tick, *order));

    let bass_channel = u4::new(0);
    let mut track: Track<'_> = vec![
        TrackEvent {
            delta: u28::new(0),
            kind: TrackEventKind::Meta(MetaMessage::Tempo(u24::new(tempo_us))),
        },
        TrackEvent {
            delta: u28::new(0),
            kind: TrackEventKind::Midi {
                channel: bass_channel,
                message: MidiMessage::ProgramChange {
                    program: u7::new(33), // GM Electric Bass (finger)
                },
            },
        },
    ];

    let mut last_tick = 0_u32;
    for (tick, _, message) in abs_events {
        let delta = tick.saturating_sub(last_tick);
        last_tick = tick;
        track.push(TrackEvent {
            delta: u28::new(delta),
            kind: TrackEventKind::Midi {
                channel: bass_channel,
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
