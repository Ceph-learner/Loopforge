use std::f32::consts::TAU;
use std::path::Path;

use loopforge_audio::{AudioBuffer, resample_buffer};
use loopforge_inference::{ManagedSession, ProviderPreference};
use ndarray::Array4;
use rustfft::{FftPlanner, num_complex::Complex};
use serde::{Deserialize, Serialize};

use crate::error::DspError;

/// Two-stem separation output (Vocals + Instrumental).
#[derive(Debug, Clone)]
pub struct SeparatedStems {
    pub vocals: AudioBuffer,
    pub instrumental: AudioBuffer,
}

/// Configuration for chunked MDX-Net 2-stem separation (`UVR-MDX-NET-Inst_HQ_3` defaults).
///
/// With `hop_length = 1024` and `dim_t = 256`, each chunk spans `261,120` samples (~5.92 s at
/// 44.1 kHz), keeping peak RAM/VRAM usage well within 8 GB VRAM / 16 GB RAM machines.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct MdxConfig {
    pub sample_rate: u32,
    pub n_fft: usize,
    pub hop_length: usize,
    pub dim_f: usize,
    pub dim_t: usize,
    pub compensate: f32,
    pub overlap_ratio: f32,
    /// `true` when the ONNX model predicts the instrumental stem directly (e.g. `Inst_HQ_3`).
    pub primary_is_instrumental: bool,
}

impl Default for MdxConfig {
    fn default() -> Self {
        Self {
            sample_rate: 44_100,
            n_fft: 6_144,
            hop_length: 1_024,
            dim_f: 3_072,
            dim_t: 256,
            compensate: 1.035,
            overlap_ratio: 0.25,
            primary_is_instrumental: true,
        }
    }
}

impl MdxConfig {
    pub fn chunk_frames(&self) -> usize {
        self.hop_length.saturating_mul(self.dim_t.saturating_sub(1))
    }

