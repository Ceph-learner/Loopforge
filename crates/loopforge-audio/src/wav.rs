use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

use hound::{SampleFormat, WavReader, WavSpec, WavWriter};

use crate::buffer::AudioBuffer;
use crate::error::AudioError;

/// Read a WAV file (`i16`, `i24`, `i32`, or `f32`) into an `AudioBuffer`.
pub fn read_wav(path: &Path) -> Result<AudioBuffer, AudioError> {
    let path_str = path.display().to_string();
    if !path.exists() {
        return Err(AudioError::FileNotFound { path: path_str });
    }
    let mut reader = WavReader::open(path).map_err(|err| AudioError::WavIo {
        path: path_str.clone(),
        detail: err.to_string(),
    })?;
    let spec = reader.spec();
    let samples: Vec<f32> = match (spec.sample_format, spec.bits_per_sample) {
        (SampleFormat::Float, 32) => reader
            .samples::<f32>()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| AudioError::WavIo {
                path: path_str.clone(),
                detail: err.to_string(),
            })?,
        (SampleFormat::Int, 16) => reader
            .samples::<i16>()
            .map(|r| r.map(|v| v as f32 / 32768.0))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| AudioError::WavIo {
                path: path_str.clone(),
                detail: err.to_string(),
            })?,
        (SampleFormat::Int, bits) if bits > 0 && bits <= 32 => {
            let scale = (1_i64 << (bits - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|r| r.map(|v| v as f32 / scale))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|err| AudioError::WavIo {
                    path: path_str.clone(),
                    detail: err.to_string(),
                })?
        }
        (fmt, bits) => {
            return Err(AudioError::WavIo {
                path: path_str,
                detail: format!("unsupported WAV sample format ({fmt:?}, {bits}-bit)"),
            });
        }
    };

    Ok(AudioBuffer::new(samples, spec.sample_rate, spec.channels))
}

/// Atomically write an `AudioBuffer` as a 32-bit IEEE float WAV file.
pub fn write_wav_f32(path: &Path, audio: &AudioBuffer) -> Result<(), AudioError> {
    write_wav_inner(path, audio, SampleFormat::Float, 32)
}

/// Atomically write an `AudioBuffer` as a 16-bit PCM WAV file.
pub fn write_wav_i16(path: &Path, audio: &AudioBuffer) -> Result<(), AudioError> {
    write_wav_inner(path, audio, SampleFormat::Int, 16)
}

fn write_wav_inner(
    path: &Path,
    audio: &AudioBuffer,
    sample_format: SampleFormat,
    bits_per_sample: u16,
) -> Result<(), AudioError> {
    if audio.channels == 0 || audio.sample_rate == 0 {
        return Err(AudioError::InvalidInput(
            "WAV output requires non-zero sample rate and channel count".to_string(),
        ));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|err| AudioError::WavIo {
            path: path.display().to_string(),
            detail: format!("failed to create output directory: {err}"),
        })?;
    }

    let tmp_path = path.with_extension(format!(
        "{}.tmp",
        path.extension().and_then(|e| e.to_str()).unwrap_or("wav")
    ));
    let spec = WavSpec {
        channels: audio.channels,
        sample_rate: audio.sample_rate,
        bits_per_sample,
        sample_format,
    };

    let write_res = (|| -> Result<(), hound::Error> {
        let file = File::create(&tmp_path)?;
        let mut writer = WavWriter::new(BufWriter::new(file), spec)?;
        match sample_format {
            SampleFormat::Float => {
                for &s in &audio.samples {
                    writer.write_sample(s)?;
                }
            }
            SampleFormat::Int => {
                for &s in &audio.samples {
                    let clamped = s.clamp(-1.0, 1.0);
                    let scaled = (clamped * 32767.0).round() as i16;
                    writer.write_sample(scaled)?;
                }
            }
        }
        writer.finalize()
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(AudioError::WavIo {
            path: path.display().to_string(),
            detail: err.to_string(),
        });
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(AudioError::WavIo {
            path: path.display().to_string(),
            detail: format!("failed to finalize WAV file atomically: {err}"),
        });
    }
    Ok(())
}
