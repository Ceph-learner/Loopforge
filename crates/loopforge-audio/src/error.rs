use thiserror::Error;

/// Human-readable, actionable audio errors.
#[derive(Debug, Error)]
pub enum AudioError {
    #[error("Audio file not found: {path}. Check the path and ensure the file has not been moved.")]
    FileNotFound { path: String },

    #[error(
        "Unsupported audio format ({format}): {detail}. Loopforge decodes WAV, MP3, FLAC, OGG-Vorbis, AAC/M4A, ALAC, AIFF, and MKV audio via symphonia; WMA and video muxing are not supported."
    )]
    UnsupportedFormat { format: String, detail: String },

    #[error(
        "Failed to decode audio from {path}: {detail}. Try re-exporting the file as WAV or FLAC."
    )]
    DecodeFailed { path: String, detail: String },

    #[error("Invalid audio parameters: {0}")]
    InvalidInput(String),

    #[error("Resampling from {from_hz} Hz to {to_hz} Hz failed: {detail}")]
    ResampleFailed {
        from_hz: u32,
        to_hz: u32,
        detail: String,
    },

    #[error("WAV I/O error at {path}: {detail}")]
    WavIo { path: String, detail: String },

    #[error("Audio capture failed: {detail}")]
    CaptureFailed { detail: String },
}
