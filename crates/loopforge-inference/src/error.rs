use thiserror::Error;

/// Format tensor dimensions for user-facing messages without exposing Rust Debug `[a, b]` syntax.
pub fn format_tensor_shape(dims: &[i64]) -> String {
    if dims.is_empty() {
        return "<scalar>".to_string();
    }
    dims.iter()
        .map(|d| d.to_string())
        .collect::<Vec<_>>()
        .join(" × ")
}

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

    #[error(
        "Failed to initialize ONNX Runtime from {path}: {detail}. Action: verify the runtime DLL/shared library matches this platform and reinstall or set ORT_DYLIB_PATH."
    )]
    RuntimeInitFailed { path: String, detail: String },

    #[error(
        "Failed to load ONNX model {path}: {detail}. Action: verify the model file integrity in Model Manager or re-import a verified copy."
    )]
    ModelLoadFailed { path: String, detail: String },

    #[error(
        "ONNX inference failed during {context}: {detail}. Action: retry with a different clip or verify the model and runtime library."
    )]
    ExecutionFailed { context: String, detail: String },

    #[error(
        "Unexpected tensor shape during {context}: expected {expected}, got {actual}. Action: verify the model file matches this feature in Model Manager."
    )]
    InvalidShape {
        context: String,
        expected: String,
        actual: String,
    },
}

impl InferenceError {
    pub fn execution_failed(context: impl Into<String>, detail: impl std::fmt::Display) -> Self {
        Self::ExecutionFailed {
            context: context.into(),
            detail: detail.to_string(),
        }
    }

    pub fn invalid_shape(
        context: impl Into<String>,
        expected: impl Into<String>,
        actual: impl Into<String>,
    ) -> Self {
        Self::InvalidShape {
            context: context.into(),
            expected: expected.into(),
            actual: actual.into(),
        }
    }
}
