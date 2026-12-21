use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::audioadapter_buffers::owned::InterleavedOwned;
use rubato::{Fft, FixedSync, Resampler};

use crate::buffer::AudioBuffer;
use crate::error::AudioError;

/// Resample an interleaved `AudioBuffer` to `target_rate` using `rubato`'s FFT resampler.
/// Preserves channel count and handles delay trimming via `Resampler::process_all_into_buffer`.
pub fn resample_buffer(audio: &AudioBuffer, target_rate: u32) -> Result<AudioBuffer, AudioError> {
    if target_rate == 0 || audio.sample_rate == 0 || audio.channels == 0 {
        return Err(AudioError::InvalidInput(
            "resampling requires non-zero sample rates and channel count".to_string(),
        ));
    }
    if audio.sample_rate == target_rate || audio.samples.is_empty() {
        return Ok(AudioBuffer::new(
            audio.samples.clone(),
            target_rate,
            audio.channels,
        ));
    }

    let channels = audio.channels as usize;
    let frames_in = audio.frame_count();
    let chunk_size = 1024.min(frames_in.max(64));

    let mut resampler = Fft::<f32>::new(
        audio.sample_rate as usize,
        target_rate as usize,
        chunk_size,
        channels,
        FixedSync::Both,
    )
    .map_err(|err| AudioError::ResampleFailed {
        from_hz: audio.sample_rate,
        to_hz: target_rate,
        detail: err.to_string(),
    })?;

    let input = InterleavedSlice::new(&audio.samples, channels, frames_in).map_err(|err| {
        AudioError::ResampleFailed {
            from_hz: audio.sample_rate,
            to_hz: target_rate,
            detail: err.to_string(),
        }
    })?;

    let needed_len = resampler.process_all_needed_output_len(frames_in);
    let mut output = InterleavedOwned::<f32>::new(0.0, channels, needed_len);

    let (_consumed, produced) = resampler
        .process_all_into_buffer(&input, &mut output, frames_in, None)
        .map_err(|err| AudioError::ResampleFailed {
            from_hz: audio.sample_rate,
            to_hz: target_rate,
            detail: err.to_string(),
        })?;

    let mut out_samples = output.take_data();
    out_samples.truncate(produced * channels);
    Ok(AudioBuffer::new(out_samples, target_rate, audio.channels))
}

/// Convenience helper to resample a mono `f32` slice.
pub fn resample_mono(
    samples: &[f32],
    src_rate: u32,
    dst_rate: u32,
) -> Result<Vec<f32>, AudioError> {
    if src_rate == dst_rate || samples.is_empty() {
        return Ok(samples.to_vec());
    }
    let buf = AudioBuffer::new(samples.to_vec(), src_rate, 1);
    Ok(resample_buffer(&buf, dst_rate)?.samples)
}
