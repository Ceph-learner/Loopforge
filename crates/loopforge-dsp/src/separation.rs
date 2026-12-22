use std::f32::consts::TAU;
use std::path::Path;

use loopforge_audio::{AudioBuffer, resample_buffer};
use loopforge_inference::{
    InferenceError, ManagedSession, ProviderPreference, format_tensor_shape,
};
use ndarray::{Array3, Array4};
use rustfft::{FftPlanner, num_complex::Complex};
use serde::{Deserialize, Serialize};

use crate::error::DspError;

/// Supported separated stem identifiers across 2-stem MDX-Net and 6-stem HT-Demucs models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StemKind {
    Vocals,
    Instrumental,
    Drums,
    Bass,
    Other,
    Guitar,
    Piano,
}

impl StemKind {
    pub fn file_suffix(self) -> &'static str {
        match self {
            Self::Vocals => "vocals",
            Self::Instrumental => "instrumental",
            Self::Drums => "drums",
            Self::Bass => "bass",
            Self::Other => "other",
            Self::Guitar => "guitar",
            Self::Piano => "piano",
        }
    }

    pub fn display_name_en(self) -> &'static str {
        match self {
            Self::Vocals => "Vocals",
            Self::Instrumental => "Instrumental",
            Self::Drums => "Drums",
            Self::Bass => "Bass",
            Self::Other => "Other",
            Self::Guitar => "Guitar",
            Self::Piano => "Piano",
        }
    }

    pub fn display_name_zh(self) -> &'static str {
        match self {
            Self::Vocals => "人声 (Vocals)",
            Self::Instrumental => "伴奏 (Instrumental)",
            Self::Drums => "鼓组 (Drums)",
            Self::Bass => "贝斯 (Bass)",
            Self::Other => "其他 (Other)",
            Self::Guitar => "吉他 (Guitar)",
            Self::Piano => "钢琴 (Piano)",
        }
    }
}

/// Canonical 2-stem output order for `MdxNet2StemSeparator`.
pub const MDX_2STEM_KINDS: [StemKind; 2] = [StemKind::Vocals, StemKind::Instrumental];

/// Canonical 6-stem output order for `StemSplitio/htdemucs-6s-onnx`.
/// Note: `Vocals` is index 3, NOT index 0.
pub const HTDEMUCS_6S_STEMS: [StemKind; 6] = [
    StemKind::Drums,
    StemKind::Bass,
    StemKind::Other,
    StemKind::Vocals,
    StemKind::Guitar,
    StemKind::Piano,
];

/// Fixed audio contract for `htdemucs_6s_fp16weights.onnx` (~7.8 s stereo segments at 44.1 kHz).
pub const HTDEMUCS_6S_SAMPLE_RATE: u32 = 44_100;
pub const HTDEMUCS_6S_SEGMENT_SAMPLES: usize = 343_980;
pub const HTDEMUCS_6S_OVERLAP_RATIO: f32 = 0.25;

/// Selectable separation backend model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SeparationModelKind {
    #[default]
    MdxNet2Stem,
    HtDemucs6s,
}

impl SeparationModelKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MdxNet2Stem => "mdx-net-2stem",
            Self::HtDemucs6s => "htdemucs-6s",
        }
    }

    pub fn stem_kinds(self) -> &'static [StemKind] {
        match self {
            Self::MdxNet2Stem => &MDX_2STEM_KINDS,
            Self::HtDemucs6s => &HTDEMUCS_6S_STEMS,
        }
    }
}

/// Generalized multi-stem separation output covering both 2-stem and 6-stem models.
#[derive(Debug, Clone)]
pub struct SeparatedStems {
    stems: Vec<(StemKind, AudioBuffer)>,
}

impl SeparatedStems {
    pub fn new(stems: Vec<(StemKind, AudioBuffer)>) -> Self {
        Self { stems }
    }

    pub fn two_stem(vocals: AudioBuffer, instrumental: AudioBuffer) -> Self {
        Self {
            stems: vec![
                (StemKind::Vocals, vocals),
                (StemKind::Instrumental, instrumental),
            ],
        }
    }

    pub fn get(&self, kind: StemKind) -> Option<&AudioBuffer> {
        self.stems
            .iter()
            .find_map(|(k, buf)| (*k == kind).then_some(buf))
    }

