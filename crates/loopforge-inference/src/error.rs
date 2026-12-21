use thiserror::Error;

/// Human-readable, actionable ONNX Runtime errors.
#[derive(Debug, Error)]
pub enum InferenceError {
    #[error(
        "ONNX Runtime library ({expected_name}) was not found. Searched: {searched_paths}. Action: {guidance}"
    )]
    RuntimeLibraryNotFound {
        expected_name: String,
        searched_paths: String,
        guidance: String,
    },

    #[error("Failed to initialize ONNX Runtime from {path}: {detail}")]
    RuntimeInitFailed { path: String, detail: String },

    #[error("Failed to load ONNX model {path}: {detail}")]
    ModelLoadFailed { path: String, detail: String },

    #[error("ONNX inference execution failed: {0}")]
    ExecutionFailed(String),

    #[error("Unexpected tensor shape: {0}")]
    InvalidShape(String),
}
