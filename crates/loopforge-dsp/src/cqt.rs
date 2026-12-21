use std::f64::consts::TAU;

use ndarray::Array2;
use rustfft::{FftPlanner, num_complex::Complex};

/// Sample rate required by the `cqt24-8oct-c1-pad4-hop4096-v2` contract.
pub const DRONE_SR: u32 = 22_050;
/// Hop length in samples (at 22.05 kHz, ~185.76 ms per frame).
pub const DRONE_HOP: usize = 4_096;
/// Frequency resolution in bins per octave (2 bins per semitone).
pub const DRONE_BINS_PER_OCT: usize = 24;
/// Number of core octaves spanning C1..C9.
pub const DRONE_N_OCT: usize = 8;
/// Pitch-shift padding on each side in semitones.
pub const DRONE_PAD_SEMI: usize = 4;
/// Bins per semitone.
pub const DRONE_BINS_PER_SEMI: usize = DRONE_BINS_PER_OCT / 12;
/// Total CQT bins computed before core slicing (208).
pub const DRONE_N_TOTAL: usize = (DRONE_N_OCT * 12 + 2 * DRONE_PAD_SEMI) * DRONE_BINS_PER_SEMI;
/// Core CQT bins passed into `drone-v2.onnx` (192).
pub const DRONE_N_CORE: usize = DRONE_N_OCT * DRONE_BINS_PER_OCT;
/// Lowest center frequency: 4 semitones below C1 (`32.70319566... Hz`).
pub const DRONE_FMIN_HZ: f64 = 32.703_195_662_574_83 * 0.793_700_525_984_099_8; // 2^(-4/12)

/// Precomputed sparse frequency-domain Constant-Q filterbank matching
/// `librosa.cqt(sr=22050, hop_length=4096, fmin=C1*2^(-4/12), n_bins=208, bins_per_octave=24, norm=1, scale=True)`.
///
/// Ownership note: stored in an instance (not a global singleton), reused cleanly by a worker thread.
pub struct DroneCqtExtractor {
    n_fft: usize,
    /// Per-bin sparse FFT kernel: `(bin_start, conj_fft_weights)`.
    kernels: Vec<(usize, Vec<Complex<f32>>)>,
    /// Center frequencies for diagnostics/tests.
    pub freqs_hz: Vec<f64>,
}

impl Default for DroneCqtExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl DroneCqtExtractor {
    pub fn new() -> Self {
        let bpo = DRONE_BINS_PER_OCT as f64;
        let q = 1.0 / (2.0_f64.powf(1.0 / bpo) - 2.0_f64.powf(-1.0 / bpo));
        let freqs_hz: Vec<f64> = (0..DRONE_N_TOTAL)
            .map(|k| DRONE_FMIN_HZ * 2.0_f64.powf(k as f64 / bpo))
            .collect();

        // Longest filter occurs at the lowest bin (C1 - 4 semitones ~ 25.96 Hz).
        let lengths: Vec<usize> = freqs_hz
            .iter()
            .map(|&f| (q * DRONE_SR as f64 / f).ceil().max(4.0) as usize)
            .collect();
        let max_len = lengths.iter().copied().max().unwrap_or(DRONE_HOP);
        let n_fft = max_len.next_power_of_two();

        let mut planner = FftPlanner::<f64>::new();
        let fft = planner.plan_fft_forward(n_fft);
        let mut buf = vec![Complex::new(0.0_f64, 0.0_f64); n_fft];
        let mut kernels = Vec::with_capacity(DRONE_N_TOTAL);

        for (k, (&freq, &len)) in freqs_hz.iter().zip(&lengths).enumerate() {
            buf.fill(Complex::new(0.0, 0.0));
            let offset = (n_fft - len) / 2;

            // Hann window with L1 normalization (`norm=1` in librosa).
            let mut l1_sum = 0.0_f64;
            let denom = (len - 1).max(1) as f64;
            for n in 0..len {
                let w = 0.5 - 0.5 * (TAU * n as f64 / denom).cos();
                l1_sum += w;
                let angle = TAU * freq * (n as f64 - (len as f64 - 1.0) * 0.5) / DRONE_SR as f64;
                buf[offset + n] = Complex::new(w * angle.cos(), w * angle.sin());
            }
            // Match librosa `norm=1` followed by `scale=True` (multiply by sqrt(L_k)).
            // In the FFT correlation formulation, dividing by n_fft recovers time-domain inner product.
            let scale = (len as f64).sqrt() / (l1_sum * n_fft as f64);
            for c in &mut buf {
                *c *= scale;
            }
            fft.process(&mut buf);

            // Sparsify insignificant FFT coefficients (mirrors librosa `sparsity=0.01`).
            let max_mag = buf.iter().map(|c| c.norm()).fold(0.0_f64, f64::max);
            let thresh = max_mag * 1e-3;
            let mut first = n_fft;
            let mut last = 0_usize;
            for (idx, c) in buf.iter().enumerate() {
                if c.norm() >= thresh {
                    first = first.min(idx);
                    last = last.max(idx);
                }
            }
            if first <= last {
                let sparse: Vec<Complex<f32>> = buf[first..=last]
                    .iter()
                    .map(|c| Complex::new(c.re as f32, -c.im as f32))
                    .collect();
                kernels.push((first, sparse));
            } else {
                let _ = k;
                kernels.push((0, Vec::new()));
            }
        }

        Self {
            n_fft,
            kernels,
            freqs_hz,
        }
    }

