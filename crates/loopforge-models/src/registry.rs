use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::ModelError;

/// Pinned SHA-256 digest of `drone-v2.onnx` from `lvndry/drone` (MIT license).
pub const DRONE_V2_SHA256: &str =
    "d0f0f1dff52150b8c3fe1b7d70958a6fe17cdb862ba921421fecefeb4d302d0f";

/// Pinned SHA-256 digest of `UVR-MDX-NET-Inst_HQ_3.onnx` from `TRvlvr/model_repo` (MIT license).
pub const MDX_NET_INST_HQ_3_SHA256: &str =
    "317554b07fe1ea5279a77f2b1520a41ea4b93432560c4ffd08792c30fddf9adc";

/// Pinned SHA-256 digest of `adtof_frame_rnn.onnx` from `thebluescreen/adtof-drums-onnx`
/// (**CC BY-NC-SA 4.0 — non-commercial use only**).
pub const ADTOF_FRAME_RNN_SHA256: &str =
    "189ca3c2bc7339a5f0fdc0bb11069d4bcc4fafabd142e945228c368c379b6227";

/// Pinned SHA-256 digest of `htdemucs_6s_fp16weights.onnx` from `StemSplitio/htdemucs-6s-onnx`
/// (MIT ONNX export; upstream Meta Demucs pre-trained weights note a research-license caveat).
pub const HTDEMUCS_6S_FP16_SHA256: &str =
    "7ce55792e2231c93fbf92de95f5fd5b3a5e6c89f7db690dfd693e8f1dce56869";

/// Stable identifiers for Loopforge models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModelId {
    DroneV2Key,
    MdxNet2Stem,
    HtDemucs6s,
    AdtofDrums,
    SheetSage2RefinedKey,
}

impl ModelId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DroneV2Key => "drone-v2",
            Self::MdxNet2Stem => "mdx-net-2stem",
            Self::HtDemucs6s => "htdemucs-6s",
            Self::AdtofDrums => "adtof-drums",
            Self::SheetSage2RefinedKey => "sheetsage2-refined-key",
        }
    }
}

impl FromStr for ModelId {
    type Err = ModelError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "drone-v2" | "drone" => Ok(Self::DroneV2Key),
            "mdx-net-2stem" | "mdx-net" | "mdx" => Ok(Self::MdxNet2Stem),
            "htdemucs-6s" | "htdemucs_6s" | "6stem" | "6-stem" => Ok(Self::HtDemucs6s),
            "adtof-drums" | "adtof" => Ok(Self::AdtofDrums),
            "sheetsage2-refined-key" | "sheetsage2" => Ok(Self::SheetSage2RefinedKey),
            other => Err(ModelError::InvalidModelId(other.to_string())),
        }
    }
}

/// Distribution tier based on file size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackagingTier {
    /// Small model embedded directly inside the app/repository.
    Bundled,
    /// Medium model distributed via GitHub Release asset (<= 2 GiB) or manual import.
    ReleaseAsset,
    /// Large model (> 2 GiB) distributed via external host / chunked download or manual import.
    ExternalOrChunked,
}

/// License metadata displayed in the UI and recorded in `THIRD_PARTY_NOTICES.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LicenseNotice {
    pub name: &'static str,
    pub commercial_use_allowed: bool,
    pub source_url: &'static str,
}

/// SHA-256 pinning policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HashPolicy {
    VerifiedSha256(&'static str),
    PendingVerification,
}

/// Static specification of a registered model slot.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ModelSpec {
    pub id: ModelId,
    pub display_name: &'static str,
    pub role: &'static str,
    pub filename: &'static str,
    pub tier: PackagingTier,
    pub hash_policy: HashPolicy,
    pub expected_bytes: Option<u64>,
    pub default_urls: &'static [&'static str],
    pub license: LicenseNotice,
}

