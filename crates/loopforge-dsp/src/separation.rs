use std::f32::consts::TAU;
use std::path::Path;

use loopforge_audio::AudioBuffer;
use loopforge_inference::{ManagedSession, ProviderPreference};
use rustfft::{FftPlanner, num_complex::Complex};
use serde::{Deserialize, Serialize};

use crate::error::DspError;

/// Two-stem separation output (Vocals + Instrumental).
#[derive(Debug, Clone)]
pub struct SeparatedStems {
    pub vocals: AudioBuffer,
    pub instrumental: AudioBuffer,
}

/// Configuration for 6-second chunked MDX-Net 2-stem separation (safe for 8 GB VRAM / 16 GB RAM).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct MdxConfig {
    pub sample_rate: u32,
    pub n_fft: usize,
    pub hop_length: usize,
    pub chunk_seconds: f32,
    pub overlap_ratio: f32,
}

impl Default for MdxConfig {
    fn default() -> Self {
        Self {
            sample_rate: 44_100,
            n_fft: 6_144,
            hop_length: 1_024,
            chunk_seconds: 6.0,
            overlap_ratio: 0.25,
        }
    }
}

/// Pluggable 2-stem source separation interface.
pub trait StemSeparator: Send {
    fn id(&self) -> &'static str;
    fn separate(&mut self, mix: &AudioBuffer) -> Result<SeparatedStems, DspError>;
}

/// Periodic Hann window for COLA-compliant STFT/ISTFT.
pub fn hann_window(size: usize) -> Vec<f32> {
    (0..size)
        .map(|n| 0.5 - 0.5 * (TAU * n as f32 / size as f32).cos())
        .collect()
}

/// Compute stereo STFT returning `[2][n_frames][n_bins]` complex spectra.
pub fn stft_stereo(
    stereo: &AudioBuffer,
    n_fft: usize,
    hop_length: usize,
) -> Result<Vec<Vec<Vec<Complex<f32>>>>, DspError> {
    if n_fft < 4 || hop_length == 0 || hop_length >= n_fft {
        return Err(DspError::InvalidInput(
            "STFT requires n_fft >= 4 and 0 < hop_length < n_fft".to_string(),
        ));
    }
    let st = stereo.to_stereo();
    let planar = st.to_planar();
    let n_bins = n_fft / 2 + 1;
    let window = hann_window(n_fft);
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n_fft);

    let mut result = Vec::with_capacity(2);
    for ch in &planar {
        let frames = if ch.len() <= n_fft {
            1
        } else {
            1 + (ch.len() - n_fft).div_ceil(hop_length)
        };
        let mut ch_spec = Vec::with_capacity(frames);
        let mut buf = vec![Complex::new(0.0_f32, 0.0_f32); n_fft];
        for f in 0..frames {
            let start = f * hop_length;
            for i in 0..n_fft {
                let s = ch.get(start + i).copied().unwrap_or(0.0);
                buf[i] = Complex::new(s * window[i], 0.0);
            }
            fft.process(&mut buf);
            ch_spec.push(buf[..n_bins].to_vec());
        }
        result.push(ch_spec);
    }
    Ok(result)
}

/// Invert stereo STFT spectra `[2][n_frames][n_bins]` back to an interleaved `AudioBuffer`.
pub fn istft_stereo(
    spectra: &[Vec<Vec<Complex<f32>>>],
    n_fft: usize,
    hop_length: usize,
    sample_rate: u32,
    expected_frames: usize,
) -> Result<AudioBuffer, DspError> {
    if spectra.len() != 2 || n_fft < 4 || hop_length == 0 {
        return Err(DspError::InvalidInput(
            "ISTFT expects 2 stereo channel spectra".to_string(),
        ));
    }
    let n_frames = spectra[0].len();
    let out_len = (n_frames.saturating_sub(1) * hop_length + n_fft).max(expected_frames);
    let window = hann_window(n_fft);
    let mut planner = FftPlanner::<f32>::new();
    let ifft = planner.plan_fft_inverse(n_fft);
    let norm = 1.0 / n_fft as f32;

    let mut planar = vec![vec![0.0_f32; out_len]; 2];
    let mut win_acc = vec![0.0_f32; out_len];
    let mut buf = vec![Complex::new(0.0_f32, 0.0_f32); n_fft];

    for (c, ch_spec) in spectra.iter().enumerate() {
        win_acc.fill(0.0);
        for (f, bins) in ch_spec.iter().enumerate() {
            let half = n_fft / 2;
            for (i, v) in bins.iter().enumerate() {
                buf[i] = *v;
            }
            for i in 1..half {
                buf[n_fft - i] = bins[i].conj();
            }
            ifft.process(&mut buf);
            let start = f * hop_length;
            for i in 0..n_fft {
                let w = window[i];
                planar[c][start + i] += buf[i].re * norm * w;
                win_acc[start + i] += w * w;
            }
        }
        for i in 0..out_len {
            if win_acc[i] > 1e-6 {
                planar[c][i] /= win_acc[i];
            }
        }
        planar[c].truncate(expected_frames);
    }

    Ok(AudioBuffer::from_planar(&planar, sample_rate))
}