    /// Compute full `(208, n_frames)` log1p-magnitude CQT matrix from 22.05 kHz mono audio.
    pub fn extract_full_208(&self, mono_22k: &[f32]) -> Array2<f32> {
        let n_frames = 1 + mono_22k.len() / DRONE_HOP;
        let mut out = Array2::<f32>::zeros((DRONE_N_TOTAL, n_frames));
        if mono_22k.is_empty() {
            return out;
        }

        let half = self.n_fft / 2;
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(self.n_fft);
        let mut frame_buf = vec![Complex::new(0.0_f32, 0.0_f32); self.n_fft];

        for frame_idx in 0..n_frames {
            let center = frame_idx * DRONE_HOP;
            // Centered window with zero-padding at track boundaries.
            let win_start = center as isize - half as isize;
            for (i, slot) in frame_buf.iter_mut().enumerate() {
                let sample_idx = win_start + i as isize;
                let s = if sample_idx >= 0 && (sample_idx as usize) < mono_22k.len() {
                    mono_22k[sample_idx as usize]
                } else {
                    0.0
                };
                *slot = Complex::new(s, 0.0);
            }
            fft.process(&mut frame_buf);

            for (bin, (start, weights)) in self.kernels.iter().enumerate() {
                let mut acc = Complex::new(0.0_f32, 0.0_f32);
                for (offset, w) in weights.iter().enumerate() {
                    acc += frame_buf[*start + offset] * *w;
                }
                let mag = acc.norm();
                out[[bin, frame_idx]] = mag.ln_1p();
            }
        }

        out
    }

    /// Extract the `(192, n_frames)` core CQT slice (shift = 0, bins `8..200`) for `drone-v2.onnx`.
    pub fn extract_core_192(&self, mono_22k: &[f32]) -> Array2<f32> {
        let full = self.extract_full_208(mono_22k);
        slice_core_bins(&full, 0)
    }
}

/// Slice 192 core bins from a 208-bin CQT matrix at a semitone shift in `-4..=4`.
pub fn slice_core_bins(full_208: &Array2<f32>, shift_semitones: i32) -> Array2<f32> {
    let shift = shift_semitones.clamp(-(DRONE_PAD_SEMI as i32), DRONE_PAD_SEMI as i32);
    let lo = ((DRONE_PAD_SEMI as i32 + shift) * DRONE_BINS_PER_SEMI as i32) as usize;
    let hi = lo + DRONE_N_CORE;
    full_208.slice(ndarray::s![lo..hi, ..]).to_owned()
}
