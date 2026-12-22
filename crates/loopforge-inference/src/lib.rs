//! Dynamic ONNX Runtime loader (`ort` with `load-dynamic`) and single-owner session wrapper.
//!
//! Execution provider priority defaults to DirectML -> CUDA (when enabled) -> CPU on Windows,
//! and CUDA (when enabled) -> CPU on Linux, with automatic fallback to CPU.

pub mod error;
pub mod runtime;

pub use error::{InferenceError, format_tensor_shape};
pub use runtime::{
    ManagedSession, ProviderPreference, RuntimeProbe, discover_runtime_library,
    ensure_ort_initialized, probe_runtime, runtime_library_filename,
};