/// Process a stereo `AudioBuffer` in fixed overlap-add chunks (default 6 s, 25% overlap)
/// so memory and VRAM usage remain strictly bounded.
pub fn chunked_overlap_add<F>(
    mix: &AudioBuffer,
    chunk_seconds: f32,
    overlap_ratio: f32,
    mut process_chunk: F,
) -> Result<AudioBuffer, DspError>
where
    F: FnMut(&AudioBuffer) -> Result<AudioBuffer, DspError>,
{
    if mix.is_empty() {
        return Ok(mix.to_stereo());
    }
    let st = mix.to_stereo();
    let total_frames = st.frame_count();
    let chunk_frames = ((mix.sample_rate as f32 * chunk_seconds).round() as usize).max(256);
    if total_frames <= chunk_frames {
        return process_chunk(&st);
    }

    let overlap_ratio = overlap_ratio.clamp(0.0, 0.5);
    let overlap_frames = (chunk_frames as f32 * overlap_ratio).round() as usize;
    let step = (chunk_frames - overlap_frames).max(1);

    let mut out_l = vec![0.0_f32; total_frames];
    let mut out_r = vec![0.0_f32; total_frames];
    let mut weight_acc = vec![0.0_f32; total_frames];

    // Linear triangular crossfade window over chunk edges.
    let mut chunk_win = vec![1.0_f32; chunk_frames];
    for (i, w) in chunk_win.iter_mut().enumerate().take(overlap_frames) {
        *w = (i as f32 + 0.5) / overlap_frames as f32;
    }
    for i in 0..overlap_frames {
        let rev = chunk_frames - 1 - i;
        chunk_win[rev] = (i as f32 + 0.5) / overlap_frames as f32;
    }

    let mut pos = 0_usize;
    while pos < total_frames {
        let end = (pos + chunk_frames).min(total_frames);
        let len = end - pos;
        let mut chunk_samples = Vec::with_capacity(chunk_frames * 2);
        chunk_samples.extend_from_slice(&st.samples[pos * 2..end * 2]);
        if len < chunk_frames {
            chunk_samples.resize(chunk_frames * 2, 0.0);
        }

        let chunk_buf = AudioBuffer::new(chunk_samples, st.sample_rate, 2);
        let processed = process_chunk(&chunk_buf)?;
        let proc_st = processed.to_stereo();
        if proc_st.frame_count() < len {
            return Err(DspError::ProcessingFailed(
                "chunk processor returned fewer frames than input chunk".to_string(),
            ));
        }

        let is_first = pos == 0;
        let is_last = end == total_frames;
        for i in 0..len {
            let w = if (is_first && i < overlap_frames)
                || (is_last && i >= len.saturating_sub(overlap_frames))
            {
                1.0
            } else {
                chunk_win[i]
            };
            out_l[pos + i] += proc_st.samples[i * 2] * w;
            out_r[pos + i] += proc_st.samples[i * 2 + 1] * w;
            weight_acc[pos + i] += w;
        }

        if end == total_frames {
            break;
        }
        pos += step;
    }

    let mut out = Vec::with_capacity(total_frames * 2);
    for i in 0..total_frames {
        let inv = if weight_acc[i] > 1e-6 {
            1.0 / weight_acc[i]
        } else {
            1.0
        };
        out.push(out_l[i] * inv);
        out.push(out_r[i] * inv);
    }
    Ok(AudioBuffer::new(out, st.sample_rate, 2))
}

/// MDX-Net 2-stem ONNX separator shell (6-second chunked stereo STFT/ISTFT pipeline).
pub struct MdxNet2StemSeparator {
    _session: ManagedSession,
    config: MdxConfig,
}

impl MdxNet2StemSeparator {
    pub fn load(
        model_path: &Path,
        config: MdxConfig,
        preference: ProviderPreference,
        intra_threads: usize,
    ) -> Result<Self, DspError> {
        let session = ManagedSession::load(model_path, preference, intra_threads)?;
        Ok(Self {
            _session: session,
            config,
        })
    }

    pub fn config(&self) -> MdxConfig {
        self.config
    }
}

impl StemSeparator for MdxNet2StemSeparator {
    fn id(&self) -> &'static str {
        "mdx-net-2stem"
    }

    fn separate(&mut self, _mix: &AudioBuffer) -> Result<SeparatedStems, DspError> {
        Err(DspError::ModelNotInstalled {
            model: "mdx-net-2stem".to_string(),
            guidance: "Pin a verified UVR MDX-Net ONNX checkpoint (dim_f, dim_t, target stem, and SHA-256) in the model registry before running live separation.".to_string(),
        })
    }
}
