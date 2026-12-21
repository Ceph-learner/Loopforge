use std::fs::File;
use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, TrackType, probe::Hint};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::buffer::AudioBuffer;
use crate::error::AudioError;

/// Decode an audio file (WAV, MP3, FLAC, OGG-Vorbis, AAC/M4A, ALAC, AIFF, MKV) via `symphonia`.
/// Explicitly rejects WMA with an actionable message.
pub fn decode_file(path: &Path) -> Result<AudioBuffer, AudioError> {
    let path_str = path.display().to_string();
    if !path.exists() {
        return Err(AudioError::FileNotFound { path: path_str });
    }

    if let Some(ext) = path.extension().and_then(|e| e.to_str())
        && ext.eq_ignore_ascii_case("wma")
    {
        return Err(AudioError::UnsupportedFormat {
            format: "WMA".to_string(),
            detail: format!("{path_str} is a Windows Media Audio file"),
        });
    }

    let file = File::open(path).map_err(|err| AudioError::DecodeFailed {
        path: path_str.clone(),
        detail: err.to_string(),
    })?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|err| AudioError::DecodeFailed {
            path: path_str.clone(),
            detail: format!("could not detect container format: {err}"),
        })?;

    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| AudioError::DecodeFailed {
            path: path_str.clone(),
            detail: "no playable audio track found in file".to_string(),
        })?;

    let track_id = track.id;
    let audio_params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| AudioError::DecodeFailed {
            path: path_str.clone(),
            detail: "missing audio codec parameters".to_string(),
        })?;

    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(audio_params, &AudioDecoderOptions::default())
        .map_err(|err| AudioError::UnsupportedFormat {
            format: audio_params.codec.to_string(),
            detail: err.to_string(),
        })?;

    let mut sample_rate = audio_params.sample_rate.unwrap_or(0);
    let mut channels = audio_params
        .channels
        .as_ref()
        .map(|c| c.count() as u16)
        .unwrap_or(0);
    let mut samples: Vec<f32> = Vec::new();
    let mut chunk_interleaved: Vec<f32> = Vec::new();

    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(SymphoniaError::IoError(ref io_err))
                if io_err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(err) => {
                return Err(AudioError::DecodeFailed {
                    path: path_str,
                    detail: format!("packet read failed: {err}"),
                });
            }
        };

        if packet.track_id != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(buf) => buf,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(err) => {
                return Err(AudioError::DecodeFailed {
                    path: path_str,
                    detail: format!("codec decode error: {err}"),
                });
            }
        };

        if sample_rate == 0 {
            sample_rate = decoded.spec().rate();
        }
        if channels == 0 {
            channels = decoded.spec().channels().count() as u16;
        }
        chunk_interleaved.clear();
        decoded.copy_to_vec_interleaved(&mut chunk_interleaved);
        samples.extend_from_slice(&chunk_interleaved);
    }

    if sample_rate == 0 || channels == 0 || samples.is_empty() {
        return Err(AudioError::DecodeFailed {
            path: path_str,
            detail: "decoded audio stream is empty".to_string(),
        });
    }

    Ok(AudioBuffer::new(samples, sample_rate, channels))
}