const ALL_MODELS: [ModelSpec; 5] = [
    ModelSpec {
        id: ModelId::DroneV2Key,
        display_name: "drone-v2 (Key Detection)",
        role: "Default fast CPU/ONNX key & tonic classifier (24 classes)",
        filename: "drone-v2.onnx",
        tier: PackagingTier::Bundled,
        hash_policy: HashPolicy::VerifiedSha256(DRONE_V2_SHA256),
        expected_bytes: Some(462_056),
        default_urls: &[
            "https://raw.githubusercontent.com/lvndry/drone/main/weights/drone-v2.onnx",
        ],
        license: LicenseNotice {
            name: "MIT",
            commercial_use_allowed: true,
            source_url: "https://github.com/lvndry/drone",
        },
    },
    ModelSpec {
        id: ModelId::MdxNet2Stem,
        display_name: "UVR-MDX-NET-Inst_HQ_3 (2-Stem)",
        role: "6-second chunked ONNX 2-stem source separation (Vocals / Instrumental)",
        filename: "UVR-MDX-NET-Inst_HQ_3.onnx",
        tier: PackagingTier::ReleaseAsset,
        hash_policy: HashPolicy::VerifiedSha256(MDX_NET_INST_HQ_3_SHA256),
        expected_bytes: Some(66_759_214),
        default_urls: &[
            "https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models/UVR-MDX-NET-Inst_HQ_3.onnx",
        ],
        license: LicenseNotice {
            name: "MIT",
            commercial_use_allowed: true,
            source_url: "https://github.com/Anjok07/ultimatevocalremovergui",
        },
    },
    ModelSpec {
        id: ModelId::HtDemucs6s,
        display_name: "htdemucs_6s (6-Stem, fp16 weights)",
        role: "6-stem separation: Drums / Bass / Other / Vocals / Guitar / Piano (~7.8 s segments)",
        filename: "htdemucs_6s_fp16weights.onnx",
        tier: PackagingTier::ReleaseAsset,
        hash_policy: HashPolicy::VerifiedSha256(HTDEMUCS_6S_FP16_SHA256),
        expected_bytes: Some(136_428_532),
        default_urls: &[
            "https://huggingface.co/StemSplitio/htdemucs-6s-onnx/resolve/main/htdemucs_6s_fp16weights.onnx",
        ],
        license: LicenseNotice {
            name: "MIT (ONNX export) / Meta Research (weights caveat)",
            commercial_use_allowed: false,
            source_url: "https://huggingface.co/StemSplitio/htdemucs-6s-onnx",
        },
    },
    ModelSpec {
        id: ModelId::AdtofDrums,
        display_name: "ADTOF Frame_RNN (Drums MIDI)",
        role: "Kick / Snare / Tom / Hi-Hat / Cymbal transcription (44.1 kHz mono)",
        filename: "adtof_frame_rnn.onnx",
        tier: PackagingTier::ReleaseAsset,
        hash_policy: HashPolicy::VerifiedSha256(ADTOF_FRAME_RNN_SHA256),
        expected_bytes: Some(2_171_762),
        default_urls: &[
            "https://huggingface.co/thebluescreen/adtof-drums-onnx/resolve/main/adtof_frame_rnn.onnx",
        ],
        license: LicenseNotice {
            name: "CC BY-NC-SA 4.0",
            commercial_use_allowed: false,
            source_url: "https://huggingface.co/thebluescreen/adtof-drums-onnx",
        },
    },
    ModelSpec {
        id: ModelId::SheetSage2RefinedKey,
        display_name: "SheetSage2-Refined Key (Optional Upgrade)",
        role: "Large J-Pop/anime-tuned key detector upgrade path (requires MERT-v2-FullSong)",
        filename: "sheetsage2-refined-key.onnx",
        tier: PackagingTier::ExternalOrChunked,
        hash_policy: HashPolicy::PendingVerification,
        expected_bytes: Some(2_770_000_000),
        default_urls: &[],
        license: LicenseNotice {
            name: "CC BY-NC 4.0",
            commercial_use_allowed: false,
            source_url: "https://huggingface.co/anime-song",
        },
    },
];

pub fn all_model_specs() -> &'static [ModelSpec] {
    &ALL_MODELS
}

pub fn model_spec(id: ModelId) -> &'static ModelSpec {
    ALL_MODELS
        .iter()
        .find(|s| s.id == id)
        .expect("every ModelId variant must have a ModelSpec entry")
}
