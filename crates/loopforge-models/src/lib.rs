//! Fixed-directory model storage, SHA-256 verification, HTTP Range resumable downloads,
//! and offline manual file import.

pub mod error;
pub mod hash;
pub mod registry;
pub mod store;

pub use error::ModelError;
pub use hash::{sha256_bytes, sha256_file};
pub use registry::{
    DRONE_V2_SHA256, HashPolicy, LicenseNotice, ModelId, ModelSpec, PackagingTier, all_model_specs,
    model_spec,
};
pub use store::{DownloadProgress, ModelStatus, ModelStore};
