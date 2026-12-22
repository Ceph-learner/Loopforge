use thiserror::Error;

/// Human-readable DSP and transcription errors.
#[derive(Debug, Error)]
pub enum DspError {
    #[error(transparent)]
    Audio(#[from] loopforge_audio::AudioError),

    #[error(transparent)]
    Inference(#[from] loopforge_inference::InferenceError),

    #[error(transparent)]
    Model(#[from] loopforge_models::ModelError),

    #[error("Model '{model}' is not installed or configured: {guidance}")]
    ModelNotInstalled { model: String, guidance: String },

    #[error("Cannot run {task} on an empty audio buffer.")]
    EmptyAudio { task: String },

    #[error(
        "Audio is too short for {task}: got {actual_ms:.1} ms, minimum required is {min_ms:.1} ms."
    )]
    AudioTooShort {
        task: String,
        actual_ms: f32,
        min_ms: f32,
    },

    #[error("Invalid DSP input: {0}")]
    InvalidInput(String),

    #[error("MIDI export error at {path}: {detail}")]
    MidiIo { path: String, detail: String },

    #[error("DSP processing failed: {0}")]
    ProcessingFailed(String),
}