    pub fn vocals(&self) -> Option<&AudioBuffer> {
        self.get(StemKind::Vocals)
    }

    pub fn instrumental(&self) -> Option<&AudioBuffer> {
        self.get(StemKind::Instrumental)
    }

    pub fn kinds(&self) -> Vec<StemKind> {
        self.stems.iter().map(|(k, _)| *k).collect()
    }

    pub fn iter(&self) -> impl Iterator<Item = (StemKind, &AudioBuffer)> {
        self.stems.iter().map(|(k, buf)| (*k, buf))
    }

    pub fn len(&self) -> usize {
        self.stems.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stems.is_empty()
    }

    /// Sum the requested subset of stems into one stereo backing track (clamped to `[-1, 1]`).
    pub fn mix_selected(&self, selected: &[StemKind]) -> Result<AudioBuffer, DspError> {
        let mut chosen = Vec::new();
        for &kind in selected {
            if let Some(buf) = self.get(kind) {
                chosen.push(buf.to_stereo());
            }
        }
        if chosen.is_empty() {
            return Err(DspError::InvalidInput(
                "select at least one stem before exporting a combined mix".to_string(),
            ));
        }
        let sample_rate = chosen[0].sample_rate;
        let frames = chosen.iter().map(|b| b.frame_count()).min().unwrap_or(0);
        if frames == 0 {
            return Err(DspError::EmptyAudio {
                task: "stem mix export".to_string(),
            });
        }
        let mut mixed = vec![0.0_f32; frames * 2];
        for buf in &chosen {
            if buf.sample_rate != sample_rate {
                return Err(DspError::InvalidInput(
                    "cannot mix stems with mismatched sample rates".to_string(),
                ));
            }
            for (dst, &src) in mixed.iter_mut().zip(&buf.samples[..frames * 2]) {
                *dst += if src.is_finite() { src } else { 0.0 };
            }
        }
        for s in &mut mixed {
            *s = s.clamp(-1.0, 1.0);
        }
        Ok(AudioBuffer::new(mixed, sample_rate, 2))
    }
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

/// Pluggable source separation interface.
/// Implementations may hold single-thread-affine ONNX sessions and are intentionally not `Send`.
pub trait StemSeparator {
    fn id(&self) -> &'static str;
    fn stem_kinds(&self) -> &'static [StemKind];
    fn separate(&mut self, mix: &AudioBuffer) -> Result<SeparatedStems, DspError> {
        self.separate_with_progress(mix, &mut |_, _| {})
    }
    fn separate_with_progress(
        &mut self,
        mix: &AudioBuffer,
        on_progress: &mut dyn FnMut(usize, usize),
    ) -> Result<SeparatedStems, DspError>;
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
        let got = shape
            .iter()
            .map(|d| d.to_string())
            .collect::<Vec<_>>()
            .join(" × ");
        return Err(DspError::InvalidInput(format!(
            "mdx_istft_chunk expects 1 × 4 × {} × {}, got {got}",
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
        SeparatedStems::two_stem(secondary_buf, primary_buf)
    } else {
        SeparatedStems::two_stem(primary_buf, secondary_buf)
    }
}

/// Multi-stem overlap-add runner used by fixed-segment models such as `htdemucs_6s`.
///
/// Short clips (`total_frames <= chunk_frames`) are zero-padded to one segment and trimmed back
/// with uniform weight `1.0`. Longer clips use linear crossfades with full leading/trailing edge
/// weights so boundary samples are never attenuated toward zero.
pub fn chunked_overlap_add_multi<F>(
    mix: &AudioBuffer,
    chunk_frames: usize,
    overlap_ratio: f32,
    num_stems: usize,
    mut process_chunk: F,
    on_progress: &mut dyn FnMut(usize, usize),
) -> Result<Vec<AudioBuffer>, DspError>
where
    F: FnMut(&AudioBuffer) -> Result<Vec<AudioBuffer>, DspError>,
{
    if num_stems == 0 || chunk_frames < 2 {
        return Err(DspError::InvalidInput(
            "multi-stem overlap-add requires num_stems >= 1 and chunk_frames >= 2".to_string(),
        ));
    }
    if mix.is_empty() {
        return Err(DspError::EmptyAudio {
            task: "multi-stem separation".to_string(),
        });
    }

    let st = mix.to_stereo();
    let total_frames = st.frame_count();
    if total_frames <= chunk_frames {
        let mut padded = Vec::with_capacity(chunk_frames * 2);
        padded.extend_from_slice(&st.samples);
        padded.resize(chunk_frames * 2, 0.0);
        let chunk_buf = AudioBuffer::new(padded, st.sample_rate, 2);
        let raw_stems = process_chunk(&chunk_buf)?;
        if raw_stems.len() != num_stems {
            return Err(DspError::ProcessingFailed(format!(
                "chunk processor returned {} stems, expected {num_stems}",
                raw_stems.len()
            )));
        }
        let mut trimmed = Vec::with_capacity(num_stems);
        for stem in raw_stems {
            let mut s = stem.to_stereo();
            if s.frame_count() < total_frames {
                return Err(DspError::ProcessingFailed(
                    "chunk processor returned fewer frames than input audio".to_string(),
                ));
            }
            s.samples.truncate(total_frames * 2);
            trimmed.push(s);
        }
        on_progress(1, 1);
        return Ok(trimmed);
    }

    let overlap_ratio = overlap_ratio.clamp(0.0, 0.5);
    let overlap_frames = (chunk_frames as f32 * overlap_ratio).round() as usize;
    let step = (chunk_frames - overlap_frames).max(1);

    let mut total_chunks = 0_usize;
    let mut probe_pos = 0_usize;
    while probe_pos < total_frames {
        total_chunks += 1;
        if probe_pos + chunk_frames >= total_frames {
            break;
        }
        probe_pos += step;
    }

    let mut chunk_win = vec![1.0_f32; chunk_frames];
    if overlap_frames > 0 {
        for (i, w) in chunk_win.iter_mut().enumerate().take(overlap_frames) {
            *w = (i as f32 + 0.5) / overlap_frames as f32;
        }
        for i in 0..overlap_frames {
            let rev = chunk_frames - 1 - i;
            chunk_win[rev] = (i as f32 + 0.5) / overlap_frames as f32;
        }
    }

    let mut out_l: Vec<Vec<f32>> = (0..num_stems)
        .map(|_| vec![0.0_f32; total_frames])
        .collect();
    let mut out_r: Vec<Vec<f32>> = (0..num_stems)
        .map(|_| vec![0.0_f32; total_frames])
        .collect();
    let mut weight_acc = vec![0.0_f32; total_frames];

    let mut pos = 0_usize;
    let mut chunk_idx = 0_usize;
    while pos < total_frames {
        let end = (pos + chunk_frames).min(total_frames);
        let len = end - pos;
        let mut chunk_samples = Vec::with_capacity(chunk_frames * 2);
        chunk_samples.extend_from_slice(&st.samples[pos * 2..end * 2]);
        if len < chunk_frames {
            chunk_samples.resize(chunk_frames * 2, 0.0);
        }

        let chunk_buf = AudioBuffer::new(chunk_samples, st.sample_rate, 2);
        let raw_stems = process_chunk(&chunk_buf)?;
        if raw_stems.len() != num_stems {
            return Err(DspError::ProcessingFailed(format!(
                "chunk processor returned {} stems, expected {num_stems}",
                raw_stems.len()
            )));
        }

        let is_first = pos == 0;
        let is_last = end == total_frames;
        let mut proc_stems = Vec::with_capacity(num_stems);
        for stem in raw_stems {
            let s = stem.to_stereo();
            if s.frame_count() < len {
                return Err(DspError::ProcessingFailed(
                    "chunk processor returned fewer frames than input chunk".to_string(),
                ));
            }
            proc_stems.push(s);
        }

        for i in 0..len {
            let w = if (is_first && i < overlap_frames)
                || (is_last && i >= len.saturating_sub(overlap_frames))
            {
                1.0
            } else {
                chunk_win[i]
            };
            weight_acc[pos + i] += w;
            for s_idx in 0..num_stems {
                out_l[s_idx][pos + i] += proc_stems[s_idx].samples[i * 2] * w;
                out_r[s_idx][pos + i] += proc_stems[s_idx].samples[i * 2 + 1] * w;
            }
        }

        chunk_idx += 1;
        on_progress(chunk_idx, total_chunks);
        if is_last {
            break;
        }
        pos += step;
    }

    let mut outputs = Vec::with_capacity(num_stems);
    for s_idx in 0..num_stems {
        let mut interleaved = Vec::with_capacity(total_frames * 2);
        for i in 0..total_frames {
            let inv = if weight_acc[i] > 1e-6 {
                1.0 / weight_acc[i]
            } else {
                1.0
            };
            interleaved.push(out_l[s_idx][i] * inv);
            interleaved.push(out_r[s_idx][i] * inv);
        }
        outputs.push(AudioBuffer::new(interleaved, st.sample_rate, 2));
    }
    Ok(outputs)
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

        let expected_shape = [1_i64, 4, self.config.dim_f as i64, self.config.dim_t as i64];
        let pred_values = {
            let mut retried_cpu = false;
            loop {
                let run_res = (|| -> Result<Vec<f32>, InferenceError> {
                    let input_tensor =
                        ort::value::TensorRef::from_array_view(&spek).map_err(|err| {
                            InferenceError::execution_failed("MDX-Net input tensor creation", err)
                        })?;
                    let outputs = self
                        .session
                        .session_mut()
                        .run(ort::inputs![self.input_name.as_str() => input_tensor])
                        .map_err(|err| {
                            InferenceError::execution_failed("MDX-Net stem separation", err)
                        })?;
                    let (shape, values) = outputs[self.output_name.as_str()]
                        .try_extract_tensor::<f32>()
                        .map_err(|err| {
                            InferenceError::execution_failed("MDX-Net output extraction", err)
                        })?;
                    if shape.as_ref() != expected_shape {
                        return Err(InferenceError::invalid_shape(
                            "MDX-Net spectrum output",
                            format_tensor_shape(&expected_shape),
                            format_tensor_shape(shape.as_ref()),
                        ));
                    }
                    Ok(values.to_vec())
                })();
                match run_res {
                    Ok(vals) => break vals,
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

        let pred_spec =
            Array4::from_shape_vec((1, 4, self.config.dim_f, self.config.dim_t), pred_values)
                .map_err(|err| DspError::ProcessingFailed(err.to_string()))?;

        mdx_istft_chunk(&pred_spec, &self.config)
    }
}

impl StemSeparator for MdxNet2StemSeparator {
    fn id(&self) -> &'static str {
        "mdx-net-2stem"
    }

    fn stem_kinds(&self) -> &'static [StemKind] {
        &MDX_2STEM_KINDS
    }

    fn separate_with_progress(
        &mut self,
        mix: &AudioBuffer,
        on_progress: &mut dyn FnMut(usize, usize),
    ) -> Result<SeparatedStems, DspError> {
        if mix.is_empty() {
            return Err(DspError::EmptyAudio {
                task: "2-stem separation".to_string(),
            });
        }
        let orig_rate = mix.sample_rate;
        let mix_stereo = mix.to_stereo();
        let mix_44k = if mix_stereo.sample_rate != self.config.sample_rate {
            resample_buffer(&mix_stereo, self.config.sample_rate)?
        } else {
            mix_stereo
        };

        let n_sample = mix_44k.frame_count();
        if n_sample == 0 {
            return Err(DspError::AudioTooShort {
                task: "2-stem separation".to_string(),
                actual_ms: 0.0,
                min_ms: 1.0,
            });
        }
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

        let mut total_chunks = 0_usize;
        let mut probe = 0_usize;
        while probe < padded_len {
            total_chunks += 1;
            if probe + chunk_size >= padded_len {
                break;
            }
            probe += step;
        }

        let mut acc_l = vec![0.0_f32; padded_len];
        let mut acc_r = vec![0.0_f32; padded_len];
        let mut div = vec![0.0_f32; padded_len];
        let mut chunk_l = vec![0.0_f32; chunk_size];
        let mut chunk_r = vec![0.0_f32; chunk_size];

        let mut start = 0_usize;
        let mut done = 0_usize;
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
            done += 1;
            on_progress(done, total_chunks);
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
            let vocals = resample_buffer(
                stems_44k
                    .vocals()
                    .expect("2-stem output always contains vocals"),
                orig_rate,
            )?;
            let instrumental = resample_buffer(
                stems_44k
                    .instrumental()
                    .expect("2-stem output always contains instrumental"),
                orig_rate,
            )?;
            Ok(SeparatedStems::two_stem(vocals, instrumental))
        } else {
            Ok(stems_44k)
        }
    }
}

/// Pack a stereo 44.1 kHz segment of length `HTDEMUCS_6S_SEGMENT_SAMPLES` into `[1, 2, 343980]`.
pub fn pack_htdemucs_chunk(chunk: &AudioBuffer) -> Result<Array3<f32>, DspError> {
    let st = chunk.to_stereo();
    if st.frame_count() != HTDEMUCS_6S_SEGMENT_SAMPLES {
        return Err(DspError::InvalidInput(format!(
            "htdemucs_6s expects {HTDEMUCS_6S_SEGMENT_SAMPLES} stereo frames per segment, got {}",
            st.frame_count()
        )));
    }
    let mut tensor = Array3::<f32>::zeros((1, 2, HTDEMUCS_6S_SEGMENT_SAMPLES));
    for i in 0..HTDEMUCS_6S_SEGMENT_SAMPLES {
        let l = st.samples[i * 2];
        let r = st.samples[i * 2 + 1];
        tensor[[0, 0, i]] = if l.is_finite() {
            l.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        tensor[[0, 1, i]] = if r.is_finite() {
            r.clamp(-1.0, 1.0)
        } else {
            0.0
        };
    }
    Ok(tensor)
}

/// Unpack a `[1, 6, 2, 343980]` `htdemucs_6s` output tensor into six stereo `AudioBuffer`s
/// matching `HTDEMUCS_6S_STEMS` (`[drums, bass, other, vocals, guitar, piano]`).
pub fn unpack_htdemucs_output(
    shape: &[i64],
    values: &[f32],
    sample_rate: u32,
) -> Result<Vec<AudioBuffer>, DspError> {
    let expected = [1_i64, 6, 2, HTDEMUCS_6S_SEGMENT_SAMPLES as i64];
    let expected_len = 6 * 2 * HTDEMUCS_6S_SEGMENT_SAMPLES;
    if shape != expected || values.len() != expected_len {
        return Err(DspError::Inference(InferenceError::invalid_shape(
            "htdemucs_6s stems output",
            format_tensor_shape(&expected),
            format_tensor_shape(shape),
        )));
    }

    let ch_stride = HTDEMUCS_6S_SEGMENT_SAMPLES;
    let stem_stride = 2 * ch_stride;
    let mut stems = Vec::with_capacity(6);
    for s_idx in 0..6 {
        let base_l = s_idx * stem_stride;
        let base_r = base_l + ch_stride;
        let mut interleaved = Vec::with_capacity(HTDEMUCS_6S_SEGMENT_SAMPLES * 2);
        for i in 0..HTDEMUCS_6S_SEGMENT_SAMPLES {
            let l = values[base_l + i];
            let r = values[base_r + i];
            interleaved.push(if l.is_finite() { l } else { 0.0 });
            interleaved.push(if r.is_finite() { r } else { 0.0 });
        }
        stems.push(AudioBuffer::new(interleaved, sample_rate, 2));
    }
    Ok(stems)
}

/// 6-stem `htdemucs_6s` ONNX separator (`drums`, `bass`, `other`, `vocals`, `guitar`, `piano`).
///
/// STFT and ISTFT are embedded inside the ONNX graph (`StemSplitio/htdemucs-6s-onnx`), so no
/// host-side spectral transform is required. The single-owner `ManagedSession` keeps inference
/// strictly confined to the thread that loaded the model.
pub struct HtDemucs6sSeparator {
    session: ManagedSession,
    input_name: String,
    output_name: String,
}

impl HtDemucs6sSeparator {
    pub fn load(
        model_path: &Path,
        preference: ProviderPreference,
        intra_threads: usize,
    ) -> Result<Self, DspError> {
        let mut session = ManagedSession::load(model_path, preference, intra_threads)?;
        let sess = session.session_mut();
        let input_name = sess
            .inputs()
            .iter()
            .find(|i| i.name() == "mix")
            .or_else(|| sess.inputs().first())
            .map(|i| i.name().to_string())
            .ok_or_else(|| {
                DspError::ProcessingFailed("htdemucs_6s model has no input tensor".to_string())
            })?;
        let output_name = sess
            .outputs()
            .iter()
            .find(|o| o.name() == "stems")
            .or_else(|| sess.outputs().first())
            .map(|o| o.name().to_string())
            .ok_or_else(|| {
                DspError::ProcessingFailed("htdemucs_6s model has no output tensor".to_string())
            })?;
        Ok(Self {
            session,
            input_name,
            output_name,
        })
    }

    fn run_segment(&mut self, chunk: &AudioBuffer) -> Result<Vec<AudioBuffer>, DspError> {
        let input = pack_htdemucs_chunk(chunk)?;
        let mut retried_cpu = false;
        loop {
            let run_res = (|| -> Result<Vec<AudioBuffer>, DspError> {
                let input_tensor =
                    ort::value::TensorRef::from_array_view(&input).map_err(|err| {
                        InferenceError::execution_failed("htdemucs_6s input tensor creation", err)
                    })?;
                let outputs = self
                    .session
                    .session_mut()
                    .run(ort::inputs![self.input_name.as_str() => input_tensor])
                    .map_err(|err| {
                        InferenceError::execution_failed("htdemucs_6s 6-stem separation", err)
                    })?;
                let (shape, values) = outputs[self.output_name.as_str()]
                    .try_extract_tensor::<f32>()
                    .map_err(|err| {
                        InferenceError::execution_failed("htdemucs_6s output extraction", err)
                    })?;
                unpack_htdemucs_output(shape.as_ref(), values, HTDEMUCS_6S_SAMPLE_RATE)
            })();
            match run_res {
                Ok(stems) => return Ok(stems),
                Err(DspError::Inference(InferenceError::ExecutionFailed { .. }))
                    if !retried_cpu && self.session.fallback_to_cpu().unwrap_or(false) =>
                {
                    retried_cpu = true;
                }
                Err(err) => return Err(err),
            }
        }
    }
}

impl StemSeparator for HtDemucs6sSeparator {
    fn id(&self) -> &'static str {
        "htdemucs-6s"
    }

    fn stem_kinds(&self) -> &'static [StemKind] {
        &HTDEMUCS_6S_STEMS
    }

