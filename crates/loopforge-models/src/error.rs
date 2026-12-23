use thiserror::Error;

/// Human-readable, actionable model management errors.
#[derive(Debug, Error)]
pub enum ModelError {
    #[error(
        "Offline Mode is enabled, so automatic download of '{model}' is blocked. Disable Offline Mode or use 'Import Local File' with a verified copy."
    )]
    OfflineModeEnabled { model: String },

    #[error(
        "File checksum verification failed for '{model}' ({path}): expected SHA-256 {expected}, got {actual}. This file is corrupted or is not the expected model version and will not be used."
    )]
    ChecksumMismatch {
        model: String,
        path: String,
        expected: String,
        actual: String,
    },

    #[error("Model '{model}' is not yet installed in {path}.")]
    NotFound { model: String, path: String },

    #[error(
        "Model slot '{model}' does not have a pinned SHA-256 digest configured yet. Pin a verified checkpoint hash before downloading or importing this model."
    )]
    HashNotPinned { model: String },

    #[error("Failed to download model '{model}' from {url}: {detail}")]
    DownloadFailed {
        model: String,
        url: String,
        detail: String,
        has_partial: bool,
    },

    #[error(
        "Download of model '{model}' was paused at {downloaded_bytes} bytes. Partial data is kept on disk so you can resume anytime."
    )]
    DownloadPaused {
        model: String,
        downloaded_bytes: u64,
    },

    #[error(
        "Unknown model identifier '{0}'. Valid values: drone-v2, mdx-net-2stem, htdemucs-6s, adtof-drums, sheetsage2-refined-key."
    )]
    InvalidModelId(String),

    #[error("Could not resolve the per-user local model directory for Loopforge.")]
    NoDataDirectory,

    #[error("Model storage I/O error at {path}: {detail}")]
    Io { path: String, detail: String },
}
