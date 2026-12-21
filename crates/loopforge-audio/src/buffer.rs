use serde::{Deserialize, Serialize};

/// Interleaved floating-point PCM audio buffer normalized to roughly `[-1.0, 1.0]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioBuffer {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
}

impl AudioBuffer {
    pub fn new(samples: Vec<f32>, sample_rate: u32, channels: u16) -> Self {
        Self {
            samples,
            sample_rate,
            channels,
        }
    }

    pub fn silence(frames: usize, sample_rate: u32, channels: u16) -> Self {
        Self {
            samples: vec![0.0; frames.saturating_mul(channels as usize)],
            sample_rate,
            channels,
        }
    }

    pub fn frame_count(&self) -> usize {
        if self.channels == 0 {
            0
        } else {
            self.samples.len() / self.channels as usize
        }
    }

    pub fn duration_secs(&self) -> f32 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frame_count() as f32 / self.sample_rate as f32
        }
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty() || self.channels == 0
    }

    /// Downmix interleaved samples to mono by averaging channels per frame.
    pub fn to_mono(&self) -> Vec<f32> {
        let ch = self.channels as usize;
        if ch == 0 {
            return Vec::new();
        }
        if ch == 1 {
            return self.samples.clone();
        }
        let inv = 1.0 / ch as f32;
        self.samples
            .chunks_exact(ch)
            .map(|frame| frame.iter().copied().sum::<f32>() * inv)
            .collect()
    }

    /// Convert mono or multi-channel audio to stereo interleaved frames.
    pub fn to_stereo(&self) -> Self {
        let ch = self.channels as usize;
        if ch == 2 {
            return self.clone();
        }
        if ch == 0 {
            return Self::new(Vec::new(), self.sample_rate, 2);
        }
        let frames = self.frame_count();
        let mut out = Vec::with_capacity(frames * 2);
        for frame in self.samples.chunks_exact(ch) {
            if ch == 1 {
                out.push(frame[0]);
                out.push(frame[0]);
            } else {
                out.push(frame[0]);
                out.push(frame[1]);
            }
        }
        Self::new(out, self.sample_rate, 2)
    }

    /// Split interleaved samples into planar channels (`[channel][frame]`).
    pub fn to_planar(&self) -> Vec<Vec<f32>> {
        let ch = self.channels as usize;
        let frames = self.frame_count();
        let mut planar = vec![Vec::with_capacity(frames); ch];
        for frame in self.samples.chunks_exact(ch) {
            for (c, sample) in frame.iter().enumerate() {
                planar[c].push(*sample);
            }
        }
        planar
    }

    /// Reconstruct an interleaved `AudioBuffer` from planar channel slices.
    pub fn from_planar(planar: &[Vec<f32>], sample_rate: u32) -> Self {
        let ch = planar.len();
        if ch == 0 {
            return Self::new(Vec::new(), sample_rate, 0);
        }
        let frames = planar.iter().map(Vec::len).min().unwrap_or(0);
        let mut samples = Vec::with_capacity(frames * ch);
        for f in 0..frames {
            for channel in planar {
                samples.push(channel[f]);
            }
        }
        Self::new(samples, sample_rate, ch as u16)
    }

    /// Compute `(peak, rms)` levels across all samples.
    pub fn peak_rms_levels(&self) -> (f32, f32) {
        if self.samples.is_empty() {
            return (0.0, 0.0);
        }
        let mut peak = 0.0_f32;
        let mut sum_sq = 0.0_f64;
        for &s in &self.samples {
            let a = s.abs();
            if a > peak {
                peak = a;
            }
            sum_sq += (s as f64) * (s as f64);
        }
        let rms = (sum_sq / self.samples.len() as f64).sqrt() as f32;
        (peak, rms)
    }

    /// Compute `(min, max)` envelope pairs for waveform visualization.
    pub fn waveform_peaks(&self, bins: usize) -> Vec<(f32, f32)> {
        if bins == 0 || self.is_empty() {
            return Vec::new();
        }
        let mono = self.to_mono();
        let n = mono.len();
        let mut peaks = Vec::with_capacity(bins);
        for i in 0..bins {
            let start = i * n / bins;
            let end = ((i + 1) * n / bins).max(start + 1).min(n);
            let mut min_v = 0.0_f32;
            let mut max_v = 0.0_f32;
            for &s in &mono[start..end] {
                if s < min_v {
                    min_v = s;
                }
                if s > max_v {
                    max_v = s;
                }
            }
            peaks.push((min_v, max_v));
        }
        peaks
    }
}