    fn separate_with_progress(
        &mut self,
        mix: &AudioBuffer,
        on_progress: &mut dyn FnMut(usize, usize),
    ) -> Result<SeparatedStems, DspError> {
        if mix.is_empty() {
            return Err(DspError::EmptyAudio {
                task: "6-stem separation".to_string(),
            });
        }
        let orig_rate = mix.sample_rate;
        let mix_stereo = mix.to_stereo();
        let mix_44k = if mix_stereo.sample_rate != HTDEMUCS_6S_SAMPLE_RATE {
            resample_buffer(&mix_stereo, HTDEMUCS_6S_SAMPLE_RATE)?
        } else {
            mix_stereo
        };
        if mix_44k.frame_count() == 0 {
            return Err(DspError::AudioTooShort {
                task: "6-stem separation".to_string(),
                actual_ms: 0.0,
                min_ms: 1.0,
            });
        }

        let raw_stems = chunked_overlap_add_multi(
            &mix_44k,
            HTDEMUCS_6S_SEGMENT_SAMPLES,
            HTDEMUCS_6S_OVERLAP_RATIO,
            HTDEMUCS_6S_STEMS.len(),
            |chunk| self.run_segment(chunk),
            on_progress,
        )?;

        let mut labeled = Vec::with_capacity(HTDEMUCS_6S_STEMS.len());
        for (kind, buf) in HTDEMUCS_6S_STEMS.iter().copied().zip(raw_stems) {
            let final_buf = if orig_rate != HTDEMUCS_6S_SAMPLE_RATE {
                resample_buffer(&buf, orig_rate)?
            } else {
                buf
            };
            labeled.push((kind, final_buf));
        }
        Ok(SeparatedStems::new(labeled))
    }
}