    pub fn trim_frames(&self) -> usize {
        self.n_fft / 2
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

/// Centered stereo STFT matching UVR/PyTorch `torch.stft(..., center=True)` for MDX-Net models.
/// Input: planar `[left, right]` with length `hop_length * (dim_t - 1)`.
/// Output: tensor `[1, 4, dim_f, dim_t]` with channels `[L_re, L_im, R_re, R_im]`.
pub fn mdx_stft_chunk(
    left: &[f32],
    right: &[f32],
    cfg: &MdxConfig,
) -> Result<Array4<f32>, DspError> {
    let chunk_frames = cfg.chunk_frames();
    let pad = cfg.n_fft / 2;
    let n_bins = cfg.n_fft / 2 + 1;
    if cfg.dim_f > n_bins
        || cfg.dim_t < 2
        || left.len() != chunk_frames
        || right.len() != chunk_frames
    {
        return Err(DspError::InvalidInput(format!(
            "mdx_stft_chunk expects stereo length {chunk_frames} and dim_f <= {n_bins}"
        )));
    }

    let window = hann_window(cfg.n_fft);
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(cfg.n_fft);
    let mut buf = vec![Complex::new(0.0_f32, 0.0_f32); cfg.n_fft];
    let mut out = Array4::<f32>::zeros((1, 4, cfg.dim_f, cfg.dim_t));

    for (ch_idx, samples) in [left, right].into_iter().enumerate() {
        for t in 0..cfg.dim_t {
            let start = t * cfg.hop_length;
            for i in 0..cfg.n_fft {
                // Reflect-pad matching `torch.stft(center=True, pad_mode="reflect")`.
                let idx = start as isize + i as isize - pad as isize;
                let s = sample_reflect(samples, idx);
                buf[i] = Complex::new(s * window[i], 0.0);
            }
            fft.process(&mut buf);
            for f in 0..cfg.dim_f {
                out[[0, ch_idx * 2, f, t]] = buf[f].re;
                out[[0, ch_idx * 2 + 1, f, t]] = buf[f].im;
            }
        }
    }

    Ok(out)
}

/// Centered stereo ISTFT matching UVR/PyTorch `torch.istft(..., center=True)`.
/// Zero-pads frequency bins `dim_f..n_bins` and returns planar `[left, right]` of `chunk_frames`.
pub fn mdx_istft_chunk(
    spec: &Array4<f32>,
    cfg: &MdxConfig,
) -> Result<(Vec<f32>, Vec<f32>), DspError> {
    let shape = spec.shape();
    if shape != [1, 4, cfg.dim_f, cfg.dim_t] {
        return Err(DspError::InvalidInput(format!(
            "mdx_istft_chunk expects [1, 4, {}, {}], got {shape:?}",
            cfg.dim_f, cfg.dim_t
        )));
    }
    let chunk_frames = cfg.chunk_frames();
    let pad = cfg.n_fft / 2;
    let padded_len = chunk_frames + 2 * pad;
    let window = hann_window(cfg.n_fft);
    let mut planner = FftPlanner::<f32>::new();
    let ifft = planner.plan_fft_inverse(cfg.n_fft);
    let norm = 1.0 / cfg.n_fft as f32;

    let mut out_channels = [vec![0.0_f32; chunk_frames], vec![0.0_f32; chunk_frames]];
    let mut accum = vec![0.0_f32; padded_len];
    let mut win_acc = vec![0.0_f32; padded_len];
    let mut buf = vec![Complex::new(0.0_f32, 0.0_f32); cfg.n_fft];

    for (ch_idx, out_ch) in out_channels.iter_mut().enumerate() {
        accum.fill(0.0);
        win_acc.fill(0.0);
        let half = cfg.n_fft / 2;

        for t in 0..cfg.dim_t {
            buf.fill(Complex::new(0.0, 0.0));
            for f in 0..cfg.dim_f {
                let re = spec[[0, ch_idx * 2, f, t]];
                let im = spec[[0, ch_idx * 2 + 1, f, t]];
                buf[f] = Complex::new(re, im);
            }
            for f in 1..half {
                buf[cfg.n_fft - f] = buf[f].conj();
            }
            ifft.process(&mut buf);

            let start = t * cfg.hop_length;
            for i in 0..cfg.n_fft {
                let w = window[i];
                accum[start + i] += buf[i].re * norm * w;
                win_acc[start + i] += w * w;
            }
        }

        for (i, slot) in out_ch.iter_mut().enumerate().take(chunk_frames) {
            let p = i + pad;
            let denom = win_acc[p];
            *slot = if denom > 1e-6 { accum[p] / denom } else { 0.0 };
        }
    }

    let [l, r] = out_channels;
    Ok((l, r))
}

fn sample_reflect(samples: &[f32], mut idx: isize) -> f32 {
    let n = samples.len() as isize;
    if n <= 1 {
        return samples.first().copied().unwrap_or(0.0);
    }
    let period = 2 * (n - 1);
    idx = idx.rem_euclid(period);
    if idx >= n {
        idx = period - idx;
    }
    samples[idx as usize]
}

/// Derive `(vocals, instrumental)` from the mix and one predicted stem via residual subtraction.
pub fn derive_residual_stems(
    mix: &AudioBuffer,
    predicted_primary: &AudioBuffer,
    compensate: f32,
    primary_is_instrumental: bool,
) -> SeparatedStems {
    let frames = mix.frame_count().min(predicted_primary.frame_count());
    let mut primary_samples = Vec::with_capacity(frames * 2);
    let mut secondary_samples = Vec::with_capacity(frames * 2);

    for i in 0..frames * 2 {
        let m = mix.samples[i];
        let raw_p = predicted_primary.samples[i] * compensate;
        let p = if raw_p.is_finite() {
            raw_p.clamp(-1.5, 1.5)
        } else {
            0.0
        };
        primary_samples.push(p);
        secondary_samples.push((m - p).clamp(-1.5, 1.5));
    }

    let primary_buf = AudioBuffer::new(primary_samples, mix.sample_rate, 2);
    let secondary_buf = AudioBuffer::new(secondary_samples, mix.sample_rate, 2);
    if primary_is_instrumental {
        SeparatedStems {
            vocals: secondary_buf,
            instrumental: primary_buf,
        }
    } else {
        SeparatedStems {
            vocals: primary_buf,
            instrumental: secondary_buf,
        }
    }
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

/// Real MDX-Net 2-stem ONNX separator using centered Hann STFT/ISTFT and ~5.92 s overlap-add.
pub struct MdxNet2StemSeparator {
    session: ManagedSession,
    config: MdxConfig,
    input_name: String,
    output_name: String,
}

impl MdxNet2StemSeparator {
    pub fn load(
        model_path: &Path,
        config: MdxConfig,
        preference: ProviderPreference,
        intra_threads: usize,
    ) -> Result<Self, DspError> {
        let mut session = ManagedSession::load(model_path, preference, intra_threads)?;
        let input_name = session
            .session_mut()
            .inputs()
            .first()
            .map(|o| o.name().to_string())
            .ok_or_else(|| {
                DspError::ProcessingFailed("MDX-Net model has no input tensor".into())
            })?;
        let output_name = session
            .session_mut()
            .outputs()
            .first()
            .map(|o| o.name().to_string())
            .ok_or_else(|| {
                DspError::ProcessingFailed("MDX-Net model has no output tensor".into())
            })?;
        Ok(Self {
            session,
            config,
            input_name,
            output_name,
        })
    }

    pub fn config(&self) -> MdxConfig {
        self.config
    }

    fn run_chunk(&mut self, left: &[f32], right: &[f32]) -> Result<(Vec<f32>, Vec<f32>), DspError> {
        let mut spek = mdx_stft_chunk(left, right, &self.config)?;
        // Match UVR: zero out lowest 3 frequency bins to suppress sub-band rumble.
        for c in 0..4 {
            for f in 0..3.min(self.config.dim_f) {
                for t in 0..self.config.dim_t {
                    spek[[0, c, f, t]] = 0.0;
                }
            }
        }

        let input_tensor = ort::value::TensorRef::from_array_view(&spek)
            .map_err(|err| loopforge_inference::InferenceError::ExecutionFailed(err.to_string()))?;
        let outputs = self
            .session
            .session_mut()
            .run(ort::inputs![self.input_name.as_str() => input_tensor])
            .map_err(|err| loopforge_inference::InferenceError::ExecutionFailed(err.to_string()))?;
        let (shape, values) = outputs[self.output_name.as_str()]
            .try_extract_tensor::<f32>()
            .map_err(|err| loopforge_inference::InferenceError::ExecutionFailed(err.to_string()))?;
        let expected_shape = [1_i64, 4, self.config.dim_f as i64, self.config.dim_t as i64];
        if shape.as_ref() != expected_shape {
            return Err(DspError::Inference(
                loopforge_inference::InferenceError::InvalidShape(format!(
                    "expected MDX output shape {expected_shape:?}, got {:?}",
                    shape.as_ref()
                )),
            ));
        }

        let pred_spec = Array4::from_shape_vec(
            (1, 4, self.config.dim_f, self.config.dim_t),
            values.to_vec(),
        )
        .map_err(|err| DspError::ProcessingFailed(err.to_string()))?;

        mdx_istft_chunk(&pred_spec, &self.config)
    }
}

impl StemSeparator for MdxNet2StemSeparator {
    fn id(&self) -> &'static str {
        "mdx-net-2stem"
    }

    fn separate(&mut self, mix: &AudioBuffer) -> Result<SeparatedStems, DspError> {
        if mix.is_empty() {
            return Err(DspError::InvalidInput(
                "cannot separate an empty audio buffer".to_string(),
            ));
        }
        let orig_rate = mix.sample_rate;
        let mix_stereo = mix.to_stereo();
        let mix_44k = if mix_stereo.sample_rate != self.config.sample_rate {
            resample_buffer(&mix_stereo, self.config.sample_rate)?
        } else {
            mix_stereo
        };

        let n_sample = mix_44k.frame_count();
        let planar = mix_44k.to_planar();
        let chunk_size = self.config.chunk_frames();
        let trim = self.config.trim_frames();
        let gen_size = chunk_size
            .saturating_sub(2 * trim)
            .max(self.config.hop_length);
        let pad_tail = gen_size + trim - (n_sample % gen_size);
        let padded_len = trim + n_sample + pad_tail;

        let mut mix_l = vec![0.0_f32; padded_len];
        let mut mix_r = vec![0.0_f32; padded_len];
        mix_l[trim..trim + n_sample].copy_from_slice(&planar[0]);
        mix_r[trim..trim + n_sample].copy_from_slice(&planar[1]);

        let overlap = self.config.overlap_ratio.clamp(0.0, 0.5);
        let step = (((1.0 - overlap) * chunk_size as f32).round() as usize).max(1);
        let win = hann_window(chunk_size);

        let mut acc_l = vec![0.0_f32; padded_len];
        let mut acc_r = vec![0.0_f32; padded_len];
        let mut div = vec![0.0_f32; padded_len];
        let mut chunk_l = vec![0.0_f32; chunk_size];
        let mut chunk_r = vec![0.0_f32; chunk_size];

        let mut start = 0_usize;
        while start < padded_len {
            let end = (start + chunk_size).min(padded_len);
            let actual = end - start;
            chunk_l.fill(0.0);
            chunk_r.fill(0.0);
            chunk_l[..actual].copy_from_slice(&mix_l[start..end]);
            chunk_r[..actual].copy_from_slice(&mix_r[start..end]);

            let (pred_l, pred_r) = self.run_chunk(&chunk_l, &chunk_r)?;
            for i in 0..actual {
                let w = if overlap > 0.0 { win[i] } else { 1.0 };
                acc_l[start + i] += pred_l[i] * w;
                acc_r[start + i] += pred_r[i] * w;
                div[start + i] += w;
            }
            if end == padded_len {
                break;
            }
            start += step;
        }

        let mut primary_samples = Vec::with_capacity(n_sample * 2);
        for i in 0..n_sample {
            let idx = trim + i;
            let d = if div[idx] > 1e-6 { div[idx] } else { 1.0 };
            primary_samples.push(acc_l[idx] / d);
            primary_samples.push(acc_r[idx] / d);
        }
        let primary_44k = AudioBuffer::new(primary_samples, self.config.sample_rate, 2);
        let stems_44k = derive_residual_stems(
            &mix_44k,
            &primary_44k,
            self.config.compensate,
            self.config.primary_is_instrumental,
        );

        if orig_rate != self.config.sample_rate {
            Ok(SeparatedStems {
                vocals: resample_buffer(&stems_44k.vocals, orig_rate)?,
                instrumental: resample_buffer(&stems_44k.instrumental, orig_rate)?,
            })
        } else {
            Ok(stems_44k)
        }
    }
}
