//! Fixed-directory model storage, SHA-256 verification, HTTP Range resumable downloads,
//! and offline manual file import.

pub mod error;
pub mod hash;
pub mod registry;
pub mod store;

pub use error::ModelError;
pub use hash::{sha256_bytes, sha256_file};
pub use registry::{
    ADTOF_FRAME_RNN_SHA256, DRONE_V2_SHA256, HTDEMUCS_6S_FP16_SHA256, HashPolicy, LicenseNotice,
    MDX_NET_INST_HQ_3_SHA256, ModelId, ModelSpec, PackagingTier, all_model_specs, model_spec,
};
pub use store::{DownloadProgress, ModelStatus, ModelStore};
